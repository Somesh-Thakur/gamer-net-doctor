export type Grade = "A" | "B" | "C" | "D" | "F";
export type QuickResult = {
  down_mbps: number; up_mbps: number; idle_ping_ms: number; jitter_ms: number; loss_pct: number;
  loaded_ping_ms: number; grade: Grade; gateway_loss_pct: number | null; gateway_rtts_ms: number[];
};
export type RegionPing = { code: string; name: string; median_ms: number | null; loss_pct: number };

export type Where = "Pc" | "Wifi" | "Router" | "Isp";
export type Severity = "Bad" | "Warn" | "Info";
export type Fix =
  | { type: "SetDns"; primary: string; secondary: string }
  | { type: "DisableWifiPowerSaving" }
  | { type: "SetPowerPlanBalanced" }
  | { type: "CloseApps"; pids: number[]; names: string[] };
export type Action = ({ kind: "Fix" } & Fix) | { kind: "Advice"; steps: string[]; open: string | null };
export type Finding = { id: string; severity: Severity; location: Where; title: string; explain: string; action: Action; preselect: boolean };
export type DeepScanResult = { quick: QuickResult; findings: Finding[]; net_bytes_known: boolean };
export type ApplyReport = { applied: string[]; failed: [string, string][] };

/** Strip the serde tag so the Fix can be sent back to Rust. */
export function fixOf(a: Action): Fix | null {
  if (a.kind !== "Fix") return null;
  const { kind, ...fix } = a;
  return fix as Fix;
}

// Shared between screens for the session (not persisted).
export const app = $state<{ quick: QuickResult | null; myRegion: RegionPing | null }>({ quick: null, myRegion: null });

export function goodToGame(q: QuickResult): boolean {
  return q.idle_ping_ms < 60 && q.jitter_ms < 10 && q.loss_pct < 1 && (q.grade === "A" || q.grade === "B");
}

// ---- Game monitor (mirrors src-tauri/src/monitor) ----
export type Access = "Ready" | "NeedsSetup" | "SignOutPending";
export type FrameStats = { fps: number; low1: number; low01: number; min_fps: number; max_fps: number; stability_pct: number; frames: number };
export type Sample = {
  cpu_pct: number | null; cores_pct: number[]; cpu_ghz: number | null; gpu_pct: number | null; gpu_mhz: number | null;
  gpu_temp_c: number | null; gpu_power_pct: number | null; fan_rpm: number | null; vram_used_mb: number | null;
  vram_total_mb: number | null; ram_used_mb: number | null; ram_total_mb: number | null;
};
export type MonitorEvent = { t: number; kind: "PingSpike" | "FpsDrop"; cause: string; evidence: string };
export type Series = (number | null)[];
export type History = {
  fps: Series; cpu: Series; ghz: Series; gpu: Series; gpu_mhz: Series; gpu_temp: Series; gpu_power: Series;
  fan: Series; vram: Series; ram: Series; server: Series; gateway: Series;
};
export type Report = { game: string; started: string; secs: number; stats: FrameStats; events: MonitorEvent[]; folder: string | null };
export type Snapshot = {
  game: string | null; presenting: [number, string][]; live: FrameStats | null; frame_ms_10s: number[]; sample: Sample;
  net: { jitter_ms: number | null; loss_pct: number | null }; server_ms: number | null; gateway_ms: number | null;
  history: History; events: MonitorEvent[]; recording: boolean; report: Report | null; error: string | null;
};
