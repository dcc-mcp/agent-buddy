export const PROTOCOL_VERSION: 1;
export const ENV_ENDPOINT: "AGENT_BUDDY_ENDPOINT";
export const ENV_DISABLE: "AGENT_BUDDY_DISABLE";
export const DEFAULT_YIELD_TIMEOUT_MS: 15;
export const DEFAULT_YIELD_TTL_MS: 500;
export const DEFAULT_ENDPOINT: string;

export type BuddyPhaseValue = "standby" | "observe" | "reflect" | "act" | "verify";
export const BuddyPhase: Readonly<{
  STANDBY: "standby";
  OBSERVE: "observe";
  REFLECT: "reflect";
  ACT: "act";
  VERIFY: "verify";
}>;

export type BuddyMoodValue = "idle" | "curious" | "focused" | "success" | "warning" | "error";
export const BuddyMood: Readonly<{
  IDLE: "idle";
  CURIOUS: "curious";
  FOCUSED: "focused";
  SUCCESS: "success";
  WARNING: "warning";
  ERROR: "error";
}>;

export interface ScreenPoint {
  x: number;
  y: number;
}

export type ProgressStatus = "running" | "succeeded" | "failed" | "cancelled";
export interface ProgressOptions {
  /** Omit if the total is unknown. Zero is a known empty task. */
  total?: number;
  unit?: string;
}

export type ActionSource = "cli" | "cua" | "mcp";
export type ActionKind = "command" | "click" | "scroll" | "tab_switch" | "tool_call" | "keyframe" | "verify";
export interface ActionOptions {
  label?: string;
  /** Relative to the target surface, top-left origin; both coordinates in [0, 1]. */
  target?: ScreenPoint;
}

export interface PhaseOptions {
  mood?: BuddyMoodValue;
  agentId?: string;
  appType?: string;
  windowId?: number;
  toolName?: string;
  summary?: string;
}

export interface LidarScanOptions {
  windowId?: number;
  agentId?: string;
  label?: string;
}

export interface CursorMoveOptions {
  paramOrigin?: ScreenPoint;
  label?: string;
}

export interface SpotlightOptions {
  focusWindowId?: number;
  blurWindowIds?: number[];
}

export interface YieldOverlayOptions {
  windowId?: number;
  timeoutMs?: number;
  ttlMs?: number;
}

export interface YieldOverlayAck {
  token: number;
  yielded: boolean;
  elapsedMs: number;
}

export function resolveEndpoint(): string;

export class BuddyClient {
  static noop(): BuddyClient;
  static tryConnect(endpoint?: string): Promise<BuddyClient>;

  readonly isConnected: boolean;
  readonly endpoint: string | null;

  close(): void;
  emit(event: Record<string, unknown>): boolean;
  emitPhase(phase: BuddyPhaseValue, options?: PhaseOptions): boolean;
  emitAction(agentId: string, source: ActionSource, kind: ActionKind, options?: ActionOptions): boolean;
  emitProgress(agentId: string, taskId: string, completed: number, status: ProgressStatus, options?: ProgressOptions): boolean;
  emitLidarScan(options?: LidarScanOptions): boolean;
  emitCursorMove(agentId: string, x: number, y: number, options?: CursorMoveOptions): boolean;
  emitSpotlight(active: boolean, options?: SpotlightOptions): boolean;
  yieldOverlay(options?: YieldOverlayOptions): Promise<YieldOverlayAck>;
  restoreOverlay(token: number): boolean;
  ping(timeoutMs?: number): Promise<boolean>;
}
