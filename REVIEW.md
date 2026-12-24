# WinRust v0.8.8 review build

This branch groups three source experiments based on `adf32f8` (v0.8.8). Each plugin has its own commit so it can be reviewed independently. Later versions of WinRust have changed the module layout. Port the relevant pieces before testing against a newer release.

## Explorer

Right-click empty space in a folder and choose **Smart folder sizes** > **Enable**. The feature starts off. Enabling it also turns on a persistent 4 MiB cache and a busy-disk pause by default. Both options can be toggled. The menu offers 1, 4 and 16 MiB limits and a cache reset.

A worker runs on demand for local fixed drives. It skips reparse points. It checks cached totals against the NTFS change journal and discards unverified entries when the journal is unavailable or has gaps. A previous total can appear as an estimate while a folder is rescanned. Busy folders and automatic scan limits can leave a row without an exact total.

Snapshots in `%LOCALAPPDATA%\rust-explorer\smart-sizes` contain IDs, fingerprints, totals and journal state. They omit file names and contents. There is no background indexing service.

### Current Explorer port

The [Explorer-only branch](https://github.com/Samu4ai666/WinRust/tree/review/explorer-smart-sizes) targets upstream `7f9d1c9`. It includes a regression test for renamed folders and uses the upstream sort timer. The screenshot below shows its menu in a temporary profile.

![Smart folder sizes submenu in the current Explorer port](docs/review/smart-sizes.png)

### Measurements on the v0.8.8 prototype

A Windows 11 x64 release harness timed the size worker with persistence and disk-load pauses enabled. Each first pass started with an empty app cache. The Windows file system cache was warm. Reopening used a new process and the persisted index. The median covers 500 additional reloads of the index. Times exclude process startup and UI rendering.

| Data set | Files | Directories | First pass | Reopen | Median reload | Index |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 164.52 GiB | 20,418 | 2,787 | 716.8 ms | 0.93 ms | 0.71 ms | 159,756 B |
| 3.79 GiB | 19,029 | 2,392 | 1,027.0 ms | 0.97 ms | 0.77 ms | 143,140 B |

Both reopens returned the original byte totals with zero recursive directory visits. Storage latency, background writes and journal availability can change these times. This measures reuse within the prototype. It does not compare the prototype with upstream performance.

## Settings

The home panel remembers a grid or compact list view and has an on-screen exit control. Reopening Settings brings the existing panel forward with a short highlight. The matching topbar commit also handles repeated clicks on its task button without closing the current page.

## Topbar

Start interpolates hover across skipped rows and supports Tab and Shift+Tab between search, Mod Store when present, the app list and power controls. Calendar highlights a date and its four direct neighbors. Notifications fade between targets. Snap previews use a frame clock during a drag.

The x64 hover compositor selects AVX2 or SSE2. The conditional ARM64 NEON path still needs testing on ARM hardware.

During a supervised topbar restart, an external updater can hold the named mutex `Local\WinRust.Topbar.Update.<pid>` to skip restoring the Windows taskbar between processes. The stock installer does not set this marker. Ordinary exits retain the usual taskbar restoration.
