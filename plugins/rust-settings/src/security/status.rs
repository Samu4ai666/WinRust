//! Security status probes: TPM, Security Center health, firewall profiles, SmartScreen, and HVCI.

use super::defender::def_snapshot;
use super::*;

#[repr(C)]
#[derive(Default)]
struct TpmInfo {
    struct_version: u32,
    tpm_version: u32,
    interface: u32,
    revision: u32,
}

#[link(name = "tbs")]
unsafe extern "system" {
    fn Tbsi_GetDeviceInfo(size: u32, info: *mut TpmInfo) -> u32;
}

pub(super) fn tpm() -> Option<&'static str> {
    let mut i = TpmInfo::default();
    (unsafe { Tbsi_GetDeviceInfo(size_of::<TpmInfo>() as u32, &mut i) } == 0).then_some(if i.tpm_version == 2 { "2.0" } else { "1.2" })
}

#[link(name = "wscapi")]
unsafe extern "system" {
    fn WscGetSecurityProviderHealth(providers: u32, health: *mut i32) -> i32;
}

/// wscapi.dll exists (Windows Server has none). It is delay-loaded, so calling into a missing one would end the process.
pub(super) fn security_center() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| !unsafe { LoadLibraryExW(windows_sys::w!("wscapi.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_null())
}

/// 1 = firewall, 4 = antivirus; the Security Center counts third-party products too.
pub(super) fn health_code(provider: u32) -> Option<i32> {
    let mut h = -1;
    let result = if security_center() { unsafe { WscGetSecurityProviderHealth(provider, &mut h) } } else { -1 };
    (result == 0).then_some(h)
}

pub(crate) fn unknown() -> &'static str {
    t!("Неизвестно", "Unknown", ja: "不明", pt: "Desconhecido", zh: "未知", es: "Desconocido", de: "Unbekannt", fr: "Inconnu", tr: "Bilinmiyor", tw: "未知", ko: "알 수 없음", uk: "Невідомо")
}

pub(super) fn health(label: String, provider: u32) -> Row {
    let (value, tone) = match health_code(provider) {
        Some(0) => (t!("В порядке", "OK", ja: "正常", pt: "OK", zh: "正常", es: "Correcto", de: "In Ordnung", fr: "OK", tr: "Sorun yok", tw: "正常", ko: "정상", uk: "У порядку"), Tone::Good),
        Some(_) => (t!("Требует внимания", "Needs attention", ja: "要確認", pt: "Requer atenção", zh: "需要注意", es: "Requiere atención", de: "Aufmerksamkeit erforderlich", fr: "Attention requise", tr: "Dikkat gerekiyor", tw: "需要注意", ko: "확인 필요", uk: "Потребує уваги"), Tone::Todo),
        None => (unknown(), Tone::Off),
    };
    if winrust_common::style::atmos::current().is_some() {
        Row::State(label, value.into(), tone)
    } else {
        Row::Info(label, value.into())
    }
}

pub(super) fn fw_state(subkey: &str) -> Option<bool> {
    sys::dword(HKEY_LOCAL_MACHINE, &format!(r"{FW_BASE}\{subkey}"), "EnableFirewall").map(|v| v != 0)
}

pub(crate) fn fw_domain() -> Option<bool> { fw_state("DomainProfile") }
pub(crate) fn fw_private() -> Option<bool> { fw_state("StandardProfile") }
pub(crate) fn fw_public() -> Option<bool> { fw_state("PublicProfile") }

pub(crate) fn smartscreen_on() -> Option<bool> {
    if sys::dword(HKEY_LOCAL_MACHINE, SYSTEM_POL, "EnableSmartScreen") == Some(0) {
        return Some(false);
    }
    Some(sys::string(HKEY_LOCAL_MACHINE, EXPLORER_KEY, "SmartScreenEnabled").is_none_or(|v| v != "Off"))
}

pub(super) fn edge_flag_on(policy: Option<u32>, user: Option<u32>) -> bool {
    policy.map_or(user != Some(0), |v| v != 0)
}

pub(crate) fn edge_smartscreen_on() -> Option<bool> {
    Some(edge_flag_on(
        sys::dword(HKEY_LOCAL_MACHINE, EDGE_POL, "SmartScreenEnabled"),
        sys::dword(HKEY_CURRENT_USER, EDGE_SMARTSCREEN_KEY, ""),
    ))
}

pub(crate) fn edge_pua_on() -> Option<bool> {
    Some(edge_flag_on(
        sys::dword(HKEY_LOCAL_MACHINE, EDGE_POL, "SmartScreenPuaEnabled"),
        sys::dword(HKEY_CURRENT_USER, EDGE_PUA_KEY, ""),
    ))
}

pub(crate) fn pua_on() -> Option<bool> {
    def_snapshot().filter(|d| d.available).and_then(|d| d.pua).map(|v| v != 0)
}

pub(crate) fn cfa_on() -> Option<bool> {
    def_snapshot().filter(|d| d.available).and_then(|d| d.cfa).map(|v| v == 1)
}

// A missing registry value is not proof that Memory integrity is disabled.
// DeviceGuard may still know the live state, including on default installations.
fn memory_integrity(enabled: Option<u32>, running: Option<bool>) -> Option<bool> {
    match enabled {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => running,
    }
}

pub(crate) fn hvci_on() -> Option<bool> {
    let val = memory_integrity(sys::dword(HKEY_LOCAL_MACHINE, HVCI_KEY, "Enabled"), HVCI_RUNNING.get().copied().flatten());
    let _ = HVCI_BOOT_FALLBACK.get_or_init(|| val);
    val
}

pub(super) fn hvci_running() -> Option<bool> {
    HVCI_RUNNING.get().copied().flatten().or_else(|| HVCI_BOOT_FALLBACK.get().copied().flatten())
}

#[cfg(test)]
#[test]
fn memory_integrity_requires_a_real_reading() {
    assert_eq!(memory_integrity(None, None), None);
    assert_eq!(memory_integrity(Some(2), None), None);
    assert_eq!(memory_integrity(None, Some(true)), Some(true));
    assert_eq!(memory_integrity(None, Some(false)), Some(false));
    assert_eq!(memory_integrity(Some(0), Some(true)), Some(false));
    assert_eq!(memory_integrity(Some(1), Some(false)), Some(true));
}

