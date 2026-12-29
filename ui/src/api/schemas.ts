// The wire shapes, as the OpenAPI document declares them (ADR-0177 decision 3). Each name here is an
// alias of a schema in the generated `generated/edge.d.ts`, so a field the server adds, renames or
// stops sending changes the type the screens compile against. Nothing is mirrored by hand any more:
// `xtask hand-types` holds the till at none.

import type { components } from "./generated/edge";

type Schemas = components["schemas"];

export type LineRequest = Schemas["LineRequest"];
/** What `GET /api/pair/ca?format=json` tells a device about its store's root and HTTPS (ADR-0281). */
export type StorePairCa = Schemas["StorePairCa"];
export type LineResponse = Schemas["LineResponse"];
export type OrderLineRequest = Schemas["OrderLineRequest"];
export type OpenedOrder = Schemas["OpenedOrderResponse"];
export type Tab = Schemas["TabResponse"];
/** A delivery order's recipient as the till sends and reads it (ADR-0265). */
export type RecipientBody = Schemas["RecipientBody"];
export type QuantityRequest = Schemas["QuantityRequest"];
export type FireRequest = Schemas["FireRequest"];
export type FloorGridPosition = Schemas["GridPosition"];
export type FloorTable = Schemas["FloorTable"];
export type FloorArea = Schemas["FloorArea"];
export type FloorPlan = Schemas["FloorPlan"];
export type KitchenStation = Schemas["KitchenStation"];
export type StationRoutingRule = Schemas["RoutingRule"];
export type StationPlan = Schemas["StationPlan"];
export type FloorResponse = Schemas["FloorResponse"];
export type ModifierGroup = Schemas["ModifierGroupResponse"];
export type CourseResponse = Schemas["CourseResponse"];
export type MenuItemResponse = Schemas["MenuItemResponse"];
export type WeighRequest = Schemas["WeighRequest"];
export type ScaleResponse = Schemas["ScaleResponse"];
export type CheckResponse = Schemas["CheckResponse"];
export type BillCheckResponse = Schemas["BillCheckResponse"];
export type CheckPrintedResponse = Schemas["CheckPrintedResponse"];
export type CheckPayment = Schemas["CheckPayment"];
export type TakePaymentRequest = Schemas["TakePaymentRequest"];
export type TakePaymentResponse = Schemas["TakePaymentResponse"];
export type CardRequest = Schemas["CardRequest"];
export type CardResponse = Schemas["CardResponse"];
export type ParkedCardResponse = Schemas["ParkedCardResponse"];
export type ResolveRequest = Schemas["ResolveRequest"];
export type SplitRequest = Schemas["SplitRequest"];
export type SplitResponse = Schemas["SplitResponse"];
export type MergeRequest = Schemas["MergeRequest"];
export type DiscountRequest = Schemas["DiscountRequest"];
export type DiscountResponse = Schemas["DiscountResponse"];
export type CompRequest = Schemas["CompRequest"];
export type RepriceRequest = Schemas["RepriceRequest"];
export type RepriceResponse = Schemas["RepriceResponse"];
export type CounterLine = Schemas["CounterLineResponse"];
export type WaitingLine = Schemas["WaitingLineResponse"];
export type RejectReason = Schemas["RejectReasonResponse"];
export type WaitingOrder = Schemas["WaitingOrderResponse"];
export type WaitingResponse = Schemas["WaitingResponse"];
export type BumpRequest = Schemas["BumpRequest"];
export type RecallRequest = Schemas["RecallRequest"];
export type ReasonCodeEntry = Schemas["ReasonCodeResponse"];
export type ReasonCodesResponse = Schemas["ReasonCodesResponse"];
export type VoidBillResponse = Schemas["VoidBillResponse"];
export type VoidSettledResponse = Schemas["VoidSettledResponse"];
export type CorrectionRequestBody = Schemas["CorrectionRequestBody"];
export type CorrectionRequestResponse = Schemas["CorrectionRequestResponse"];
export type BumpResponse = Schemas["BumpResponse"];
export type RecallResponse = Schemas["RecallResponse"];
export type PaymentRequest = Schemas["PaymentRequest"];
export type BuyerRequest = Schemas["BuyerRequest"];
export type LayoutButton = Schemas["ButtonResponse"];
export type LayoutSubcategory = Schemas["SubcategoryResponse"];
export type LayoutCategory = Schemas["CategoryResponse"];
export type LayoutResponse = Schemas["LayoutResponse"];

export type OpenShiftRequest = Schemas["OpenRequest"];
export type CountShiftRequest = Schemas["CountRequest"];
export type CloseShiftRequest = Schemas["CloseRequest"];
export type VarianceReason = Schemas["VarianceReason"];
export type BatchCloseRequest = Schemas["BatchCloseRequest"];
export type CashMovementRequest = Schemas["MovementRequest"];
export type SafeDropRequest = Schemas["DropRequest"];
export type DenominationCount = Schemas["DenominationCount"];
// The note-by-note breakdown an open, a count or a drop carries beside its amount (ADR-0186).
export type CountBreakdown = Pick<OpenShiftRequest, "denomination_counts" | "uncounted_amount">;
export type OpenDrawerRequest = Schemas["OpenDrawerRequest"];
export type PairRequest = Schemas["PairRequest"];
export type PairAccepted = Schemas["PairAccepted"];
export type PairingState = Schemas["PairingState"];
export type RevokeRequest = Schemas["RevokeRequest"];
export type MintedCode = Schemas["MintedCode"];
export type ActivateRequest = Schemas["ActivateRequest"];
export type ActivateAccepted = Schemas["ActivateAccepted"];
export type ActivationStanding = Schemas["StandingResponse"];
export type ClaimStatus = Schemas["ClaimStatus"];
export type IntegrationEntry = Schemas["IntegrationResponse"];
export type PrinterEntry = Schemas["PrinterResponse"];
export type TestPrintResponse = Schemas["TestPrintResponse"];
/** A till's minute of region error counts (ADR-0335). */
export type RegionErrorReport = Schemas["RegionErrorReport"];
export type PrintResponse = Schemas["PrintResponse"];
export type ReprintResponse = Schemas["ReprintResponse"];

export type TableResponse = Schemas["TableResponse"];
export type TransferResponse = Schemas["TransferResponse"];
export type LiveLine = Schemas["LiveLineResponse"];
export type ComponentShareResponse = Schemas["ComponentShareResponse"];
export type LiveOrder = Schemas["LiveOrderResponse"];
export type MenuResponse = Schemas["MenuResponse"];
export type FeeLine = Schemas["CheckFeeLine"];
export type CounterOrder = Schemas["CounterOrderResponse"];
export type SettledBill = Schemas["SettledBillResponse"];
export type TakingsResponse = Schemas["TakingsResponse"];
export type BillResponse = Schemas["BillResponse"];
export type DrawerOutcome = Schemas["DrawerOutcomeSchema"];
export type LocaleResponse = Schemas["LocaleResponse"];
export type SyncResponse = Schemas["SyncResponse"];

export type ShiftResponse = Schemas["ShiftResponse"];
export type ShiftXResponse = Schemas["ShiftXResponse"];
export type StoreXResponse = Schemas["StoreXResponse"];
export type XFigures = Schemas["XFiguresResponse"];
export type PrintXResponse = Schemas["PrintXResponse"];
export type HandoverSlipPrintResponse = Schemas["HandoverSlipPrintResponse"];
export type DrawerEntry = Schemas["DrawerResponse"];
export type DrawersResponse = Schemas["DrawersResponse"];
export type DrawerModel = DrawersResponse["drawer_model"];
export type BatchCloseResponse = Schemas["BatchCloseResponse"];
export type OpenDrawerResponse = Schemas["OpenDrawerResponse"];
export type PairedDevice = Schemas["PairedDeviceView"];
export type TerminalEntry = Schemas["TerminalResponse"];
export type TerminalsResponse = Schemas["TerminalsResponse"];
export type BindResponse = Schemas["AgentResponse"];

// A void, a fee waive and a settle as the till sends them: the approver is present only where the
// act needs one, and the edge decides which. A line's void and a bill's take the same body.
export type VoidRequest = Schemas["VoidLineRequest"] & Schemas["VoidBillRequest"];
export type VoidComponentRequest = Schemas["VoidComponentRequest"];
export type WaiveFeeRequest = Schemas["WaiveFeeRequest"];
export type SettleRequest = Schemas["SettleRequest"];
// The manager who authorises an act that needs a second person (§11.4): sent with the request and
// never stored.
export type ApproverRequest = {
  [K in "approver_code" | "approver_pin"]: NonNullable<VoidRequest[K]>;
};

// Custom data (ADR-0194, ADR-0206): the running package's declarations, a record or an object's
// non-personal values, and one subject's personal values for a person holding `data.personal.read`.
export type PackageData = Schemas["PackageData"];
export type CustomField = Schemas["CustomField"];
export type FieldsRequest = Schemas["FieldsRequest"];
export type ObjectType = Schemas["ObjectType"];
export type CustomFieldValue = Schemas["CustomFieldValue"];
export type CustomDataResponse = Schemas["CustomDataResponse"];
export type LookupRequest = Schemas["LookupRequest"];
export type LookupResponse = Schemas["LookupResponse"];
export type CustomRecordsResponse = Schemas["CustomRecordsResponse"];
export type RecordSlipResponse = Schemas["RecordSlipResponse"];
export type NewRecordRequest = Schemas["NewRecordRequest"];
export type ValueRequest = Schemas["ValueRequest"];
export type SubjectResponse = Schemas["SubjectResponse"];
