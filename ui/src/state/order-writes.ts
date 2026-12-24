// Sending lines to the kitchen and voiding a line, as edge writes that paint first (ADR-0196
// decision 1, `./edge-write`): the lines show sent, or voided, at once; the edge's answer makes it
// so, a refusal puts them back as they were, and no answer puts them back and reads the open orders
// again. The button that sent them says so until the answer, and payment waits for it.
//
// The lines are not marked as sending, unlike a line just added: they are already on the edge, at
// the figures the edge gave them, and neither act changes a price. Marking them took them out of the
// order's priced lines at the paint and put them back at the answer, which read the table's figure
// once more for nothing, and could do so behind the pay screen's own read.

import { api } from "../api/client";
import type { ApproverRequest, LineResponse } from "../api/schemas";
import { checkChanged } from "./table-check";
import { editWrite } from "./edge-write";
import { announce } from "../components/ActNotice";
import { t } from "../i18n";
import { forgetLine } from "./closing";
import { loadLiveOrders, state, updateStore } from "./store";

/** The lines an act painted, and the state each stood in before it. */
type Painted = Map<string, string>;

/** Shows `lineIds` as `next` into `was`, and hands back how to put each back as it was. */
function paintLines(was: Painted, lineIds: readonly string[], next: string): () => void {
  was.clear();
  updateStore((draft) => {
    for (const id of lineIds) {
      const held = draft.lines[id];
      if (held !== undefined) {
        was.set(id, held.state);
        held.state = next;
      }
    }
  });
  return () =>
    updateStore((draft) => {
      for (const [id, before] of was) {
        const held = draft.lines[id];
        if (held !== undefined) {
          held.state = before;
        }
      }
    });
}

/** The edge's answer for each line. */
function answerLines(answered: readonly LineResponse[]): void {
  updateStore((draft) => {
    for (const line of answered) {
      const held = draft.lines[line.order_line_id];
      if (held !== undefined) {
        held.state = line.state;
      }
    }
  });
}

/** The lines of `orderId` the kitchen has not been sent, on one course where `courseId` says so. */
function unsentOf(orderId: string, courseId?: string): string[] {
  return Object.values(state.lines)
    .filter(
      (line) =>
        line.orderId === orderId &&
        line.state === "ORDER_LINE_STATE_ADDED" &&
        line.pending !== true &&
        (courseId === undefined || line.courseId === courseId),
    )
    .map((line) => line.orderLineId);
}

const rereadOrders = () => void loadLiveOrders();

// Sends every unsent line on this table's order in one act — the operator's own unit of work.
//
// One tap and one request, where the screen used to put a Send button on every row: a table of six
// was six taps and six round trips, and a failure halfway left three lines with the kitchen and
// three not, with nothing on screen saying which. The edge commits them together or not at all.
//
// A table with no order, or nothing unsent, is not an error here any more than it is on the edge:
// there is nothing to send, and the button that calls this is disabled anyway.
export async function fireOrder(tableId: string): Promise<void> {
  const orderId = state.tableOrder[tableId];
  if (orderId === undefined) {
    return;
  }
  const was: Painted = new Map();
  await editWrite("sales.order.fire", {
    paint: () => paintLines(was, unsentOf(orderId), "ORDER_LINE_STATE_FIRED"),
    send: () => api.fireOrder(orderId, { station_id: state.defaultStation }),
    confirmed: (fired) => answerLines(fired),
    reread: rereadOrders,
  });
}

// Sends the unsent lines on one course of this table's order — "starters away" (ADR-0130).
//
// `fireOrder` narrowed to one course, and deliberately the same shape: one tap, one request, and the
// edge commits the course's lines together or not at all. The screen offers this only for courses
// that still have something waiting, so the empty case is not a button an operator can press — but
// it is answered rather than refused if a colleague gets there first, which is why nothing here
// treats an empty response as a failure.
export async function fireCourse(tableId: string, courseId: string): Promise<void> {
  const orderId = state.tableOrder[tableId];
  if (orderId === undefined) {
    return;
  }
  const was: Painted = new Map();
  await editWrite("sales.course.fire", {
    paint: () => paintLines(was, unsentOf(orderId, courseId), "ORDER_LINE_STATE_FIRED"),
    send: () => api.fireCourse(orderId, courseId, { station_id: state.defaultStation }),
    confirmed: (fired) => answerLines(fired),
    reread: rereadOrders,
  });
}

// Voids a line, citing a reason from the store's managed list (ADR-0115, §11 item 2).
//
// `approval` is the manager's badge and PIN, present only when the line has already fired: the
// kitchen has made it, stock has moved, and §5 puts that behind `VoidFiredLine` and a verified PIN.
// An unfired line is an ordinary cancel and the field is left off. The edge decides either way — it
// refuses without the approval when one is needed — so this passes what it was given rather than
// second-guessing the rule.
//
// The PIN is never held: it arrives as an argument, goes out on the one request, and the screen
// clears the field it was typed into.
/**
 * Takes a line the kitchen never saw off the order, with no reason (ADR-0263). It leaves the screen
 * at once rather than showing struck through as "Đã hủy": nothing was made, so there is nothing to
 * account for, and the edge's live read leaves it out too. A refusal puts it back as it was.
 */
export async function removeLine(lineId: string): Promise<void> {
  const name = state.lines[lineId]?.name;
  await editWrite("sales.line.remove", {
    paint: () => {
      const held = state.lines[lineId];
      const kept = held === undefined ? undefined : { ...held };
      updateStore((draft) => forgetLine(draft, lineId));
      return () =>
        updateStore((draft) => {
          if (kept !== undefined) {
            draft.lines[lineId] = kept;
          }
        });
    },
    send: () => api.removeLine(lineId),
    confirmed: () => {
      if (name !== undefined) announce(t("order.removed", { item: name }), "line-removed");
      checkChanged();
    },
    reread: rereadOrders,
  });
}

export async function voidLine(lineId: string, reasonCodeId: string, approval?: ApproverRequest): Promise<void> {
  const was: Painted = new Map();
  await editWrite("sales.line.void", {
    paint: () => paintLines(was, [lineId], "ORDER_LINE_STATE_VOIDED"),
    send: () => api.voidLine(lineId, { reason_code_id: reasonCodeId, ...approval }),
    confirmed: (voided) => {
      answerLines([voided]);
      checkChanged();
    },
    reread: rereadOrders,
  });
}

/**
 * Voids one dish of a combo line (ADR-0295 decision 9), citing a void reason, with the manager's
 * badge and PIN once the line has fired, as a line void takes them. `componentIndex` is the dish's
 * place in the line's `component_shares`. The dish shows as voiding at once; the edge's event takes
 * it off the line with its share, and a refusal puts it back. The edge answers
 * `COMBO_COMPONENT_VOID_REFUSED` where the store voids a combo whole.
 */
export async function voidComponent(
  lineId: string,
  componentIndex: number,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<void> {
  await editWrite("sales.line.void_component", {
    paint: () => {
      updateStore((draft) => {
        const held = draft.lines[lineId];
        if (held !== undefined) held.voidingDish = componentIndex;
      });
      return () =>
        updateStore((draft) => {
          const held = draft.lines[lineId];
          if (held !== undefined) delete held.voidingDish;
        });
    },
    send: () => api.voidComponent(lineId, { component_index: componentIndex, reason_code_id: reasonCodeId, ...approval }),
    confirmed: (line) => {
      // The last dish voids the line; any other leaves it as it was, less the dish, which the
      // event or the read below brings with the edge's own figures.
      answerLines([line]);
      checkChanged();
      rereadOrders();
    },
    reread: rereadOrders,
  });
}
