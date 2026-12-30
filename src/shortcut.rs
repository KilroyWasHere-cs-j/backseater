//! Desktop shortcut and taskbar pin for the running app, done through PowerShell's shell COM
//! objects so no extra crates are needed.

use std::process::Command;

use crate::ai::stt::hide_window;

/// Result of a shortcut request, ready to show to the user.
pub struct Outcome {
    pub ok: bool,
    pub message: String,
}

/// Create (or refresh) `Backseater.lnk` on the desktop, pointing at this running program.
pub fn create_desktop_shortcut() -> Outcome {
    match run(Action::Shortcut) {
        Ok(path) => Outcome { ok: true, message: format!("Shortcut created: {path}{}", debug_warning()) },
        Err(e) => Outcome { ok: false, message: format!("Could not create the shortcut: {e}") },
    }
}

/// Create the shortcut and pin it to the taskbar. Windows 11 does not let programs pin
/// themselves, so if the pin verb is missing the shortcut is shown in Explorer instead.
pub fn pin_to_taskbar() -> Outcome {
    match run(Action::Pin) {
        Ok(out) if out.starts_with("pinned:") => {
            Outcome { ok: true, message: format!("Pinned to the taskbar.{}", debug_warning()) }
        }
        Ok(path) => Outcome {
            ok: true,
            message: format!(
                "Windows won't let apps pin themselves. The shortcut is on your desktop ({path}); \
                 right-click it, choose Show more options, then Pin to taskbar.{}",
                debug_warning()
            ),
        },
        Err(e) => Outcome { ok: false, message: format!("Could not pin: {e}") },
    }
}

fn debug_warning() -> &'static str {
    if cfg!(debug_assertions) { " (This is a debug build; the shortcut will start that slower build.)" } else { "" }
}

enum Action {
    Shortcut,
    Pin,
}

const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$exe = $env:BACKSEATER_EXE
$desktop = [Environment]::GetFolderPath('Desktop')
$lnk = Join-Path $desktop 'Backseater.lnk'
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
$s.TargetPath = $exe
$s.WorkingDirectory = Split-Path $exe
$s.IconLocation = $exe
$s.Description = 'Backseater: a talking copilot for DCS'
$s.Save()
if ($env:BACKSEATER_PIN -eq '1') {
    $item = (New-Object -ComObject Shell.Application).Namespace($desktop).ParseName('Backseater.lnk')
    $verb = $item.Verbs() | Where-Object { $_.Name.Replace('&', '') -match 'taskbar' -and $_.Name.Replace('&', '') -match '^Pin' }
    if ($verb) { $verb.DoIt(); Write-Output "pinned:$lnk"; exit 0 }
    Start-Process explorer.exe -ArgumentList "/select,`"$lnk`""
}
Write-Output $lnk
"#;

fn run(action: Action) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
        .env("BACKSEATER_EXE", exe)
        .env("BACKSEATER_PIN", if matches!(action, Action::Pin) { "1" } else { "0" });
    hide_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("cannot run PowerShell: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}
