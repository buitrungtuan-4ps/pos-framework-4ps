// The client's small projection: the floor, the order lines on each table, the open bills per table,
// and the shift — folded from the same fan-out events the edge publishes (ADR-0018), so what one
// device does appears on every other. Actions call the typed client and lean on the fan-out to
// reconcile; a line the operator adds shows at once and is de-duplicated when its own event returns.
//
// The store is split by domain into `./slices/`, one file each; this module is its public surface, so
// a screen imports from `state/store` whatever slice a name lives in. `setState` is not exported: a
// screen changes the store through a slice's acts, or `updateStore`.

export {
  type OrderLine,
  type Station,
  DEFAULT_LATE_AFTER_SECONDS,
  type TableCard,
  type FloorArea,
  type ShiftInfo,
  type StoreShape,
  state,
  PENDING,
  updateStore,
} from "./slices/core";
export { setLink, loadSync } from "./slices/link";
export {
  floorTables,
  floorAreas,
  areaIsPlaced,
  applyFloor,
  tableState,
  moveOrder,
  tableLabel,
  tableCounts,
  seatedAt,
  seatFor,
  chooseSeat,
} from "./slices/floor";
export {
  linesForTable,
  unfiredLinesForTable,
  noteLost,
  choiceRowsOf,
  modifierNames,
  lineChoiceRows,
  setSoldOut,
  groupsFor,
  modifiersSatisfied,
  unsentCoursesForTable,
  loadLiveOrders,
  applyLiveOrders,
} from "./slices/order";
export {
  walkInKey,
  walkInOrder,
  holdWalkIn,
  startWalkIn,
  noteOrderChannel,
  TAKEAWAY,
  DINE_IN,
  DELIVERY,
  walkInChannel,
  walkInSalesChannel,
  walkInAsks,
  walkInOrderChannel,
  walkInEatenIn,
  setWalkInBook,
} from "./slices/counter";
export {
  lateAfterSeconds,
  setQueueNumbers,
  type KitchenLine,
  firedLines,
  orderTableLabel,
  type KitchenTicket,
  type BumpedTicket,
  bumpedTickets,
  kitchenTickets,
} from "./slices/kitchen";
export {
  openBillFor,
  openBillsFor,
  loadCheck,
  openBillCount,
  applyDiscount,
  type DiscountAsk,
  waiveFee,
  applyRepriced,
  voidBill,
  applyVoided,
  loadBillCheck,
  applySplit,
  orderOfBill,
  applyMerged,
  settle,
  applySettled,
} from "./slices/pay";
export {
  storeCurrency,
  seatsEnabled,
  tablesEnabled,
  kdsEnabled,
  tipsEnabled,
  tipPercents,
  splitWays,
  tenderAccepted,
  applyMenu,
  cashDenominations,
  cashRoundingIncrement,
  currencyExponent,
  wholeUnit,
  numberFormat,
  moneyStyle,
  formatAmount,
  parseAmount,
  applyLocale,
  applyLayout,
  applyReasonCodes,
  reasonsFor,
} from "./slices/config";
export {
  loadShift,
  applyShift,
  loadDrawers,
  applyDrawers,
  drawerPerTill,
  ownTill,
  openShift,
  countShift,
  closeShift,
  openDrawerShift,
  countDrawerShift,
  closeDrawerShifts,
  recordCashMovement,
  openDrawerNoSale,
} from "./slices/shift";
export { fold } from "./slices/fold";
