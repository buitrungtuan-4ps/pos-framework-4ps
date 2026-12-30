// The till's navigation (migration plan step 3.5, ADR-0320 decision 5): the screens a device and the
// person signed in on it may go to, as links a finger can hit.
//
// # Role-filtered, by the rules that already exist
//
// Each destination carries the predicate that says whether it is offered (`allowed`), and the
// component draws only those whose predicate holds. It brings no rule of its own: the caller passes
// the same predicates over the catalogue permissions and the published capabilities that decide
// every other "may this person do this" on the till (`state/permissions.ts`, ADR-0158 decision 6), so
// what the bar offers and what the screen then lets the person do cannot disagree.
// `allowedDestinations` is exported because sign-in lands a person on their first destination
// (`landingFor` in `components/StatusBar.tsx`), which must be the first one drawn here.
//
// # 48 px
//
// Every link is at least `touch` (48 px) high and wide, with 8 px between links, `docs/ui-ux.md` §1
// principle 2: the bar's links were bare text 20 px high once, and the one control a finger could
// not hit was the navigation.
//
// # Kit rules
//
// Pure: it reads no store and holds no text of its own; every label is passed in translated. The
// current screen is the router's, marked `aria-current="page"`, which is also what the caller's
// scroll-into-view looks for. It is marked by path here: `A` marks a link only when the address's
// query matches too, and a kitchen board on `?station=` is still the kitchen. `class` is for
// placement only.

import { For, type JSX } from "solid-js";
import { A, useLocation } from "@solidjs/router";

/** A destination, and whether this device and the person signed in on it are offered it. */
export interface NavDestination {
  readonly href: string;
  /** Absent where the destination is unconditional. */
  readonly allowed?: () => boolean;
}

/** A destination with its label, already translated. */
export interface NavItem extends NavDestination {
  readonly label: string;
}

/** The destinations that are offered, in their order. */
export function allowedDestinations<T extends NavDestination>(items: readonly T[]): T[] {
  return items.filter((item) => item.allowed === undefined || item.allowed());
}

const LINK =
  "inline-flex min-h-touch min-w-touch shrink-0 items-center justify-start whitespace-nowrap rounded-token px-3 tablet:justify-center hover:text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus";

// The screen shown is ink and underlined, the others muted: never told by colour alone
// (`docs/ui-ux.md` §2, Semantic colour).
const CURRENT = "text-ink underline underline-offset-4";
const OTHER = "text-ink-muted no-underline";

/**
 * The navigation: a column on a phone, a wrapping row on a tablet, one row from a terminal up that
 * scrolls sideways when it does not fit.
 */
export function Nav(props: {
  /** What a screen reader calls the landmark. */
  label: string;
  items: readonly NavItem[];
  /** Called after a destination is chosen, for a caller that folds the nav away. */
  onNavigate?: () => void;
  ref?: (nav: HTMLElement) => void;
  class?: string;
  outcome?: string;
}): JSX.Element {
  const location = useLocation();
  return (
    <nav
      ref={(nav) => props.ref?.(nav)}
      aria-label={props.label}
      data-outcome={props.outcome}
      class={`flex flex-col gap-2 overflow-x-auto tablet:flex-row tablet:flex-wrap tablet:items-center terminal:min-w-0 terminal:flex-nowrap ${props.class ?? ""}`}
    >
      <For each={allowedDestinations(props.items)}>
        {(item) => (
          <A
            href={item.href}
            class={LINK}
            activeClass={CURRENT}
            inactiveClass={OTHER}
            aria-current={location.pathname === item.href ? "page" : undefined}
            onClick={() => props.onNavigate?.()}
            end
          >
            {item.label}
          </A>
        )}
      </For>
    </nav>
  );
}
