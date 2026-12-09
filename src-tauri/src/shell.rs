use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Run a program without flashing a console window. Returns trimmed stdout on exit code 0.
pub fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!("{program} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// shortcut: PowerShell for settings that have no small Win32 API (DNS, adapters); ~0.5–1 s per call.
pub fn ps(script: &str) -> Result<String, String> {
    run("powershell", &["-NoProfile", "-NonInteractive", "-Command", script])
}
