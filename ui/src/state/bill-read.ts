// What the bill on the pay screen owes, read by its own id (ADR-0128). Once a table is split, the
// table's check is every open part together, and the guest at the till is asking about theirs.
//
// A table with no bill open yet has it opened here first: Take payment moves to the pay screen at
// once and the bill is opened there, beside a read of the table's figure (`./open-for-pay`). The same
// path serves a screen reloaded, or reached by its address, before this device read what is open.
//
// A failure is retried with the engine's backoff and shown with a Retry, as any screen's read is. It
// only said so before, and the tenders waited for a figure that nothing would ask for again. Asking
// again cannot open a second bill: what is open on the table is read before a bill is asked for.

import { ApiError } from "../api/client";
import type { BillCheckResponse, CheckResponse } from "../api/schemas";
import { openForPay } from "./open-for-pay";
import { createScreenRead, type ScreenRead } from "./screen-read";
import { loadBillCheck, loadCheck } from "./store";

interface BillScreen {
  readonly tableId: () => string;
  readonly billId: () => string | null;
  // The bill this table's payment opened, and the table's figure where that is the bill's.
  readonly onOpened: (billId: string, check: CheckResponse | null) => void;
  readonly onCheck: (check: CheckResponse, bill: BillCheckResponse | null) => void;
}

type Figure = { check: CheckResponse; bill: BillCheckResponse | null };

// An edge older than the bill's own read answers its address with the app's own page rather than a
// figure (ADR-0111), and its table's check is the same figure for the one bill such an edge lets a
// till show. Any other failure is a failure: covered with the table's figure, which on a split table
// is every part at once, it would settle nobody's bill.
async function figureOf(billId: string, tableId: string): Promise<Figure> {
  try {
    const bill = await loadBillCheck(billId);
    return { check: bill, bill };
  } catch (caught) {
    if (caught instanceof SyntaxError || (caught instanceof ApiError && caught.status === 404)) {
      return { check: await loadCheck(tableId), bill: null };
    }
    throw caught;
  }
}

// Must be called while the pay screen is being created.
export function createBillRead(screen: BillScreen): ScreenRead {
  return createScreenRead(
    async () => {
      let billId = screen.billId();
      if (billId === null) {
        const opened = await openForPay(screen.tableId());
        billId = opened.billId;
        screen.onOpened(billId, opened.check);
      }
      return { billId, ...(await figureOf(billId, screen.tableId())) };
    },
    ({ billId, check, bill }) => {
      if (screen.billId() === billId) {
        screen.onCheck(check, bill);
      }
    },
  );
}
