// Send one course at a time (ADR-0130). The order screen's: a strip pinned at the top of the bill,
// outside the part that scrolls (ADR-0321 decision 7), at the top of the open bill bar or of the
// terminal's bill pane, so a course is one tap away on a terminal and two (open the bar, the
// course) on a phone or a tablet, however long the bill. Its height is bounded: one row of buttons
// that scrolls sideways rather than wrapping, so a store with many courses costs the bill's lines
// no room. The edge with courses past it fades (`../lib/more-cue.ts`), so a course cut off there
// reads as more to come rather than the end of the strip.
//
// Only the courses that still have food waiting: a "Send desserts" button on a table whose desserts
// have already gone is a control that does nothing, and an operator who presses a few of those stops
// trusting the row. Drawn in the store's published service order and never re-sorted here — the
// sequence is the whole meaning of a course, and a screen that rebuilt it from what it happened to
// be showing is how one till ends up disagreeing with another about what comes first.
//
// Absent entirely on a store with courses off, because the edge refuses a fire-by-course there:
// offering it would be an act the store will not honour, which is the rule `tips_enabled` and
// `seats_enabled` already follow.

import { For, Show } from "solid-js";

import type { CourseResponse } from "../api/schemas";
import { t } from "../i18n";
import { moreCue } from "../lib/more-cue";
import { fireCourse } from "../state/order-writes";
import { can } from "../state/permissions";

export function CourseSends(props: {
  /** The courses with food still waiting on this bill, in service order. */
  readonly courses: readonly CourseResponse[];
  /** How many lines wait on each course, by `course_id`. */
  readonly waiting: ReadonlyMap<string, number>;
  /** The bill this sends for (`keyToAddTo`'s key: a table, or a walk-in). */
  readonly tableKey: string;
  /** The bill is a closed bar, where the row is not drawn. */
  readonly barClosed: boolean;
  /** Runs a write, showing its refusal where the order screen shows one. */
  readonly guard: (run: () => Promise<void>) => Promise<void>;
}) {
  return (
    <Show when={props.courses.length > 0 && can("sales.line.fire")}>
      <div ref={moreCue} class={`mb-3 shrink-0 overflow-x-auto ${props.barClosed ? "bill-bar:hidden" : ""}`}>
        <div class="flex w-max items-center gap-2">
          <h3 class="whitespace-nowrap text-sm font-semibold text-ink-muted">{t("order.courses")}</h3>
          <For each={props.courses}>
            {(course) => (
              <button
                type="button"
                class="min-h-touch whitespace-nowrap rounded-token border border-primary px-3 text-base font-semibold text-ink"
                data-step="fireCourse"
                onClick={() => void props.guard(() => fireCourse(props.tableKey, course.course_id))}
              >
                {t("order.send_course_count", { course: course.display_name, count: props.waiting.get(course.course_id) ?? 0 })}
              </button>
            )}
          </For>
        </div>
      </div>
    </Show>
  );
}
