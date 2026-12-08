import type {
  EntityId,
  FreeText,
  Money,
  Quantity,
  Ticker,
  Timestamp,
} from "../lib";

export type OrderSide = "buy" | "sell";

export type OrderStatus =
  | "pending"
  | "partial-filled"
  | "filled"
  | "canceled"
  | "rejected"
  | "replaced"
  | "unknown";

type OrderProgress = "unfilled" | "partially-filled" | "filled" | "ended";

type OrderRefreshState = "complete" | "partial-failure";

export type OrderHistoryRow = {
  readonly id: EntityId;
  readonly orderedAt: Timestamp;
  readonly symbol: Ticker | FreeText;
  readonly name: FreeText;
  readonly side: OrderSide;
  readonly quantity: Quantity;
  readonly filledQuantity: Quantity;
  readonly price: Money | undefined;
  readonly filledAmount: Money | undefined;
  readonly status: OrderStatus;
  readonly progress: OrderProgress;
  readonly filledAt: Timestamp | undefined;
};

export type OrderHistoryView = {
  readonly recordedAt: Timestamp;
  readonly rows: readonly OrderHistoryRow[];
  readonly refresh: OrderRefreshState;
};

export type OrderReconciliationStatus =
  "consistent" | "mismatched" | "incomplete" | "failed";

type OrderReconciliationIssueKind =
  "accepted-but-missing" | "content-mismatch" | "unknown-without-broker-order";

export type OrderReconciliationIssue = {
  readonly id: EntityId;
  readonly kind: OrderReconciliationIssueKind;
  readonly orderId: FreeText;
  readonly detail: FreeText;
};

export type OrderReconciliationView = {
  readonly status: OrderReconciliationStatus;
  readonly checkedAt: Timestamp;
  readonly issues: readonly OrderReconciliationIssue[];
};
