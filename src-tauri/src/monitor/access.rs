//! Can this process open ETW sessions? Elevated, or in Performance Log Users (S-1-5-32-559).
use serde::Serialize;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, MAX_PREFERRED_LENGTH, NetApiBufferFree, NetLocalGroupAddMembers, NetLocalGroupGetMembers,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows::Win32::Security::{
    CheckTokenMembership, EqualSid, GetTokenInformation, LookupAccountSidW, PSID, SID_NAME_USE, TOKEN_ELEVATION, TOKEN_QUERY,
    TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

const GROUP_SID: &str = "S-1-5-32-559";
const ERROR_MEMBER_IN_ALIAS: u32 = 1378;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Access { Ready, NeedsSetup, SignOutPending }

pub fn decide(elevated: bool, token_in_group: bool, listed_in_group: bool) -> Access {
    if elevated || token_in_group { Access::Ready } else if listed_in_group { Access::SignOutPending } else { Access::NeedsSetup }
}

pub fn check() -> Access {
    let listed = || current_user_sid().ok().is_some_and(|s| listed_in_group(&s));
    let (e, t) = (is_elevated(), token_in_group());
    decide(e, t, !e && !t && listed())
}

/// SID from its string form; freed when dropped.
struct Sid(PSID);
impl Sid {
    fn parse(s: &str) -> Result<Sid, String> {
        let mut p = PSID::default();
        unsafe { ConvertStringSidToSidW(&HSTRING::from(s), &mut p) }.map_err(|e| e.to_string())?;
        Ok(Sid(p))
    }
}
impl Drop for Sid {
    fn drop(&mut self) { unsafe { let _ = LocalFree(Some(HLOCAL(self.0.0))); } }
}

fn token_info<T>(class: windows::Win32::Security::TOKEN_INFORMATION_CLASS, f: impl FnOnce(&T) -> Result<String, String>) -> Result<String, String> {
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).map_err(|e| e.to_string())?;
        let mut len = 0u32;
        let _ = GetTokenInformation(tok, class, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)]; // u64 keeps the struct aligned
        let r = GetTokenInformation(tok, class, Some(buf.as_mut_ptr().cast()), len.max(8), &mut len);
        let _ = CloseHandle(tok);
        r.map_err(|e| e.to_string())?;
        f(&*(buf.as_ptr() as *const T))
    }
}

fn is_elevated() -> bool {
    token_info::<TOKEN_ELEVATION>(TokenElevation, |e| Ok(if e.TokenIsElevated != 0 { "y" } else { "" }.into())).is_ok_and(|s| !s.is_empty())
}

fn token_in_group() -> bool {
    let Ok(sid) = Sid::parse(GROUP_SID) else { return false };
    let mut m = BOOL(0);
    unsafe { CheckTokenMembership(None, sid.0, &mut m) }.is_ok() && m.as_bool()
}

pub fn current_user_sid() -> Result<String, String> {
    token_info::<TOKEN_USER>(TokenUser, |u| unsafe {
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(u.User.Sid, &mut s).map_err(|e| e.to_string())?;
        let out = s.to_string().map_err(|e| e.to_string());
        let _ = LocalFree(Some(HLOCAL(s.0.cast())));
        out
    })
}

/// The group's local (possibly translated) name, which the NetLocalGroup APIs need.
fn group_name() -> Result<String, String> {
    let sid = Sid::parse(GROUP_SID)?;
    let (mut name, mut dom) = ([0u16; 256], [0u16; 256]);
    let (mut nl, mut dl, mut use_) = (256u32, 256u32, SID_NAME_USE::default());
    unsafe {
        LookupAccountSidW(PCWSTR::null(), sid.0, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(dom.as_mut_ptr())), &mut dl, &mut use_)
    }
    .map_err(|e| e.to_string())?;
    Ok(String::from_utf16_lossy(&name[..nl as usize]))
}

fn listed_in_group(user_sid: &str) -> bool {
    let (Ok(user), Ok(group)) = (Sid::parse(user_sid), group_name()) else { return false };
    let mut buf: *mut u8 = std::ptr::null_mut();
    let (mut read, mut total) = (0u32, 0u32);
    let rc = unsafe { NetLocalGroupGetMembers(PCWSTR::null(), &HSTRING::from(group), 0, &mut buf, MAX_PREFERRED_LENGTH, &mut read, &mut total, None) };
    if rc != 0 || buf.is_null() { return false; }
    let members = unsafe { std::slice::from_raw_parts(buf as *const LOCALGROUP_MEMBERS_INFO_0, read as usize) };
    let found = members.iter().any(|m| unsafe { EqualSid(m.lgrmi0_sid, user.0) }.is_ok());
    unsafe { let _ = NetApiBufferFree(Some(buf.cast())); }
    found
}

/// Runs in the elevated helper. The SID is passed in so an admin account doesn't add itself instead of the user.
pub fn join_group(user_sid: String) -> Result<(), String> {
    let user = Sid::parse(&user_sid)?;
    let info = LOCALGROUP_MEMBERS_INFO_0 { lgrmi0_sid: user.0 };
    let rc = unsafe { NetLocalGroupAddMembers(PCWSTR::null(), &HSTRING::from(group_name()?), 0, &info as *const _ as *const u8, 1) };
    if rc == 0 || rc == ERROR_MEMBER_IN_ALIAS { Ok(()) } else { Err(format!("Couldn't add you to Performance Log Users (error {rc})")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_access_reports_setup_needed() {
        assert_eq!(decide(false, false, false), Access::NeedsSetup);
        assert_eq!(decide(false, false, true), Access::SignOutPending);
        assert_eq!(decide(false, true, true), Access::Ready);
        assert_eq!(decide(true, false, false), Access::Ready);
    }

    #[test]
    fn sid_roundtrip_is_valid() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-5-"), "{sid}");
    }

    #[test]
    fn group_name_resolves() {
        assert!(!group_name().unwrap().is_empty());
    }

    /// Manual early-risk probe: run unelevated after setup + sign-out.
    #[test]
    #[ignore]
    fn probe_etw_as_perf_log_user() {
        use ferrisetw::{provider::Provider, trace::UserTrace};
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;
        println!("access: {:?}", check());
        for (name, guid) in [("DXGI", "CA11C036-0102-4A2D-A6AD-F03CFED5D3C9"), ("Kernel-Network", "7dd42a49-5329-4832-8dfd-43d979153a88")] {
            let n = Arc::new(AtomicU64::new(0));
            let c = n.clone();
            let p = Provider::by_guid(guid).add_callback(move |_r, _s| { c.fetch_add(1, Ordering::Relaxed); }).build();
            match UserTrace::new().named(format!("GND-Probe-{name}")).enable(p).start_and_process() {
                Ok(t) => { std::thread::sleep(std::time::Duration::from_secs(3)); let _ = t.stop(); println!("{name}: ok, {} events", n.load(Ordering::Relaxed)); }
                Err(e) => println!("{name}: FAILED {e:?}"),
            }
        }
    }
}
