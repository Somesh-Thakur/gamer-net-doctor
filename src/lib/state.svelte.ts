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
