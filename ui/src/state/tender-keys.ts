// The pay screen's tip keys and even-split counts as an edge sends them (`GET /api/menu`'s
// `tip_percents` and `split_ways_max`), read and checked; `./store` holds what was read.
//
// Pure: no reads, no signals.

// The tip keys the pay screen offered before a store could set its own: five, ten and fifteen
// percent of the bill.
export const DEFAULT_TIP_PERCENTS: readonly number[] = [5, 10, 15];

// The keys an edge sent, or `null` where it sent none the till can use: at most three, the most the
// row has room for, each a whole percentage from 1 to 100. Anything else and the till offers its
// own three.
export function readTipPercents(sent: unknown): number[] | null {
  if (!Array.isArray(sent) || sent.length > DEFAULT_TIP_PERCENTS.length) {
    return null;
  }
  const keys = sent.filter(
    (percent): percent is number => Number.isInteger(percent) && percent > 0 && percent <= 100,
  );
  return keys.length === sent.length ? keys : null;
}

// The most guests the even split offered before a store could set its own, and the most a store
// may set.
export const DEFAULT_SPLIT_WAYS_MAX = 6;
const SPLIT_WAYS_LIMIT = 12;

// The most an edge sent, or `null` where it sent none the till can use: a whole number from 2 to 12.
export function readSplitWaysMax(sent: unknown): number | null {
  return Number.isInteger(sent) && (sent as number) >= 2 && (sent as number) <= SPLIT_WAYS_LIMIT
    ? (sent as number)
    : null;
}
