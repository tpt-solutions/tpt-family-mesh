// SPDX-License-Identifier: MIT OR Apache-2.0
// Hub Mode client (spec 7.1): one WebSocket to tpt-cortex's /mesh endpoint,
// with reconnect and exponential backoff.
import { hubToken, isChallengeNonce } from './hubAuth';

export type HubEvent =
  | { type: 'online'; peers: string[] }
  | { type: 'offline' }
  | { type: 'peers'; peers: string[] }
  | { type: 'signal'; from: string; payload: unknown }
  | { type: 'error'; message: string };

export interface HubOptions {
  url: string;
  peerId: string;
  familyKey: string;
  onEvent: (e: HubEvent) => void;
  /** Milliseconds before the first reconnect. Tests use a small value. */
  baseDelayMs?: number;
}

export class HubClient {
  private ws?: WebSocket;
  private attempts = 0;
  private timer?: ReturnType<typeof setTimeout>;
  private closed = true;

  constructor(private opts: HubOptions) {}

  static defaultUrl(): string {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    return `${proto}//${location.host}/mesh`;
  }

  start(): void {
    this.closed = false;
    this.connect();
  }

  stop(): void {
    this.closed = true;
    clearTimeout(this.timer);
    this.ws?.close();
    this.ws = undefined;
  }

  get connected(): boolean {
    return this.ws?.readyState === WebSocket.OPEN;
  }

  send(to: string, payload: unknown): void {
    if (!this.connected) {
      throw new Error('hub is not connected');
    }
    this.ws!.send(JSON.stringify({ type: 'signal', to, payload }));
  }

  private connect(): void {
    const ws = new WebSocket(this.opts.url);
    this.ws = ws;
    // The server speaks first with a challenge. We register only after it arrives.
    ws.onmessage = (e) => this.handle(String(e.data));
    ws.onclose = () => {
      if (this.ws === ws) this.ws = undefined;
      this.opts.onEvent({ type: 'offline' });
      if (!this.closed) this.scheduleReconnect();
    };
  }

  private handle(text: string): void {
    let msg: Record<string, unknown>;
    try {
      msg = JSON.parse(text);
    } catch {
      return;
    }
    switch (msg.type) {
      case 'challenge':
        if (!isChallengeNonce(msg.nonce)) {
          this.ws?.close();
          return;
        }
        hubToken(this.opts.familyKey, this.opts.peerId, msg.nonce)
          .then((token) => {
            this.ws?.send(JSON.stringify({ type: 'register', peer_id: this.opts.peerId, token }));
          })
          .catch(() => this.ws?.close());
        break;
      case 'registered':
        this.attempts = 0;
        this.opts.onEvent({ type: 'online', peers: (msg.peers as string[]) ?? [] });
        break;
      case 'peers':
        this.opts.onEvent({ type: 'peers', peers: (msg.peers as string[]) ?? [] });
        break;
      case 'signal':
        this.opts.onEvent({ type: 'signal', from: String(msg.from), payload: msg.payload });
        break;
      case 'error':
        this.opts.onEvent({ type: 'error', message: String(msg.message) });
        // A refused registration would fail the same way again, so stop retrying.
        if (msg.message === 'authentication failed') this.stop();
        break;
    }
  }

  private scheduleReconnect(): void {
    const base = this.opts.baseDelayMs ?? 1000;
    const delay = Math.min(30_000, base * 2 ** this.attempts) + Math.random() * 250;
    this.attempts += 1;
    this.timer = setTimeout(() => this.connect(), delay);
  }
}
