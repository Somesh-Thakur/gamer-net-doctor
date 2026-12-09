use serde::Serialize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Band { G2_4, G5, G6 }

#[derive(Debug, Clone, Serialize)]
pub struct WifiInfo {
    pub ssid: String,
    pub rssi_dbm: i32,
    pub channel: u32,
    pub band: Band,
    pub link_mbps: u32,
    pub same_channel_networks: u32,
    pub other_band_ssid_visible: bool,
    pub driver_date: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub enum WifiState { NotOnWifi, NoLocationAccess, Connected(WifiInfo) }

pub fn band_from_freq_khz(f: u32) -> Band {
    match f / 1000 {
        m if m < 3000 => Band::G2_4,
        m if m >= 5925 => Band::G6,
        _ => Band::G5,
    }
}

pub fn channel_from_freq_khz(f: u32) -> u32 {
    let m = f / 1000;
    match band_from_freq_khz(f) {
        Band::G2_4 if m == 2484 => 14,
        Band::G2_4 => (m.saturating_sub(2407)) / 5,
        Band::G5 => (m.saturating_sub(5000)) / 5,
        Band::G6 => (m.saturating_sub(5950)) / 5,
    }
}

/// Networks sharing airtime with `my_channel`. 2.4 GHz channels overlap within ±4.
pub fn congestion(my_channel: u32, band: Band, others: &[u32]) -> u32 {
    others
        .iter()
        .filter(|&&c| if band == Band::G2_4 { c.abs_diff(my_channel) <= 4 } else { c == my_channel })
        .count() as u32
}

const ERROR_ACCESS_DENIED: u32 = 5;

struct Wlan(HANDLE);
impl Drop for Wlan {
    fn drop(&mut self) { unsafe { WlanCloseHandle(self.0, None); } }
}

fn ssid_str(s: &DOT11_SSID) -> String {
    String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned()
}

pub fn read() -> WifiState {
    unsafe {
        let (mut ver, mut h) = (0u32, HANDLE::default());
        if WlanOpenHandle(2, None, &mut ver, &mut h) != 0 { return WifiState::NotOnWifi; }
        let wlan = Wlan(h);
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(wlan.0, None, &mut list) != 0 || list.is_null() { return WifiState::NotOnWifi; }
        let ifaces = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize).to_vec();
        WlanFreeMemory(list as _);
        let Some(iface) = ifaces.iter().find(|i| i.isState == wlan_interface_state_connected) else {
            return WifiState::NotOnWifi;
        };
        let guid = iface.InterfaceGuid;

        let (mut size, mut data) = (0u32, std::ptr::null_mut());
        let rc = WlanQueryInterface(wlan.0, &guid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
        if rc == ERROR_ACCESS_DENIED { return WifiState::NoLocationAccess; }
        if rc != 0 || data.is_null() { return WifiState::NotOnWifi; }
        let conn = *(data as *const WLAN_CONNECTION_ATTRIBUTES);
        WlanFreeMemory(data as _);
        let assoc = conn.wlanAssociationAttributes;
        let ssid = ssid_str(&assoc.dot11Ssid);
        // Location off on Windows 11 24H2+ can return success with blanked fields.
        if ssid.is_empty() { return WifiState::NoLocationAccess; }

        let mut bss: *mut WLAN_BSS_LIST = std::ptr::null_mut();
        let rc = WlanGetNetworkBssList(wlan.0, &guid, None, dot11_BSS_type_any, false, None, &mut bss);
        if rc == ERROR_ACCESS_DENIED { return WifiState::NoLocationAccess; }
        let entries = if rc == 0 && !bss.is_null() {
            let v = std::slice::from_raw_parts((*bss).wlanBssEntries.as_ptr(), (*bss).dwNumberOfItems as usize).to_vec();
            WlanFreeMemory(bss as _);
            v
        } else {
            vec![]
        };

        let mine = entries.iter().find(|e| e.dot11Bssid == assoc.dot11Bssid);
        let freq = mine.map(|e| e.ulChCenterFrequency).unwrap_or(0);
        let band = band_from_freq_khz(freq);
        let channel = channel_from_freq_khz(freq);
        let others: Vec<u32> = entries
            .iter()
            .filter(|e| e.dot11Bssid != assoc.dot11Bssid && band_from_freq_khz(e.ulChCenterFrequency) == band)
            .map(|e| channel_from_freq_khz(e.ulChCenterFrequency))
            .collect();
        let other_band_ssid_visible = entries
            .iter()
            .any(|e| ssid_str(&e.dot11Ssid) == ssid && band_from_freq_khz(e.ulChCenterFrequency) != band);

        WifiState::Connected(WifiInfo {
            rssi_dbm: mine.map(|e| e.lRssi).unwrap_or(-100),
            channel,
            band,
            link_mbps: assoc.ulRxRate / 1000,
            same_channel_networks: congestion(channel, band, &others),
            other_band_ssid_visible,
            driver_date: driver_date(),
            ssid,
        })
    }
}

/// Driver date of the WiFi adapter, `yyyy-MM-dd`.
/// shortcut: shells out to PowerShell Get-NetAdapter (~1 s, once per deep scan); switch to SetupAPI DEVPKEY_Device_DriverDate if that cost matters.
fn driver_date() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "(Get-NetAdapter -Physical | Where-Object { $_.NdisPhysicalMedium -eq 9 } | Select-Object -First 1).DriverDate"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (s.len() == 10).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn band_24() { assert_eq!(band_from_freq_khz(2_437_000), Band::G2_4); }
    #[test] fn band_5() { assert_eq!(band_from_freq_khz(5_180_000), Band::G5); }
    #[test] fn band_6() { assert_eq!(band_from_freq_khz(5_955_000), Band::G6); }
    #[test] fn chan_6() { assert_eq!(channel_from_freq_khz(2_437_000), 6); }
    #[test] fn chan_14() { assert_eq!(channel_from_freq_khz(2_484_000), 14); }
    #[test] fn chan_36() { assert_eq!(channel_from_freq_khz(5_180_000), 36); }
    #[test] fn chan_6g_1() { assert_eq!(channel_from_freq_khz(5_955_000), 1); }
    #[test] fn overlap_24() { assert_eq!(congestion(6, Band::G2_4, &[1, 3, 6, 11, 9]), 3); } // 3, 6, 9 are within ±4
    #[test] fn exact_5ghz() { assert_eq!(congestion(36, Band::G5, &[36, 40, 36]), 2); }
    #[test]
    #[ignore = "needs a WiFi adapter"]
    fn live_read() { println!("{:#?}", read()); }
}
