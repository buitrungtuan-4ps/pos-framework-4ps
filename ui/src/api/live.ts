// The live link: one WebSocket to the edge's `/ws`, reconnecting on its own, feeding committed
// events into a handler. This is what makes a second device see a change the first one made
// (ADR-0018) — the fan-out is the store's shared truth, and being offline (from the cloud) is a
// normal working state, so the only "connected" this reports is to the edge on the LAN.
//
// # A link that drops picks up where it left off
//
// Every frame the edge publishes carries its `stream_id` and `sequence`, and this remembers the last
// one it applied. On a reconnect it names that position (`/ws?stream_id=…&after_sequence=…`) and the
// edge sends what happened meanwhile before the live stream carries on, so a kitchen display that
// lost Wi-Fi for twenty seconds still gets the fires from those twenty seconds. Before this it came
// back to the live stream alone and never knew what it had missed.
//
// Whenever that cannot be done completely the answer is the reload a `resync` already makes: the
// edge says `resync` when it cannot replay from the position (the device was away too long, or the
// edge restarted), and this treats as a gap any frame that does not continue the stream it holds.
//
// A socket that holds no position — every first connect, and a reconnect before the first frame —
// asks for the same answer, because it cannot know what was published before it was subscribed: a
// till that has just paired may reach the floor, seat a table and add a line while its link is
// still retrying, and those events were sent to no one.
//
// So a link that is waiting out its backoff connects at once when the device pairs
// (`reconnectNow`). Its refusals while unpaired grew the wait to five seconds, and a debug edge that
// signs in quickly let a till seat a table inside that wait; the resync read that followed could not
// say how many guests sat at a table with nothing ordered yet (the live read lists orders with
// lines), so the till never asked for the count its flow requires.

// # A link that dies without closing
//
// An access point that loses its power closes nothing, and the browser would go on calling the socket
// open for minutes: a kitchen board showed an old board as a live one. The edge sends a `heartbeat`
// every five seconds (ADR-0365), so a link that brings nothing for ten is given up and made again, and
// so is a connection attempt that takes as long. A tablet that slept hears of it late, and is asked
// again as it wakes; the new connection starts its count afresh, so it never goes round in circles.

import { deviceToken, liveSocketUrl } from "./credentials";

// The subprotocol name the edge selects. It must match `pos_edge::http::ws::SUBPROTOCOL`.
const SUBPROTOCOL = "pos-edge.v1";

export interface ServerEvent {
  eventType: string;
  payload: unknown;
}

export type LinkStatus = "connecting" | "open" | "closed";

export interface LiveLinkHandlers {
  onEvent: (event: ServerEvent) => void;
  // Reads again what is open. The frames that arrive meanwhile are held and applied once it
  // settles (`LiveLink`'s catching up), so the read cannot undo them.
  onResync: () => Promise<void>;
  // The edge applied a new store configuration (ADR-0160 item 7): reload what the till draws from
  // it without a new sign-in. `changedNodes` is what the edge says changed (ADR-0173), and absent
  // from an edge that cannot say, or one too old to.
  onConfigApplied: (changedNodes: readonly string[] | undefined) => void;
  onStatus: (status: LinkStatus) => void;
}

interface TaggedMessage {
  type?: string;
  changed_nodes?: unknown;
  event_type?: string;
  payload?: unknown;
  stream_id?: unknown;
  sequence?: unknown;
}

// Where this device is in the edge's fan-out: the stream it is reading and the last frame on it
// that it applied.
// The frame's `changed_nodes`, where it is a list of names; anything else says nothing.
function nodesOf(sent: unknown): readonly string[] | undefined {
  return Array.isArray(sent) && sent.every((node) => typeof node === "string") ? sent : undefined;
}

interface Position {
  streamId: string;
  sequence: number;
}

// A frame's own position, or `null` for one that carries none — the `resync` the edge sends one
// device on its own, and every frame from an edge that predates resume.
function positionOf(message: TaggedMessage): Position | null {
  const { stream_id: streamId, sequence } = message;
  if (typeof streamId !== "string" || typeof sequence !== "number") {
    return null;
  }
  return { streamId, sequence };
}

// Whether a frame skipped something since `held`.
//
// A frame continues the stream when it is the next one on the stream the device holds, and anything
// else is a gap: another stream, a sequence that jumps, or a frame with no position after the device
// named one — an edge that predates resume ignored it and sent the live stream alone. A device with
// no position has nothing to compare against, so it adopts whatever comes.
function skipped(held: Position | null, next: Position | null): boolean {
  if (held === null) {
    return false;
  }
  return next === null || next.streamId !== held.streamId || next.sequence !== held.sequence + 1;
}

// The `/ws` URL for a (re)connect.
//
// A socket that holds a position names it, and the edge sends what happened after it. One that holds
// none cannot say what it missed, so it asks to resume from nothing: `after_sequence=0` with no
// stream, which the edge answers `resync` once the socket is subscribed. That is every first
// connect, and a reconnect whose link dropped before it saw a single frame. A first connect cannot
// assume it is subscribed before the store is read: a till's first attempt is refused until it
// pairs, and the retry that succeeds can come after the sign-in has read the store and the floor
// has been used. The `resync` and the read it starts, and not a reload started on `open`, are what
// make the read land after the subscription, so a frame published in between is not lost. Where
// the store has not been read yet, the `resync` asks for nothing (`readAgain` waits for the load).
function socketUrl(position: Position | null): string {
  const url = new URL(liveSocketUrl());
  if (position === null) {
    url.searchParams.set("after_sequence", "0");
  } else {
    url.searchParams.set("stream_id", position.streamId);
    url.searchParams.set("after_sequence", String(position.sequence));
  }
  return url.toString();
}

// How many frames are held while a resync's read is out. Past it the held frames are dropped and the
// read is made again once it settles, since a read that starts later covers them.
const HELD_LIMIT = 1024;

// How long a socket may bring nothing, not even a heartbeat, before it is given up: two heartbeats
// (`crates/pos-edge/src/http/ws.rs`, `HEARTBEAT_INTERVAL`).
export const SILENCE_LIMIT_MS = 10_000;

export class LiveLink {
  #socket: WebSocket | null = null;
  #closed = false;
  #retry = 0;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #position: Position | null = null;
  // When this socket was made or last brought a frame, and the timer that looks at it again.
  #heardAt = 0;
  #watch: ReturnType<typeof setTimeout> | null = null;
  // While a resync's read is out, the frames that arrive are held here and applied once it settles:
  // the read may have been served before them, and applied after them it would undo them. `null`
  // when nothing is being caught up.
  #held: (() => void)[] | null = null;
  // Whether the read must be made again before the held frames are applied: another resync came,
  // or more frames came than are held.
  #again = false;
  readonly #handlers: LiveLinkHandlers;

  constructor(handlers: LiveLinkHandlers) {
    this.#handlers = handlers;
  }

  start(): void {
    this.#closed = false;
    window.addEventListener("online", this.#awake);
    document.addEventListener("visibilitychange", this.#awake);
    this.#connect();
  }

  /**
   * Connects now, rather than when the backoff ends, if no socket is open or opening: a device that
   * has just paired is accepted at once, and every moment it waits is a frame sent to no one.
   */
  reconnectNow(): void {
    if (this.#closed || this.#socket !== null) {
      return;
    }
    if (this.#timer !== null) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
    this.#retry = 0;
    this.#connect();
  }

  stop(): void {
    this.#closed = true;
    if (this.#timer !== null) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
    window.removeEventListener("online", this.#awake);
    document.removeEventListener("visibilitychange", this.#awake);
    this.#letGo();
    this.#held = null;
    this.#again = false;
  }

  // The page is visible again, or the device is back on a network: look now, not at the next timer.
  readonly #awake = (): void => {
    if (document.visibilityState === "visible") {
      this.reconnectNow();
      this.#listen();
    }
  };

  // Gives the socket up if it has been silent too long, and looks again when it next could have been.
  #listen(): void {
    if (this.#watch !== null) {
      clearTimeout(this.#watch);
      this.#watch = null;
    }
    if (this.#socket === null) {
      return;
    }
    // A clock set back makes this negative: the count then starts over.
    const silent = Date.now() - this.#heardAt;
    if (silent >= SILENCE_LIMIT_MS) {
      this.#letGo();
      this.#lost();
      return;
    }
    if (silent < 0) {
      this.#heardAt = Date.now();
    }
    this.#watch = setTimeout(() => this.#listen(), SILENCE_LIMIT_MS - Math.max(silent, 0));
  }

  // Closes the socket and hears it no more. A dead path never answers the close, so its `close` event
  // may be a minute away.
  #letGo(): void {
    const socket = this.#socket;
    this.#socket = null;
    this.#listen();
    socket?.close();
  }

  #lost(): void {
    this.#handlers.onStatus("closed");
    this.#scheduleReconnect();
  }

  // Reads again what is open, holding the frames that arrive until the read settles.
  #resync(): void {
    if (this.#held !== null) {
      this.#again = true;
      return;
    }
    this.#held = [];
    void this.#catchUp();
  }

  async #catchUp(): Promise<void> {
    do {
      this.#again = false;
      try {
        await this.#handlers.onResync();
      } catch {
        // The read reports its own failure; the held frames are still applied.
      }
    } while (this.#again && this.#held !== null);
    const held = this.#held ?? [];
    this.#held = null;
    for (const apply of held) {
      apply();
    }
  }

  // Applies a frame now, or after the read a resync started.
  #deliver(apply: () => void): void {
    if (this.#held === null) {
      apply();
    } else if (this.#held.length < HELD_LIMIT) {
      this.#held.push(apply);
    } else {
      this.#held = [];
      this.#again = true;
    }
  }

  #connect(): void {
    this.#handlers.onStatus("connecting");
    // The device token travels as a WebSocket subprotocol, because the browser `WebSocket` API
    // cannot set an `Authorization` header and `/ws` is behind the paired-device gate (roadmap-v3
    // S0c). A query parameter was the alternative and is worse: the edge logs the request path, so
    // the token would end up in a log. The server selects only the protocol *name*, never the token.
    const token = deviceToken();
    const protocols = token === null ? [SUBPROTOCOL] : [SUBPROTOCOL, token];
    // Derived from the same base the domain calls use (ADR-0111): an in-store till gets today's
    // expression unchanged, and a device paired against a named edge opens the socket there rather
    // than against whatever origin happened to serve the page. The position rides in the query and
    // not beside the token: it is not a secret, and the edge logs the path, never the query.
    const socket = new WebSocket(socketUrl(this.#position), protocols);
    this.#socket = socket;
    this.#heardAt = Date.now();
    this.#listen();

    socket.addEventListener("open", () => {
      if (this.#socket !== socket) {
        return;
      }
      this.#heardAt = Date.now();
      this.#retry = 0;
      this.#handlers.onStatus("open");
    });

    socket.addEventListener("message", (event: MessageEvent<unknown>) => {
      if (this.#socket !== socket) {
        return;
      }
      this.#heardAt = Date.now();
      if (typeof event.data !== "string") {
        return;
      }
      let message: TaggedMessage;
      try {
        message = JSON.parse(event.data) as TaggedMessage;
      } catch {
        return;
      }
      // Not part of the stream: it says the link is alive, and moves no position.
      if (message.type === "heartbeat") {
        return;
      }
      const next = positionOf(message);
      if (message.type === "resync") {
        // What the device holds is about to be replaced by the reload, so whatever position it had
        // is spent: the next frame starts a fresh one. A resync published to every device carries
        // its own position, and one sent to this device alone carries none.
        this.#position = next;
        this.#resync();
        return;
      }
      if (skipped(this.#position, next)) {
        this.#resync();
      }
      if (message.type === "event" && typeof message.event_type === "string") {
        const event = { eventType: message.event_type, payload: message.payload };
        this.#deliver(() => this.#handlers.onEvent(event));
      } else if (message.type === "config_applied") {
        const changed = nodesOf(message.changed_nodes);
        this.#deliver(() => this.#handlers.onConfigApplied(changed));
      }
      // Recorded once the frame is applied, because the position is the last frame this device
      // has, not the last one it was sent.
      this.#position = next;
    });

    socket.addEventListener("close", () => {
      if (this.#socket !== socket) {
        return;
      }
      this.#letGo();
      this.#lost();
    });

    // An error is always followed by a close, which is where the reconnect is scheduled.
    socket.addEventListener("error", () => socket.close());
  }

  #scheduleReconnect(): void {
    if (this.#closed) {
      return;
    }
    // Back off to a ceiling, so a store that has lost its edge does not spin. A random part, up to
    // half, so the tills of a store do not all come back to a restarted edge at the same moment.
    const delay = Math.min(500 * 2 ** this.#retry, 5000) * (1 - Math.random() / 2);
    this.#retry += 1;
    this.#timer = setTimeout(() => this.#connect(), delay);
  }
}
