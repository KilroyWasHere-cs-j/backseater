//! Desktop shortcut for the running app, made through PowerShell's shell COM objects so no
//! extra crates are needed.

use std::process::Command;

use crate::ai::stt::hide_window;

/// Result of a shortcut request, ready to show to the user.
pub struct Outcome {
    pub ok: bool,
    pub message: String,
}

/// Create (or refresh) `Backseater.lnk` on the desktop, pointing at this running program.
pub fn create_desktop_shortcut() -> Outcome {
    match run() {
        Ok(path) => Outcome { ok: true, message: format!("Shortcut created: {path}{}", debug_warning()) },
        Err(e) => Outcome { ok: false, message: format!("Could not create the shortcut: {e}") },
    }
}

fn debug_warning() -> &'static str {
    if cfg!(debug_assertions) { " (This is a debug build; the shortcut will start that slower build.)" } else { "" }
}

const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$exe = $env:BACKSEATER_EXE
$icon = $env:BACKSEATER_ICON
$lnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Backseater.lnk'
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
$s.TargetPath = $exe
$s.WorkingDirectory = Split-Path $exe
if (Test-Path $icon) { $s.IconLocation = $icon } else { $s.IconLocation = $exe }
$s.Description = 'Backseater: a talking copilot for DCS'
$s.Save()
Write-Output $lnk
"#;

fn run() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let icon = crate::utils::paths::supporting_files().join("icon.ico");
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
        .env("BACKSEATER_EXE", exe)
        .env("BACKSEATER_ICON", icon);
    hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("cannot run PowerShell: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}
