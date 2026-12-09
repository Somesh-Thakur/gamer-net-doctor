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

/// Run this exe as admin with `--<mode> <in.json> <out.json>`, wait, return the parsed output.
/// The UAC prompt appears here; "No" → `Declined`.
pub fn run_elevated<I: Serialize, O: DeserializeOwned>(mode: &str, input: &I) -> Result<O, ElevateError> {
    let fail = |e: &dyn std::fmt::Display| ElevateError::Failed(e.to_string());
    let dir = std::env::temp_dir().join(format!("gnd-{}-{}", std::process::id(), mode));
    std::fs::create_dir_all(&dir).map_err(|e| fail(&e))?;
    let (inp, out) = (dir.join("in.json"), dir.join("out.json"));
    let _ = std::fs::remove_file(&out);
    std::fs::write(&inp, serde_json::to_vec(input).map_err(|e| fail(&e))?).map_err(|e| fail(&e))?;

    let exe = std::env::current_exe().map_err(|e| fail(&e))?;
    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(format!("--{mode} \"{}\" \"{}\"", inp.display(), out.display()));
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

/// In the elevated copy: read input, run `f`, write output. Returns exit code.
pub fn serve<I: DeserializeOwned, O: Serialize>(inp: &str, out: &str, f: impl FnOnce(I) -> O) -> i32 {
    let Ok(text) = std::fs::read_to_string(inp) else { return 2 };
    let Ok(input) = serde_json::from_str::<I>(&text) else { return 3 };
    let result = f(input);
    match serde_json::to_vec(&result).map(|b| std::fs::write(out, b)) {
        Ok(Ok(())) => 0,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_maps_to_declined() {
        assert_eq!(map_shell_error(1223), ElevateError::Declined);
        assert!(matches!(map_shell_error(2), ElevateError::Failed(_)));
    }
}
