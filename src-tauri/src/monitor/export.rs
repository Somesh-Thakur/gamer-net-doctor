//! CSV export of a session or recording: frames.csv, sensors.csv, events.csv in Documents\Gamer Net Doctor\<game> <time>\.
pub use super::service::{Capture, Row};
use super::verdict::{Event, Kind};
use std::fmt::Write;
use std::path::{Path, PathBuf};

pub fn folder_name(game: &str, started: &str) -> String {
    let g = game.strip_suffix(".exe").or_else(|| game.strip_suffix(".EXE")).unwrap_or(game);
    let g: String = g.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    format!("{g} {started}")
}

/// Documents\Gamer Net Doctor (follows a Documents folder moved to OneDrive).
pub fn export_root() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let docs = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None) }.ok().map(|p| unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        PathBuf::from(s)
    });
    docs.unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Documents")).join("Gamer Net Doctor")
}

/// Path without the `\?` prefix `canonicalize` adds; Explorer doesn't understand it.
pub fn plain_path(p: &Path) -> String {
    let s = p.display().to_string();
    s.strip_prefix(r"\?\").map(str::to_string).unwrap_or(s)
}

/// Creates `want`, or "`want` (2)", "(3)"… if it already exists.
pub fn unique_dir(want: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(want.parent().unwrap_or(want))?;
    for n in 1.. {
        let p = if n == 1 { want.to_path_buf() } else { PathBuf::from(format!("{} ({n})", want.display())) };
        match std::fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

pub fn frames_csv(frames: &[f32]) -> String {
    let mut s = String::from("time_s,frame_ms\n");
    let mut t = 0.0f64;
    for &ms in frames {
        t += ms as f64 / 1000.0;
        let _ = writeln!(s, "{t:.4},{ms:.3}");
    }
    s
}

fn cell(v: Option<f64>, decimals: usize) -> String { v.map(|x| format!("{x:.decimals$}")).unwrap_or_default() }

pub fn sensors_csv(rows: &[Row]) -> String {
    let mut s = String::from("time_s,fps,cpu_pct,cpu_ghz,gpu_pct,gpu_mhz,gpu_temp_c,gpu_power_pct,fan_rpm,vram_used_mb,vram_total_mb,ram_used_mb,server_ping_ms,gateway_ping_ms\n");
    for r in rows {
        let (x, m) = (&r.second, &r.sample);
        let cells = [
            x.t.to_string(), cell(x.fps, 1), cell(m.cpu_pct, 1), cell(m.cpu_ghz, 2), cell(m.gpu_pct, 1), cell(m.gpu_mhz, 0),
            cell(m.gpu_temp_c, 1), cell(m.gpu_power_pct, 1), m.fan_rpm.map(|f| f.to_string()).unwrap_or_default(), cell(m.vram_used_mb, 0),
            cell(m.vram_total_mb, 0), cell(m.ram_used_mb, 0), cell(x.server_ms, 1), cell(x.gateway_ms, 1),
        ];
        let _ = writeln!(s, "{}", cells.join(","));
    }
    s
}

fn quote(v: &str) -> String {
    if v.contains([',', '"', '\n']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() }
}

pub fn events_csv(events: &[Event]) -> String {
    let mut s = String::from("time_s,kind,cause,evidence\n");
    for e in events {
        let kind = match e.kind { Kind::PingSpike => "Ping spike", Kind::FpsDrop => "FPS drop" };
        let _ = writeln!(s, "{},{kind},{},{}", e.t, quote(&e.cause), quote(&e.evidence));
    }
    s
}

/// Writes the three CSV files into a new folder under `root`; returns the folder.
pub fn write(root: &Path, c: &Capture) -> std::io::Result<PathBuf> {
    let dir = unique_dir(&root.join(folder_name(&c.game, &c.started)))?;
    std::fs::write(dir.join("frames.csv"), frames_csv(&c.frames))?;
    std::fs::write(dir.join("sensors.csv"), sensors_csv(&c.rows))?;
    std::fs::write(dir.join("events.csv"), events_csv(&c.events))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::sensors::Sample;
    use crate::monitor::verdict::{Event, Kind, Second};

    #[test]
    fn folder_name_sanitized() {
        assert_eq!(folder_name("Half:Life?", "2026-12-10 21-05"), "Half_Life_ 2026-12-10 21-05");
        assert_eq!(folder_name("RE2.exe", "2026-12-10 21-05"), "RE2 2026-12-10 21-05");
    }

    #[test]
    fn missing_values_are_empty_cells() {
        let row = Row { second: Second { t: 3, fps: Some(60.0), ..Default::default() }, sample: Sample { cpu_pct: Some(12.5), ram_used_mb: Some(8000.0), ..Default::default() } };
        let csv = sensors_csv(&[row]);
        let mut lines = csv.lines();
        assert_eq!(lines.next().unwrap(), "time_s,fps,cpu_pct,cpu_ghz,gpu_pct,gpu_mhz,gpu_temp_c,gpu_power_pct,fan_rpm,vram_used_mb,vram_total_mb,ram_used_mb,server_ping_ms,gateway_ping_ms");
        assert_eq!(lines.next().unwrap(), "3,60.0,12.5,,,,,,,,,8000,,");
    }

    #[test]
    fn frames_time_is_cumulative() {
        assert_eq!(frames_csv(&[10.0, 20.0]), "time_s,frame_ms\n0.0100,10.000\n0.0300,20.000\n");
    }

    #[test]
    fn event_with_comma_is_quoted() {
        let e = Event { t: 7, kind: Kind::FpsDrop, cause: "Your GPU was maxed out".into(), evidence: "GPU 99%, game at 41 FPS (usual 92)".into() };
        assert_eq!(events_csv(&[e]), "time_s,kind,cause,evidence\n7,FPS drop,Your GPU was maxed out,\"GPU 99%, game at 41 FPS (usual 92)\"\n");
    }

    #[test]
    fn same_minute_gets_a_new_folder() {
        let base = std::env::temp_dir().join(format!("gnd-export-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let a = unique_dir(&base.join("G 2026-12-10 21-05")).unwrap();
        let b = unique_dir(&base.join("G 2026-12-10 21-05")).unwrap();
        assert_ne!(a, b);
        assert!(b.ends_with("G 2026-12-10 21-05 (2)"));
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod review_tests {
    #[test]
    fn explorer_gets_a_plain_path() {
        assert_eq!(super::plain_path(std::path::Path::new(r"\?\C:\Users\a\Documents\Gamer Net Doctor\x")), r"C:\Users\a\Documents\Gamer Net Doctor\x");
    }
}
