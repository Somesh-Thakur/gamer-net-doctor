use serde::{de::DeserializeOwned, Serialize};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ElevateError { Declined, Failed(String) }

pub fn map_shell_error(win32: u32) -> ElevateError {
    const ERROR_CANCELLED: u32 = 1223;
    if win32 == ERROR_CANCELLED { ElevateError::Declined } else { ElevateError::Failed(format!("Windows error {win32}")) }
}

pub fn to_hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 { return None; }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// Run this exe as admin with `--<mode> <hex json> <out.json>`, wait, return the parsed output.
/// Input travels on the command line (fixed at launch, unlike a temp file). The UAC prompt appears here; "No" → `Declined`.
pub fn run_elevated<I: Serialize, O: DeserializeOwned>(mode: &str, input: &I) -> Result<O, ElevateError> {
    let fail = |e: &dyn std::fmt::Display| ElevateError::Failed(e.to_string());
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("gnd-{}-{nonce:x}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| fail(&e))?;
    let out = dir.join("out.json");
    std::fs::write(&out, b"").map_err(|e| fail(&e))?; // helper only writes into an existing plain file
    let hex = to_hex(&serde_json::to_vec(input).map_err(|e| fail(&e))?);

    let exe = std::env::current_exe().map_err(|e| fail(&e))?;
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(format!("--{mode} {hex} \"{}\"", out.display()));
    let verb = HSTRING::from("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: 0, // SW_HIDE
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return Err(map_shell_error((e.code().0 as u32) & 0xFFFF));
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    let text = std::fs::read_to_string(&out).map_err(|e| ElevateError::Failed(format!("helper exited {code}: {e}")))?;
    let _ = std::fs::remove_dir_all(&dir);
    serde_json::from_str(&text).map_err(|e| fail(&e))
}

/// In the elevated copy: decode input from the command line, run `f`, write output.
/// Writes only into a pre-existing plain file (never follows a link). Returns exit code.
pub fn serve<I: DeserializeOwned, O: Serialize>(input_hex: &str, out: &str, f: impl FnOnce(I) -> O) -> i32 {
    let Some(bytes) = from_hex(input_hex) else { return 2 };
    let Ok(input) = serde_json::from_slice::<I>(&bytes) else { return 3 };
    match std::fs::symlink_metadata(out) {
        Ok(m) if m.file_type().is_file() => {}
        _ => return 5,
    }
    let result = f(input);
    let Ok(body) = serde_json::to_vec(&result) else { return 4 };
    match std::fs::OpenOptions::new().write(true).truncate(true).open(out).and_then(|mut fh| std::io::Write::write_all(&mut fh, &body)) {
        Ok(()) => 0,
        Err(_) => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hex_roundtrip() {
        let s = r#"{"a":"x \" y","p":"C:\\Users\\me"}"#;
        assert_eq!(from_hex(&to_hex(s.as_bytes())).as_deref(), Some(s.as_bytes()));
        assert_eq!(from_hex("zz"), None);
        assert_eq!(from_hex("abc"), None);
    }
    #[test]
    fn serve_refuses_existing_link_or_missing_out() {
        let dir = std::env::temp_dir().join(format!("gnd-serve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.json");
        let _ = std::fs::remove_file(&out);
        // Output file must be pre-created by the caller as a plain file.
        assert_ne!(serve(&to_hex(b"1"), out.to_str().unwrap(), |n: u32| n + 1), 0);
        std::fs::write(&out, "").unwrap();
        assert_eq!(serve(&to_hex(b"1"), out.to_str().unwrap(), |n: u32| n + 1), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "2");
    }
    #[test]
    fn cancelled_maps_to_declined() {
        assert_eq!(map_shell_error(1223), ElevateError::Declined);
        assert!(matches!(map_shell_error(2), ElevateError::Failed(_)));
    }
}
