//! Release gate: our FPS, 1% low and 0.1% low must be within 1% of PresentMon's on the same run.
//! Run: $env:OURS="...\frames.csv"; $env:PM="...\pm.csv"; cargo test --test presentmon_compare -- --nocapture
use gnd_lib::monitor::frames::frame_stats;

#[test]
fn align_finds_shift() {
    let ours: Vec<f32> = (0..200).map(|i| 10.0 + (i % 7) as f32).collect();
    let mut pm: Vec<f32> = vec![3.0, 50.0, 4.0, 8.0, 9.0];
    pm.extend(&ours[..180]);
    let (a, b) = align(&ours, &pm);
    assert_eq!(a, b);
    assert_eq!(a.len(), 180);
}

#[test]
fn reads_both_formats() {
    assert_eq!(frame_times("time_s,frame_ms\n0.0100,10.000\n0.0300,20.000\n", None), vec![10.0, 20.0]);
    let pm = "Application,ProcessID,MsBetweenPresents\nre2.exe,1,16.5\ndwm.exe,2,8.0\nre2.exe,1,NA\nre2.exe,1,17.0\n";
    assert_eq!(frame_times(pm, None), vec![16.5, 17.0], "most common application, NA skipped");
}

/// Frame times (ms) from our frames.csv or a PresentMon CSV (`MsBetweenPresents`, one application).
fn frame_times(csv: &str, app: Option<&str>) -> Vec<f32> {
    let mut lines = csv.trim_start_matches('\u{feff}').lines();
    let head: Vec<&str> = lines.next().unwrap_or_default().split(',').map(str::trim).collect();
    let col = |n: &str| head.iter().position(|h| h.eq_ignore_ascii_case(n));
    if let Some(ms) = col("frame_ms") {
        return lines.filter_map(|l| l.split(',').nth(ms)?.trim().parse().ok()).collect();
    }
    let (ms, appc) = (col("MsBetweenPresents").expect("PresentMon CSV needs MsBetweenPresents"), col("Application").expect("needs Application"));
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').map(str::trim).collect()).collect();
    // One process: the one with the most frames (two windows of the same exe are separate processes).
    let pidc = col("ProcessID").expect("needs ProcessID");
    let mut n = std::collections::HashMap::<(&str, &str), usize>::new();
    for r in rows.iter().filter(|r| app.is_none_or(|a| r.get(appc) == Some(&a))) {
        if let (Some(a), Some(p)) = (r.get(appc), r.get(pidc)) { *n.entry((*a, *p)).or_default() += 1; }
    }
    let target = n.into_iter().max_by_key(|(_, c)| *c).map(|(k, _)| k).unwrap_or_default();
    rows.iter().filter(|r| r.get(appc).copied() == Some(target.0) && r.get(pidc).copied() == Some(target.1)).filter_map(|r| r.get(ms)?.parse().ok()).collect()
}

/// Both tools see the same presents but start and stop at different moments. Find the shift that best lines
/// the two frame-time series up (no clock units involved), and return only the frames both captured.
fn align(ours: &[f32], pm: &[f32]) -> (Vec<f32>, Vec<f32>) {
    const MIN_OVERLAP: usize = 100;
    let mut best = (f64::MAX, 0isize);
    let max_shift = ours.len().max(pm.len()) as isize;
    for shift in -max_shift..=max_shift {
        // pm[i + shift] lines up with ours[i]
        let (o0, p0) = if shift >= 0 { (0, shift as usize) } else { ((-shift) as usize, 0) };
        if o0 >= ours.len() || p0 >= pm.len() { continue; }
        let n = (ours.len() - o0).min(pm.len() - p0);
        if n < MIN_OVERLAP.min(ours.len().min(pm.len())) { continue; }
        // Score on the first 500 shared frames only: enough to lock on, and fast on long runs.
        let err = (0..n.min(500)).map(|i| (ours[o0 + i] - pm[p0 + i]).abs() as f64).sum::<f64>() / n.min(500) as f64;
        if err < best.0 { best = (err, shift); }
    }
    let shift = best.1;
    let (o0, p0) = if shift >= 0 { (0, shift as usize) } else { ((-shift) as usize, 0) };
    let n = (ours.len().saturating_sub(o0)).min(pm.len().saturating_sub(p0));
    (ours[o0..o0 + n].to_vec(), pm[p0..p0 + n].to_vec())
}

#[test]
fn matches_presentmon() {
    let (Ok(ours), Ok(pm)) = (std::env::var("OURS"), std::env::var("PM")) else {
        eprintln!("set OURS (our frames.csv) and PM (PresentMon CSV) to run the accuracy gate");
        return;
    };
    let app = std::env::var("PM_APP").ok();
    let a = frame_times(&std::fs::read_to_string(ours).unwrap(), None);
    let b = frame_times(&std::fs::read_to_string(pm).unwrap(), app.as_deref());
    let (a, b) = align(&a, &b);
    let (x, y) = (frame_stats(&a).expect("our frames"), frame_stats(&b).expect("PresentMon frames"));
    let pct = |u: f64, v: f64| (u - v).abs() / v * 100.0;
    println!("compared {} frames", a.len());
    for (name, u, v) in [("FPS", x.fps, y.fps), ("1% low", x.low1, y.low1), ("0.1% low", x.low01, y.low01)] {
        println!("{name:>9}: ours {u:.2}  PresentMon {v:.2}  diff {:.2}%", pct(u, v));
        assert!(pct(u, v) <= 1.0, "{name} differs by more than 1%");
    }
}

#[test]
fn align_is_fast_on_long_runs() {
    let ours: Vec<f32> = (0..30_000).map(|i| 8.0 + ((i * 7919) % 13) as f32 * 0.3).collect();
    let pm: Vec<f32> = ours[40..].to_vec();
    let t = std::time::Instant::now();
    let (a, b) = align(&ours, &pm);
    assert_eq!(a, b);
    assert!(t.elapsed().as_secs_f64() < 2.0, "align took {:?}", t.elapsed());
}

#[test]
fn reads_presentmon_file_with_bom() {
    let pm = "\u{feff}Application,ProcessID,MsBetweenPresents\ngodot.exe,1,16.5\n";
    assert_eq!(frame_times(pm, None), vec![16.5]);
}

#[test]
fn picks_one_process_not_one_name() {
    let pm = "Application,ProcessID,MsBetweenPresents\ngodot.exe,1,99.0\ngodot.exe,2,10.0\ngodot.exe,2,11.0\n";
    assert_eq!(frame_times(pm, None), vec![10.0, 11.0]);
}
