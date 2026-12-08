import type { DaemonSnapshot, TimestampedBuddyEvent } from "./index.cjs";
export type { BuddyEvent, DaemonSnapshot, TimestampedBuddyEvent } from "./index.cjs";

export interface DaemonHealth {
  ok: boolean; service: string; version: string; protocol_version: number; pid: number; http_addr: string | null;
}

export class WebBuddyClient {
  constructor(baseUrl?: string);
  baseUrl: string;
  health(): Promise<DaemonHealth | null>;
  snapshot(): Promise<DaemonSnapshot | null>;
  subscribe(onEvent: (event: TimestampedBuddyEvent) => void, onError?: (event: Event) => void): () => void;
  subscribeSnapshots(onSnapshot: (snapshot: DaemonSnapshot) => void, onError?: (event: Event) => void): () => void;
}
export default WebBuddyClient;
