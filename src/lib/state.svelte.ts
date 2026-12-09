export type Grade = "A" | "B" | "C" | "D" | "F";
export type QuickResult = {
  down_mbps: number; up_mbps: number; idle_ping_ms: number; jitter_ms: number; loss_pct: number;
  loaded_ping_ms: number; grade: Grade; gateway_loss_pct: number | null; gateway_rtts_ms: number[];
};
export type RegionPing = { code: string; name: string; median_ms: number | null; loss_pct: number };

// Shared between screens for the session (not persisted).
export const app = $state<{ quick: QuickResult | null; myRegion: RegionPing | null }>({ quick: null, myRegion: null });

export function goodToGame(q: QuickResult): boolean {
  return q.idle_ping_ms < 60 && q.jitter_ms < 10 && q.loss_pct < 1 && (q.grade === "A" || q.grade === "B");
}
