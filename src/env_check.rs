//! Comprobación del entorno Windows (usbip-win2 y HidHide).

use std::path::Path;
use std::process::Command;

pub struct EnvStatus {
    pub usbip_cli: Option<String>,
    pub hidhide_cli: Option<String>,
}

pub fn check_windows_env() -> EnvStatus {
    let usbip_cli = find_in_path("usbip")
        .or_else(|| check_file(r"C:\Program Files\USBip\usbip.exe"));

    let hidhide_cli = check_file(
        r"C:\Program Files\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe",
    )
    .or_else(|| find_in_path("HidHideCLI"));

    EnvStatus {
        usbip_cli,
        hidhide_cli,
    }
}

fn check_file(path: &str) -> Option<String> {
    if Path::new(path).exists() {
        Some(path.to_string())
    } else {
        None
    }
}

fn find_in_path(exe: &str) -> Option<String> {
    let output = Command::new("where").arg(exe).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.lines().next().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
