// A sign-in that lapsed, or a device that is no longer paired, moves the person to where they can put
// it right (S0b, ADR-0084, ADR-0091).
//
// The edge has an idle window of its own, and a till that slept through it is refused every request.
// The idle lock then covers the screen, whatever `session.idle_lock_seconds` says: one PIN and the
// person carries on where they were, with a split's taken shares still on the pay screen. The boards
// are not covered, because a board that locked mid-service would hide the food; an act refused there
// goes to sign-in, and a board holds nothing that is not on the store server. A device that is no
// longer paired goes to pair.

import { createEffect, on, onCleanup, onMount } from "solid-js";

import { type GateRefusal, whenTurnedAway } from "../api/client";
import { readAgain } from "./engine";
import { locked, signedIn, signInLapsed } from "./session";

/** Read across a kitchen, with nobody's hands on them: they never lock. */
export const BOARDS: readonly string[] = ["/kds", "/expo"];
/** The screens a device that is not paired may be on. */
export const BEFORE_PAIRING: readonly string[] = ["/pair", "/setup", "/claim"];

/**
 * Follows the edge's gates for as long as the component that calls it is mounted: `cover` raises the
 * lock, on a screen `mayCover` says it may.
 */
export function useTurnedAway(
  path: () => string,
  mayCover: (path: string) => boolean,
  cover: () => void,
): void {
  // What the till read since the sign-in lapsed was refused, so it is read again once the lock lifts.
  let lapsed = false;
  const lapse = (act: boolean) => {
    if (!signedIn() || locked()) {
      return;
    }
    if (mayCover(path())) {
      lapsed = true;
      cover();
    } else if (act && BOARDS.includes(path())) {
      window.location.replace("/signin");
    }
  };
  const turnedAway = ({ gate, act }: GateRefusal) => {
    if (gate === "paired") {
      if (!BEFORE_PAIRING.includes(path())) {
        window.location.replace("/pair");
      }
    } else {
      lapse(act);
    }
  };
  // The session read is answered to anybody, so it can say it before anything is refused. A board left
  // for another screen is covered there.
  createEffect(on([signInLapsed, path], ([gone]) => gone && lapse(false)));
  createEffect(
    on(locked, (covered) => {
      if (!covered && lapsed) {
        lapsed = false;
        void readAgain();
      }
    }),
  );
  onMount(() => whenTurnedAway(turnedAway));
  onCleanup(() => whenTurnedAway(null));
}
