import type {
  ActionKind,
  ActionOptions,
  ActionSource,
  BuddyPhaseValue,
  CursorMoveOptions,
  LidarScanOptions,
  PhaseOptions,
  ProgressOptions,
  ProgressStatus,
  SpotlightOptions,
  YieldOverlayAck,
  YieldOverlayOptions,
} from "./index.js";

export { BuddyMood, BuddyPhase } from "./index.js";

export type { ActionKind, ActionOptions, ActionSource, ProgressOptions, ProgressStatus } from "./index.js";

export interface DaemonHealth {
  ok: boolean;
  /** Present on daemons with explicit capability discovery. */
  service?: "agent-buddy";
  event_types?: string[];
  version: string;
  protocol_version: number;
  phase: BuddyPhaseValue;
  yielded: boolean;
  events_processed: number;
}

export class WebBuddyClient {
  readonly baseUrl: string;
  constructor(baseUrl?: string);

  health(): Promise<DaemonHealth | null>;
  emit(event: Record<string, unknown>): Promise<boolean>;
  emitPhase(phase: BuddyPhaseValue, options?: PhaseOptions): Promise<boolean>;
  emitAction(agentId: string, source: ActionSource, kind: ActionKind, options?: ActionOptions): Promise<boolean>;
  emitProgress(agentId: string, taskId: string, completed: number, status: ProgressStatus, options?: ProgressOptions): Promise<boolean>;
  emitLidarScan(options?: LidarScanOptions): Promise<boolean>;
  emitCursorMove(
    agentId: string,
    x: number,
    y: number,
    options?: CursorMoveOptions
  ): Promise<boolean>;
  emitSpotlight(active: boolean, options?: SpotlightOptions): Promise<boolean>;
  yieldOverlay(options?: YieldOverlayOptions): Promise<YieldOverlayAck>;
  restoreOverlay(token: number): Promise<boolean>;
  subscribe(
    onEvent: (event: Record<string, unknown>) => void,
    onError?: (err: Event) => void
  ): () => void;
}

export default WebBuddyClient;
