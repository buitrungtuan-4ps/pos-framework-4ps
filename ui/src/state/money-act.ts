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
//   so the act is not offered on it again and gets no second key. The mark holds the request and what
//   it was sent with, so a screen opened again on the subject settles it as the first would have.
// - **Another act on the subject says what it waits for**, and asks after that act itself, since no
//   screen may be open that would.
// - **A sign-in that lapsed is waited for.** The edge turns the request away at its door, which says
//   nothing of the act, so it is asked again once a PIN has opened the till.

import { type Accessor, createEffect, createSignal, onCleanup, untrack } from "solid-js";

import { ApiError, newRequestKey, withRequestKey } from "../api/client";
import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import { locked } from "./session";

export type MoneyPhase = "idle" | "sending" | "checking" | "unreachable";

/** What a read of the subject says about an act that went unanswered. */
export type Recheck<T> = { readonly committed: T } | { readonly refused: string } | null;

export const RECHECK_EVERY_MS = 2_000;
export const RECHECK_FAST_FOR_MS = 30_000;
export const RECHECK_SLOW_MS = 10_000;

/** The acts that share a subject with another, by the name `pay.waits_for` gives each. */
export type MoneyActName =
  | "settle" | "take" | "void" | "split" | "merge" | "waive" | "discount" | "comp" | "retax" | "reprice" | "void_settled"
  | "open" | "count" | "close" | "movement" | "no_sale" | "drawer_list" | "handover_out" | "handover_in";

/** An act with no answer yet: which it is, the same request again, and what it was sent with. */
interface Unanswered {
  readonly act: MoneyActName;
  readonly again: () => Promise<unknown>;
  readonly sent: unknown;
}

// Each subject with an act out, from its first send until the edge has answered it.
const [unconfirmed, setUnconfirmed] = createSignal<ReadonlyMap<string, Unanswered>>(new Map<string, Unanswered>());

/** Whether an act on this subject is out and the edge has not yet said what came of it. */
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

/** Clears the mark `left` made, and no later act's. */
function unmark(subject: string, left: Unanswered): void {
  if (untrack(unconfirmed).get(subject) === left) {
    mark(subject, null);
  }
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

/** Whether the edge turned the request away before reading it: no device, or nobody signed in. */
const atTheGate = (caught: ApiError) => caught.isUnauthorized || caught.needsSignIn;

/** Whether a request sent again still says nothing of the act. */
const noWordYet = (caught: unknown) => !isRefusal(caught) || caught.reason === "REQUEST_IN_PROGRESS" || atTheGate(caught);

/** Asks once after an act left on `subject`, for another act that waits for it. */
async function askAfter(subject: string, left: Unanswered): Promise<void> {
  try {
    await left.again();
  } catch (caught) {
    if (noWordYet(caught)) {
      return;
    }
  }
  unmark(subject, left);
}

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

/** What an act was sent with, where it says what that is. */
type SentWith<F> = undefined extends F ? [sent?: F] : [sent: F];

export interface MoneyAct<T, F = undefined> {
  /** Sends the act, unless `precheck` names a refusal. `sent` is what `recheck` and `committed` need of it. */
  readonly run: (subject: string, precheck: () => string | null, send: Send<T>, ...sent: SentWith<F>) => Promise<void>;
  /** Picks up an act left unconfirmed on this subject, as a screen opened on it again does. */
  readonly resume: (subject: string) => void;
  readonly phase: () => MoneyPhase;
  /** What the act out was sent with, here or on the screen that left it. */
  readonly sent: () => F | undefined;
  readonly refusal: () => string | null;
  readonly dismiss: () => void;
}

interface Options<T, F> {
  /** Which act this is, so a screen opened again resumes only the act left unconfirmed. */
  readonly act: MoneyActName;
  /** The subject on screen: an act left on it is picked up as it comes on, and `resumed` told. */
  readonly on?: Accessor<string | null | undefined>;
  readonly resumed?: () => void;
  /** What the subject says of the act, where the edge no longer has its answer. */
  readonly recheck: (subject: string, sent: F) => Promise<Recheck<T>>;
  readonly committed: (value: T, sent: F) => void;
  /** The sentence for an edge refusal, where the act says it better than `errorMessage`. */
  readonly refusalMessage?: (caught: ApiError) => string;
  readonly timers?: { set: (run: () => void, ms: number) => number; clear: (id: number) => void };
  readonly now?: () => number;
}

/** The sends of ADR-0204's schedule: fast, then slow and "unreachable", until the edge answers. */
function createResender<T, F>(
  options: Options<T, F>,
  setPhase: (phase: MoneyPhase) => void,
  setRefusal: (message: string | null) => void,
) {
  const timers = options.timers ?? {
    set: (run: () => void, ms: number) => window.setTimeout(run, ms),
    clear: (id: number) => window.clearTimeout(id),
  };
  const now = options.now ?? (() => performance.now());
  let timer: number | null = null;
  // A screen that has closed asks no more: the mark is there for the next one.
  let closed = false;
  onCleanup(() => {
    closed = true;
    if (timer !== null) {
      timers.clear(timer);
    }
  });
  const answered = (subject: string, left: Unanswered, answer: NonNullable<Recheck<T>>) => {
    unmark(subject, left);
    setPhase("idle");
    if ("committed" in answer) {
      options.committed(answer.committed, left.sent as F);
    } else {
      setRefusal(answer.refused);
    }
  };
  const ask = async (subject: string, left: Unanswered): Promise<Recheck<T>> => {
    try {
      return { committed: (await left.again()) as T };
    } catch (caught) {
      if (!isRefusal(caught) || noWordYet(caught)) {
        return null;
      }
      return ASK_THE_SUBJECT.includes(caught.reason)
        ? options.recheck(subject, left.sent as F)
        : { refused: options.refusalMessage?.(caught) ?? errorMessage(caught) };
    }
  };
  const check = (subject: string, left: Unanswered, since: number) => {
    if (closed) {
      return;
    }
    const slow = now() - since >= RECHECK_FAST_FOR_MS;
    if (slow) {
      setPhase("unreachable");
    }
    timer = timers.set(
      () => {
        timer = null;
        if (locked()) {
          // Nobody is signed in: the wait starts over, so it asks soon after the PIN.
          check(subject, left, now());
          return;
        }
        ask(subject, left)
          .then((answer) => (answer === null ? check(subject, left, since) : answered(subject, left, answer)))
          .catch(() => check(subject, left, since));
      },
      slow ? RECHECK_SLOW_MS : RECHECK_EVERY_MS,
    );
  };
  /** Sends `subject`'s act again until the edge answers. */
  return (subject: string, left: Unanswered) => {
    setPhase("checking");
    check(subject, left, now());
  };
}

export function useMoneyAct<T, F = undefined>(options: Options<T, F>): MoneyAct<T, F> {
  const [phase, setPhase] = createSignal<MoneyPhase>("idle");
  const [refusal, setRefusal] = createSignal<string | null>(null);
  const sendAgain = createResender(options, setPhase, setRefusal);

  let out: F | undefined;

  const resume = (subject: string) => {
    const left = untrack(unconfirmed).get(subject);
    if (left !== undefined && left.act === options.act && phase() === "idle") {
      out = left.sent as F;
      sendAgain(subject, left);
      options.resumed?.();
    }
  };
  createEffect(() => {
    const subject = options.on?.();
    if (subject !== null && subject !== undefined && phase() === "idle") {
      untrack(() => resume(subject));
    }
  });

  /** Whether an act already out on `subject` holds this one back, which is then said. */
  const heldBack = (subject: string): boolean => {
    const left = unconfirmed().get(subject);
    if (left === undefined) {
      return false;
    }
    if (left.act === options.act) {
      resume(subject);
    } else {
      setRefusal(t("pay.waits_for", { act: left.act }));
      void askAfter(subject, left);
    }
    return true;
  };

  const run = async (subject: string, precheck: () => string | null, send: Send<T>, ...[sent]: SentWith<F>) => {
    if (phase() !== "idle" || refusal() !== null || heldBack(subject)) {
      return;
    }
    const predicted = precheck();
    if (predicted !== null) {
      setRefusal(predicted);
      return;
    }
    setPhase("sending");
    const request = underOneKey(send);
    const left: Unanswered = { act: options.act, again: request, sent };
    out = sent;
    mark(subject, left);
    try {
      const value = await request();
      unmark(subject, left);
      setPhase("idle");
      options.committed(value, sent as F);
    } catch (caught) {
      if (isRefusal(caught)) {
        unmark(subject, left);
        setPhase("idle");
        setRefusal(options.refusalMessage?.(caught) ?? errorMessage(caught));
        return;
      }
      sendAgain(subject, left);
    }
  };

  return { run, resume, phase, sent: () => out, refusal, dismiss: () => setRefusal(null) };
}
