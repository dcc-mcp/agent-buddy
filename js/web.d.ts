import type { DaemonSnapshot, TimestampedBodyEvent } from "./index.cjs";
export type { BodyEvent, DaemonSnapshot, TimestampedBodyEvent } from "./index.cjs";

export interface DaemonHealth {
  ok: boolean; service: string; version: string; protocol_version: number; pid: number; http_addr: string | null;
}

export class WebBodyClient {
  constructor(baseUrl?: string);
  baseUrl: string;
  health(): Promise<DaemonHealth | null>;
  snapshot(): Promise<DaemonSnapshot | null>;
  subscribe(onEvent: (event: TimestampedBodyEvent) => void, onError?: (event: Event) => void): () => void;
  subscribeSnapshots(onSnapshot: (snapshot: DaemonSnapshot) => void, onError?: (event: Event) => void): () => void;
}
export { WebBodyClient as WebBuddyClient, WebBodyClient as default };
