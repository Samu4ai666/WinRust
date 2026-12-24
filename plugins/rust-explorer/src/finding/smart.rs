//! Optional on-demand folder sizes. A single short-lived worker per window,
//! no service, volume enumeration, elevated handles or idle journal polling.
use super::*;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, time::{Duration, Instant}};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, FILE_ATTRIBUTE_REPARSE_POINT};

mod journal;
mod options;
mod results;
mod stat;
pub(crate) use results::{deliver, READY};
mod store;
use journal::{Journal, Meter};
use options::Config;
pub(crate) use options::{add_menu, changed, command, enabled};

pub(crate) const OPTIONS_CHANGED: u32 = WM_APP + 84;
#[derive(Default)]
struct Node { parent: u64, bytes: u64, singles: Box<[u32]> }

// A link may be created after the last scan. NTFS reports the new parent,
// which need not be the parent of the original file. Fingerprint single-link
// file IDs too. A collision costs an extra rescan, never a missed invalidation.
fn tag(id:u64) -> u32 { (id.wrapping_mul(0x9E37_79B9_7F4A_7C15)>>32) as u32 }

#[derive(Default)]
struct Index {
    serial: u32,
    journal: u64,
    next: i64,
    persisted: i64,
    nodes: HashMap<u64, Node>,
    links: HashMap<u64,Vec<u64>>,
    link_count:usize,
    single_count:usize,
}
impl Index {
    // All cached subtrees are complete. Remove the affected chain, keeping
    // siblings ready for reuse. Removing first also terminates malformed cycles.
    fn invalidate(&mut self, mut id: u64) {
        while let Some(node) = self.nodes.remove(&id) { self.single_count-=node.singles.len(); id = node.parent; }
    }

    fn used(&self) -> usize { self.nodes.len()+self.link_count+self.single_count.div_ceil(7) }

    fn invalidate_new_links(&mut self, changed:&mut Vec<u32>) {
        if changed.is_empty() {return;}
        changed.sort_unstable();
        changed.dedup();
        let stale:Vec<_>=self.nodes.iter().filter_map(|(&id,n)|
            n.singles.iter().any(|tag|changed.binary_search(tag).is_ok()).then_some(id)).collect();
        for id in stale { self.invalidate(id); }
    }

    fn invalidate_file(&mut self, id:u64) {
        if let Some(parents)=self.links.remove(&id) {
            self.link_count-=parents.len();
            for parent in parents { self.invalidate(parent); }
        }
        self.invalidate(id);
    }

    fn compact_links(&mut self) {
        self.link_count=0;
        self.links.retain(|_,parents| {
            parents.retain(|p|self.nodes.contains_key(p));
            parents.sort_unstable();
            parents.dedup();
            self.link_count+=parents.len();
            !parents.is_empty()
        });
    }

    // Evict only BETWEEN walks. Every removed child takes its ancestor totals
    // with it. An in-progress walk must never cache a parent missing a child.
    fn reserve_walk(&mut self, cap:usize) {
        let threshold=cap-cap/32;
        if self.used()<threshold { return; }
        self.compact_links();
        if self.used()<threshold { return; }
        let count=self.used()-threshold+(cap/8).max(1);
        let victims:Vec<_>=self.nodes.keys().take(count).copied().collect();
        for id in victims { self.invalidate(id); }
        self.compact_links();
    }

    fn lookup(&self, id: u64, parent: u64) -> Option<u64> {
        self.nodes.get(&id).filter(|n|n.parent==parent).map(|n|n.bytes)
    }
}

struct Request {
    hwnd: usize, era: u32, dir: PathBuf, items: Vec<(String,u64)>, limit: Option<usize>, cfg: Config,
}
struct Queue {
    active: bool, pending: VecDeque<Request>, session: Option<Index>,
}
static QUEUE: Mutex<Queue> = Mutex::new(Queue { active:false, pending:VecDeque::new(), session:None });

thread_local! {
    static PREVIEWS: RefCell<HashMap<String,u64>> = RefCell::new(HashMap::new());
}
pub(crate) fn preview(name: &str) -> Option<String> {
    PREVIEWS.with_borrow(|p|p.get(name).map(|&n|format!("≈ {}",size_text(n))))
}
pub(crate) fn note(name: &str, value: Option<u64>) {
    PREVIEWS.with_borrow_mut(|p|if let Some(n)=value { p.insert(name.to_owned(),n); } else { p.remove(name); });
}
pub(crate) fn clear_previews() { PREVIEWS.with_borrow_mut(HashMap::clear); }
fn reset() {
    if let Ok(mut q) = QUEUE.lock() { q.pending.clear(); q.session=None; }
}

fn cancelled(era: u32) -> bool { dir_size_era()!=era }

pub(super) fn schedule(h: HWND, dir: PathBuf, items: Vec<(String,u64)>, limit: Option<usize>) {
    let era = dir_size_era();
    let cfg = options::config();
    let Ok(mut q) = QUEUE.lock() else { return };
    q.pending.retain(|r| r.era==era && r.limit.is_none());
    q.pending.push_back(Request { hwnd:h as usize,era,dir,items,limit,cfg });
    if q.active { return; }
    q.active=true;
    if std::thread::Builder::new().name("folder-sizes".into()).spawn(worker).is_err() {
        q.active=false; q.pending.clear();
    }
}

fn worker() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN); }
    loop {
        let (r,session) = {
            let Ok(mut q) = QUEUE.lock() else { return };
            let Some(r) = q.pending.pop_front() else { q.active=false; return };
            (r,q.session.take())
        };
        let idx = store::location().and_then(|base|run(&r, session, &base));
        if let Ok(mut q) = QUEUE.lock() {
            if !cancelled(r.era) { q.session=idx; }
        }
    }
}

struct Pace {
    era: u32, hwnd: usize, meter: Option<Meter>, checked: Instant, slice:Instant, visited: usize, limit: Option<usize>, slow: bool, cap:usize,
}
impl Pace {
    fn ready(&mut self) -> bool {
        if cancelled(self.era) { return false; }
        // Yield only while walking uncached directories. Cache hits do not
        // incur a timer or a delay, and HDDs already have a per-directory delay.
        if self.visited>0 && self.meter.is_some() && !self.slow && self.slice.elapsed()>=Duration::from_millis(8) {
            std::thread::sleep(Duration::from_millis(10));
            self.slice=Instant::now();
            if cancelled(self.era) {return false;}
        }
        if self.checked.elapsed()<Duration::from_millis(100) { return true; }
        loop {
            if cancelled(self.era) { return false; }
            if !jobs::busy() && (self.hwnd==0 || unsafe { IsIconic(self.hwnd as HWND)==0 })
                && !self.meter.as_mut().is_some_and(Meter::busy) { break; }
            std::thread::sleep(Duration::from_millis(250));
            self.slice=Instant::now();
        }
        self.checked=Instant::now();
        true
    }
}

fn identity(path: &Path, serial: u32) -> Option<u64> {
    let (_,vol,id) = journal::directory(path)?;
    (vol==serial).then_some(id)
}

// Directory totals are committed post-order. An unreadable, cancelled, or
// budget-limited subtree never contributes a partial total to its parent.
fn walk_known(root: &Path, root_id:u64, parent: u64, idx: &mut Index, pace: &mut Pace) -> Option<u64> {
    enum Step { Enter(PathBuf,u64,Option<u64>), Finish(u64,u64,u64,Vec<u64>,Vec<u32>) }
    let mut stack = vec![Step::Enter(root.to_owned(),parent,Some(root_id))];
    let mut budget = 32;
    let mut sum = 0u64;
    let mut cacheable = idx.journal!=0;
    while let Some(step) = stack.pop() {
        if cancelled(pace.era) { return None; }
        match step {
            Step::Enter(path, parent, known) => {
                if !pace.ready() { return None; }
                let id = known.or_else(||identity(&path,idx.serial))?;
                if let Some(n) = idx.lookup(id,parent) {
                    sum = sum.checked_add(n)?;
                    continue;
                }
                if pace.limit.is_some_and(|max|pace.visited>=max) { return None; }
                if stack.is_empty() { idx.reserve_walk(pace.cap); }
                if pace.slow { std::thread::sleep(Duration::from_millis(16)); }
                pace.visited+=1;
                let start=sum;
                let cap=pace.cap;
                let mut count=0usize;
                let mut links=Vec::new();
                let mut singles=Vec::new();
                let wide=wide_path(&path);
                let mut scratch=wide.clone();
                let Listed::Ok(bytes,subs) = scan_entries(&wide, &mut budget, || {
                    count+=1;
                    cancelled(pace.era) || (count.is_multiple_of(128) && !pace.ready())
                }, |entry| {
                    let (bytes,id,n)=stat::size(&mut scratch,&entry.cFileName)?;
                    if cacheable {
                        if singles.len()/7+links.len()>=cap { cacheable=false; }
                        else if n>1 { links.push(id); }
                        else { singles.push(tag(id)); }
                    }
                    Some(bytes)
                }) else { return None };
                sum=sum.checked_add(bytes)?;
                links.sort_unstable();
                links.dedup();
                stack.push(Step::Finish(id,parent,start,links,singles));
                for sub in subs {
                    stack.push(Step::Enter(PathBuf::from(OsString::from_wide(&sub)),id,None));
                }
            }
            Step::Finish(id,parent,start,links,singles) => {
                if idx.used()+links.len()+singles.len().div_ceil(7)>=pace.cap { cacheable=false; }
                if cacheable {
                    idx.single_count+=singles.len();
                    if let Some(old)=idx.nodes.insert(id,Node {parent,bytes:sum-start,singles:singles.into_boxed_slice()}) {
                        idx.single_count-=old.singles.len();
                    }
                    idx.link_count+=links.len();
                    for file in links { idx.links.entry(file).or_default().push(id); }
                }
            }
        }
    }
    Some(sum)
}

fn drive(dir: &Path) -> Option<char> {
    use std::path::{Component,Prefix};
    let Component::Prefix(prefix) = dir.components().next()? else { return None };
    let Prefix::Disk(letter) = prefix.kind() else { return None };
    let letter = char::from(letter);
    // DRIVE_FIXED. Do not follow mapped drives, volume mounts, junctions or cloud placeholders.
    if unsafe { GetDriveTypeW(w(&format!("{letter}:\\")).as_ptr()) }!=3 { return None; }
    for p in dir.ancestors() {
        if fs::symlink_metadata(p).ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return None; }
    }
    Some(letter)
}

fn run(r: &Request, session: Option<Index>, base: &Path) -> Option<Index> {
    if cancelled(r.era) || !r.cfg.on { return None; }
    let letter = drive(&r.dir)?;
    let slow=jobs::seek_penalty(&r.dir);
    let mut pace=Pace {era:r.era,hwnd:r.hwnd,meter:if r.cfg.pause{Meter::open(letter)}else{None},checked:Instant::now()-Duration::from_secs(1),slice:Instant::now(),visited:0,limit:r.limit,slow,cap:store::capacity(r.cfg)};
    if !pace.ready() { return None; }
    let (_,serial,parent)=journal::directory(&r.dir)?;

    let journal=Journal::open(letter).filter(|j|j.serial==serial);
    let status=journal.as_ref().and_then(Journal::query);
    let mut idx = session.filter(|i|i.serial==serial)
        .or_else(|| if r.cfg.persist { store::load(base,serial,r.cfg) } else { None }).unwrap_or_default();
    // Take a fresh cursor AFTER waiting for the disk, including on retries.
    let fresh=|| {
        let checkpoint=journal.as_ref().and_then(Journal::query);
        Index {serial,journal:checkpoint.as_ref().map_or(0,|s|s.UsnJournalID),
            next:checkpoint.as_ref().map_or(0,|s|s.NextUsn), ..Default::default()}
    };
    if status.as_ref().is_none_or(|s|s.UsnJournalID!=idx.journal) { idx=fresh(); }
    let mut batch=results::Batch::new(r);

    let mut published=Vec::new();
    if !idx.nodes.is_empty() {
        let mut roots=vec![None;r.items.len()];
        // Resolve candidate hits, then validate the entire group at one journal
        // checkpoint. Only invalidated totals need a provisional label.
        for (i,(name,_)) in r.items.iter().enumerate() {
            if !pace.ready() { return None; }
            if let Some(id)=identity(&r.dir.join(name),serial) {
                roots[i]=Some((id,idx.lookup(id,parent)));
            }
        }
        if !journal.as_ref().is_some_and(|j|j.advance(&mut idx,r.era)) { idx=fresh(); }
        for (i,root) in roots.iter().enumerate() {
            let Some((id,old))=*root else {continue};
            if let Some(n)=idx.lookup(id,parent) {
                batch.add(i,n,false);
                published.push((i,id,n));
            } else if let Some(n)=old {
                batch.add(i,n,true);
            }
        }
        batch.flush();
    }
    let mut changed=false;
    // The automatic budget belongs to the whole listing, not every sibling.
    // Always deliver cached hits, including rows after a very large cold folder.
    let mut hits=published.iter().map(|p|p.0).collect::<VecDeque<_>>();
    for (i,(name,_)) in r.items.iter().enumerate() {
        if hits.front()==Some(&i) { hits.pop_front(); continue; }
        if pace.limit.is_some_and(|max|pace.visited>=max) { break; }
        if !pace.ready() { return None; }
        let path=r.dir.join(name);
        // An earlier walk can take seconds. Never use a pre-walk ID for a
        // replacement directory, even if it happens to have the same name.
        let Some(id)=identity(&path,serial) else { continue };
        // A busy volume can roll the journal or invalidate this root mid-walk.
        // Retry at most once, without increasing the automatic directory budget.
        for attempt in 0..2 {
            let result=walk_known(&path,id,parent,&mut idx,&mut pace);
            changed=true;
            if cancelled(r.era) {return None;}
            let lost=idx.journal!=0 && !journal.as_ref().is_some_and(|j|j.advance(&mut idx,r.era));
            if lost { idx=fresh(); }
            let Some(n)=result else { break };
            let uncertain=lost || (idx.journal!=0 && idx.lookup(id,parent)!=Some(n));
            batch.add(i,n,uncertain);
            if !uncertain {
                if idx.journal!=0 { published.push((i,id,n)); }
                break;
            }
            if attempt!=0 || idx.used()>=pace.cap || pace.limit.is_some_and(|max|pace.visited>=max)
                || !pace.ready() || identity(&path,serial)!=Some(id) {break;}
        }
    }
    if cancelled(r.era) { return None; }
    // A later scan may have invalidated a previously delivered row. Downgrade
    // such rows rather than leaving a known stale exact value on screen.
    if changed {
        for (i,id,n) in published {
            if idx.lookup(id,parent)!=Some(n) { batch.add(i,n,true); }
        }
    }
    batch.flush();
    if changed {idx.compact_links();}
    if idx.journal!=0 && r.cfg.persist && (changed || idx.next.saturating_sub(idx.persisted)>512*1024)
        && store::save(base,&idx,r.cfg).is_ok() { idx.persisted=idx.next; }
    Some(idx)
}

#[cfg(test)]
mod tests;
