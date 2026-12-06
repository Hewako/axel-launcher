//! Экономия трафика на мобильном интернете (идея 47). Axel' узнаёт у системы, лимитное ли
//! подключение, и тогда не качает лишнего в фоне, а перед большой загрузкой спрашивает.
//!
//! - Windows: «лимитное подключение» или мобильная сеть (WinRT `NetworkInformation`).
//! - Linux: NetworkManager (`Metered`: да или «скорее да»).
//! - macOS: раздача с iPhone (её шлюз всегда 172.20.10.1); своего признака у macOS для
//!   командной строки нет.

use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Режим экономии в настройках.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrafficSaver {
    Off,
    /// Только на мобильном интернете (как определит система).
    #[default]
    Auto,
    On,
}

/// Больше этого через мобильный интернет без вопроса не качаем.
pub const ASK_ABOVE: u64 = 50 * 1024 * 1024;

pub fn ask_error(bytes: u64) -> crate::error::Error {
    crate::error::Error::invalid(format!(
        "Мобильный интернет: нужно скачать {} МБ. Подключитесь к Wi-Fi или разрешите загрузку.",
        bytes.div_ceil(1024 * 1024)
    ))
}

static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// Лимитное ли сейчас подключение. Ответ системы запоминается на 5 минут.
pub fn metered() -> bool {
    if let Ok(c) = CACHE.lock()
        && let Some((at, v)) = *c
        && at.elapsed() < Duration::from_secs(300)
    {
        return v;
    }
    let v = detect();
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((Instant::now(), v));
    }
    v
}

/// Экономить ли трафик сейчас при таком режиме.
pub fn saving(mode: TrafficSaver) -> bool {
    match mode {
        TrafficSaver::Off => false,
        TrafficSaver::On => true,
        TrafficSaver::Auto => metered(),
    }
}

fn output(cmd: &mut Command) -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // без окна консоли
    }
    cmd.output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn detect() -> bool {
    if cfg!(windows) {
        let script = "$p=[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]::GetInternetConnectionProfile(); if($p){$c=$p.GetConnectionCost(); \"$($c.NetworkCostType) $($p.IsWwanConnectionProfile)\"}";
        windows_metered(&output(Command::new("powershell").args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])))
    } else if cfg!(target_os = "macos") {
        hotspot_gateway(&output(
            Command::new("route").args(["-n", "get", "default"]),
        ))
    } else {
        nm_metered(&output(Command::new("busctl").args([
            "get-property",
            "org.freedesktop.NetworkManager",
            "/org/freedesktop/NetworkManager",
            "org.freedesktop.NetworkManager",
            "Metered",
        ])))
    }
}

/// `Fixed True` → да. Unrestricted/Unknown и не мобильная сеть → нет.
fn windows_metered(out: &str) -> bool {
    let mut it = out.split_whitespace();
    let cost = it.next().unwrap_or("");
    let wwan = it.next().unwrap_or("");
    matches!(cost, "Fixed" | "Variable") || wwan.eq_ignore_ascii_case("true")
}

/// `u 1` (да) или `u 3` (скорее да).
fn nm_metered(out: &str) -> bool {
    matches!(out.split_whitespace().nth(1), Some("1" | "3"))
}

fn hotspot_gateway(out: &str) -> bool {
    out.lines()
        .filter_map(|l| l.trim().strip_prefix("gateway:"))
        .any(|g| g.trim() == "172.20.10.1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_answers_are_read() {
        assert!(windows_metered("Fixed False\r\n"));
        assert!(windows_metered("Unrestricted True"));
        assert!(!windows_metered("Unrestricted False"));
        assert!(!windows_metered(""));
        assert!(nm_metered("u 1\n"));
        assert!(nm_metered("u 3"));
        assert!(!nm_metered("u 4"));
        assert!(!nm_metered(""));
        assert!(hotspot_gateway(
            "   route to: default\n    gateway: 172.20.10.1\n  interface: en0\n"
        ));
        assert!(!hotspot_gateway("    gateway: 192.168.1.1\n"));
        assert!(saving(TrafficSaver::On) && !saving(TrafficSaver::Off));
        // Интерфейс узнаёт эту ошибку по началу (METERED_PREFIX в ui/src/launches.ts).
        assert!(
            ask_error(ASK_ABOVE + 1)
                .to_string()
                .starts_with("Мобильный интернет: нужно скачать 51 МБ")
        );
    }
}
