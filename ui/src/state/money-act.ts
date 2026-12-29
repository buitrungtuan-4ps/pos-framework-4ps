// How the till runs a money act (ADR-0196, ADR-0204): it checks what it can predict, paints the
// act's pending state at once, and lets the edge decide.
//
// - **Predictable refusals first** (safeguard 2). A refusal the till can decide is shown before
//   anything is sent or painted.
// - **Pending, never derived.** While the act is out, the screen shows it pending with what the edge
//   already confirmed, and nothing the act would derive (change due, a receipt).
// - **The edge decides.** Its answer shows the act done; its refusal rolls the screen back with the
//   refusal's own sentence, which the operator must dismiss (safeguard 3).
// - **No answer is never a rollback** (ADR-0204, ADR-0354). The act stays pending and the same request is
//   sent again with the same key, every 2 s for 30 s, then every 10 s with a sentence saying the store
//   server cannot be reached. The edge carries it out once and gives the act's own answer; where it
//   did not keep one, the act's subject is read instead. Meanwhile the subject is marked unconfirmed,
//   so the act is not offered on it again and gets no second key.

import { createSignal, onCleanup } from "solid-js";

import { ApiError, newRequestKey, withRequestKey } from "../api/client";
import { errorMessage } from "../lib/errors";

export type MoneyPhase = "idle" | "sending" | "checking" | "unreachable";

/** What a read of the subject says about an act that went unanswered. */
export type Recheck<T> = { readonly committed: T } | { readonly refused: string } | null;

export const RECHECK_EVERY_MS = 2_000;
export const RECHECK_FAST_FOR_MS = 30_000;
export const RECHECK_SLOW_MS = 10_000;

/** An act with no answer yet: which it is, and the same request again. */
interface Unanswered {
  readonly act: string;
  readonly again: () => Promise<unknown>;
}

// Each unconfirmed subject, with the act that left it so: only that act picks it up again.
const [unconfirmed, setUnconfirmed] = createSignal<ReadonlyMap<string, Unanswered>>(new Map<string, Unanswered>());

/** Whether an act on this subject went unanswered and the edge has not yet said what came of it. */
export function isUnconfirmed(subject: string | null): boolean {
  return subject !== null && unconfirmed().has(subject);
}

function mark(subject: string, act: Unanswered | null): void {
  setUnconfirmed((current) => {
    const next = new Map(current);
    if (act !== null) {
      next.set(subject, act);
    } else {
      next.delete(subject);
    }
    return next;
  });
}

/**
 * A refusal the edge gave, as opposed to an answer that never came: no response at all, a 5xx, or the
 * `408` of the edge's own request limit, after which the command still runs to its end (ADR-0346), or a
 * `429`, which says to ask later and nothing of the act.
 * `STORE_BUSY` is the one 5xx that says the act was not started.
 */
export function isRefusal(caught: unknown): caught is ApiError {
  return (
    caught instanceof ApiError &&
    (caught.reason === "STORE_BUSY" || (caught.status < 500 && caught.status !== 408 && caught.status !== 429))
  );
}

/** Refusals of a request sent again that say nothing of whether the act was done: its subject does. */
const ASK_THE_SUBJECT: readonly (string | null)[] = ["REQUEST_DONE_ANSWER_NOT_KEPT", "IDEMPOTENCY_KEY_REUSED"];

/** Whether a refusal is of this device or its person, not of the act. */
const atTheGate = (caught: ApiError) => caught.status === 401 || (caught.status === 403 && caught.reason === null);

/** Makes one request of an act under its key. For a `send` that waits for something first, or makes two. */
export type Keyed = <R>(request: () => Promise<R>) => Promise<R>;

/**
 * An act's request. It runs again, whole, when no answer came. Its first request, made before it waits
 * for anything, carries the act's key; any other that changes something goes through `keyed`.
 */
export type Send<T> = (keyed: Keyed) => Promise<T>;

/** `send` under one key, however often it is called. */
function underOneKey<T>(send: Send<T>): () => Promise<T> {
  const key = newRequestKey();
  return () => {
    let made = 0;
    return withRequestKey(key, () => send((request) => withRequestKey(`${key}-${++made}`, request)));
  };
}

export interface MoneyAct<T> {
  /** Sends the act, unless `precheck` names a refusal. */
  readonly run: (subject: string, precheck: () => string | null, send: Send<T>) => Promise<void>;
  /** Picks up an act left unconfirmed on this subject, as a screen opened on it again does. */
  readonly resume: (subject: string) => void;
  readonly phase: () => MoneyPhase;
  readonly refusal: () => string | null;
  readonly dismiss: () => void;
}

interface Options<T> {
  /** Which act this is, so a screen opened again resumes only the act left unconfirmed. */
  readonly act?: string;
  /** What the subject says of the act, where the edge no longer has its answer. */
  readonly recheck: (subject: string) => Promise<Recheck<T>>;
  readonly committed: (value: T) => void;
  /** The sentence for an edge refusal, where the act says it better than `errorMessage`. */
  readonly refusalMessage?: (caught: ApiError) => string;
  readonly timers?: { set: (run: () => void, ms: number) => number; clear: (id: number) => void };
  readonly now?: () => number;
}

/** The sends of ADR-0204's schedule: fast, then slow and "unreachable", until the edge answers. */
function createResender<T>(
  options: Options<T>,
  setPhase: (phase: MoneyPhase) => void,
  setRefusal: (message: string | null) => void,
) {
  const timers = options.timers ?? {
    set: (run: () => void, ms: number) => window.setTimeout(run, ms),
    clear: (id: number) => window.clearTimeout(id),
  };
  const now = options.now ?? (() => performance.now());
  let timer: number | null = null;
  onCleanup(() => {
    if (timer !== null) {
      timers.clear(timer);
    }
  });
  const answered = (subject: string, answer: NonNullable<Recheck<T>>) => {
    mark(subject, null);
    setPhase("idle");
    if ("committed" in answer) {
      options.committed(answer.committed);
    } else {
      setRefusal(answer.refused);
    }
  };
  const ask = async (subject: string, again: Unanswered["again"]): Promise<Recheck<T>> => {
    try {
      return { committed: (await again()) as T };
    } catch (caught) {
      if (!isRefusal(caught) || caught.reason === "REQUEST_IN_PROGRESS") {
        return null;
      }
      return ASK_THE_SUBJECT.includes(caught.reason) || atTheGate(caught)
        ? options.recheck(subject)
        : { refused: options.refusalMessage?.(caught) ?? errorMessage(caught) };
    }
  };
  const check = (subject: string, again: Unanswered["again"], since: number) => {
    const slow = now() - since >= RECHECK_FAST_FOR_MS;
    if (slow) {
      setPhase("unreachable");
    }
    timer = timers.set(
      () => {
        timer = null;
        ask(subject, again)
          .then((answer) => (answer === null ? check(subject, again, since) : answered(subject, answer)))
          .catch(() => check(subject, again, since));
      },
      slow ? RECHECK_SLOW_MS : RECHECK_EVERY_MS,
    );
  };
  /** Sends `subject`'s act again until the edge answers; the subject is marked unconfirmed until then. */
  return (subject: string, again: Unanswered["again"]) => {
    mark(subject, { act: options.act ?? "", again });
    setPhase("checking");
    check(subject, again, now());
  };
}

export function useMoneyAct<T>(options: Options<T>): MoneyAct<T> {
  const [phase, setPhase] = createSignal<MoneyPhase>("idle");
  const [refusal, setRefusal] = createSignal<string | null>(null);
  const sendAgain = createResender(options, setPhase, setRefusal);

  const resume = (subject: string) => {
    const left = unconfirmed().get(subject);
    if (left !== undefined && left.act === (options.act ?? "") && phase() === "idle") {
      sendAgain(subject, left.again);
    }
  };

  const run = async (subject: string, precheck: () => string | null, send: Send<T>) => {
    if (phase() !== "idle" || refusal() !== null || isUnconfirmed(subject)) {
      return;
    }
    const predicted = precheck();
    if (predicted !== null) {
      setRefusal(predicted);
      return;
    }
    setPhase("sending");
    const request = underOneKey(send);
    try {
      const value = await request();
      setPhase("idle");
      options.committed(value);
    } catch (caught) {
      if (isRefusal(caught)) {
        setPhase("idle");
        setRefusal(options.refusalMessage?.(caught) ?? errorMessage(caught));
        return;
      }
      sendAgain(subject, request);
    }
  };

  return { run, resume, phase, refusal, dismiss: () => setRefusal(null) };
}
