export const PROTOCOL_VERSION: 2;
export const ENV_ENDPOINT: "AGENT_BUDDY_ENDPOINT";
export const ENV_DISABLE: "AGENT_BUDDY_DISABLE";
export const DEFAULT_QUERY_TIMEOUT_MS: 200;
export const DEFAULT_YIELD_TIMEOUT_MS: 15;
export const DEFAULT_YIELD_TTL_MS: 500;
export const DEFAULT_ENDPOINT: string;
export function resolveEndpoint(endpoint?: string): string;

type Tags<T extends string> = { readonly [V in T as Uppercase<V>]: V };
export type BuddyRole = "lead" | "model" | "rig" | "skin" | "anim" | "param" | "lookdev" | "code";
export type BuddyStatus = "idle" | "capture" | "search" | "busy" | "waiting" | "connecting" | "done" | "failed";
export type OravPhase = "observe" | "reflect" | "act" | "verify";
export type BuddyGesture =
  | "wave" | "nod" | "shake" | "jump" | "spin" | "bow" | "cheer"
  | "think" | "love" | "shrug" | "sleep" | "wake" | "attention"
  | "run" | "dash" | "brake" | "search" | "code" | "click" | "delete" | "clean" | "tweak" | "keyframe" | "build" | "read" | "oops" | "stretch" | "yawn"
  | "takeover" | "queue" | "capture" | "verify" | "pause" | "resume";
export const BuddyRole: Tags<BuddyRole>;
export const BuddyStatus: Tags<BuddyStatus>;
export const OravPhase: Tags<OravPhase>;
export const BuddyGesture: Tags<BuddyGesture>;
export const SEMANTIC_ACTIONS: Readonly<Record<string, BuddyGesture>>;

export interface ScreenPoint { x: number; y: number; }
export interface ScreenRect extends ScreenPoint { width: number; height: number; }
export interface TargetRef {
  pid?: number; hwnd?: number; app?: string; rect?: ScreenRect; element_ref?: string;
  label?: string; coord_space?: "screen_physical" | "screen_logical" | "window_normalized"; anchor?: string;
}
export type InteractionPhase = "begin" | "update" | "end" | "cancel";
export type InteractionKind =
  | { kind: "type"; text_len: number }
  | { kind: "click"; button: string }
  | { kind: "long_press"; hold_ms: number }
  | { kind: "drag"; from: ScreenPoint; to: ScreenPoint }
  | { kind: "scrub"; value: number }
  | { kind: "gizmo_transform"; mode: "translate" | "rotate" | "scale"; axis?: string; delta?: string }
  | { kind: "marquee_select"; shape: "box" | "lasso" }
  | { kind: "relay"; from_app: string; to_app: string; asset_kind?: string };

export interface SessionOptions { parent?: string; dccType?: string; target?: TargetRef; }
export interface StatusOptions { detail?: string; progress?: number; target?: TargetRef; }
/** Optional emit-envelope metadata, never a new status, event or snapshot property. */
export type ToolKind = "mcp" | "cua";
export interface OravOptions { ok?: boolean; detail?: string; target?: TargetRef; }
export interface ExpressOptions { text?: string; ttlMs?: number; /** Aim the cue: the body faces and beams toward this target. */ target?: TargetRef; }
export interface SpotlightOptions { focusHwnd?: number; blurHwnds?: number[]; }
export type BuddyEvent =
  | { type: "session_start"; session: string; role?: BuddyRole; label: string; parent?: string; dcc_type?: string; target?: TargetRef }
  | { type: "session_end"; session: string }
  | ({ type: "status"; session: string; status: BuddyStatus } & StatusOptions)
  | ({ type: "orav"; session: string; phase: OravPhase } & OravOptions)
  | ({ type: "express"; session: string; gesture?: BuddyGesture } & ExpressOptions)
  | { type: "interaction"; session: string; kind: InteractionKind; phase: InteractionPhase; target: TargetRef }
  | { type: "focus"; session: string; target: TargetRef }
  | { type: "spotlight"; active: boolean; focus_hwnd?: number; blur_hwnds?: number[] };

export interface ExpressionState { gesture: BuddyGesture; text?: string; started_at_ms: number; expires_at_ms: number; }

export interface TimestampedBuddyEvent { seq: number; timestamp_ms: number; event: BuddyEvent; }
export interface InteractionState {
  kind: InteractionKind; target: TargetRef; phase: InteractionPhase; started_at_ms: number; updated_at_ms: number;
}
export interface SessionSnapshot {
  session: string; role: BuddyRole; parent?: string; label: string; dcc_type?: string;
  status: BuddyStatus; detail?: string; progress?: number; orav_phase?: OravPhase; orav_ok?: boolean;
  active_interaction?: InteractionState; expression?: ExpressionState;
  target?: TargetRef; spawned_at_ms: number; updated_at_ms: number;
}
export interface DaemonSnapshot {
  protocol_version: number; seq: number; timestamp_ms: number; yielded: boolean;
  aggregate_status: BuddyStatus; active_focus?: TargetRef; sessions: SessionSnapshot[]; recent_events: TimestampedBuddyEvent[];
}
export interface YieldOverlayOptions { hwnd?: number; timeoutMs?: number; ttlMs?: number; }
export interface YieldOverlayAck { token: number; yielded: boolean; elapsedMs: number; }

export class BuddyClient {
  constructor();
  static noop(): BuddyClient;
  static tryConnect(endpoint?: string): Promise<BuddyClient>;
  readonly endpoint: string | null;
  readonly isConnected: boolean;
  close(): void;
  emit(event: BuddyEvent): boolean;
  sessionStart(session: string, role?: BuddyRole, label?: string, options?: SessionOptions): boolean;
  sessionEnd(session: string): boolean;
  emitStatus(session: string, status: BuddyStatus, options?: StatusOptions & { toolKind?: ToolKind }): boolean;
  emitOrav(session: string, phase: OravPhase, options?: OravOptions): boolean;
  express(session: string, gesture?: BuddyGesture, options?: ExpressOptions): boolean;
  say(session: string, text: string, options?: { ttlMs?: number }): boolean;
  act(session: string, verb: string, options?: ExpressOptions): boolean;
  emitInteraction(session: string, kind: InteractionKind, target?: TargetRef, phase?: InteractionPhase): boolean;
  focus(session: string, target?: TargetRef): boolean;
  spotlight(active: boolean, options?: SpotlightOptions): boolean;
  ping(timeoutMs?: number): Promise<boolean>;
  query(session?: string, timeoutMs?: number): Promise<DaemonSnapshot | null>;
  yieldOverlay(options?: YieldOverlayOptions): Promise<YieldOverlayAck>;
  restoreOverlay(token: number): boolean;
}
