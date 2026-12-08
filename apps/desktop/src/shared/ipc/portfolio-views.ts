import type { EntityId, Money, PercentDisplay, Timestamp } from "../lib";
import type { HoldingStopView } from "./estimate-views";

export type HoldingStopReading =
  | {
      readonly kind: "ready";
      readonly stop: HoldingStopView;
      readonly storedAt: Timestamp | undefined;
    }
  | { readonly kind: "no-entry" }
  | { readonly kind: "delayed" }
  | { readonly kind: "unavailable" };

export type HoldingStopsView = {
  readonly rows: readonly {
    readonly id: EntityId;
    readonly reading: HoldingStopReading;
  }[];
  readonly checkedAt?: Timestamp | undefined;
};

type SignedMoney = {
  readonly amount: Money;
  readonly rate: PercentDisplay;
  readonly direction: "up" | "down" | "flat";
};

export type UnrealizedPnl =
  | {
      readonly state: "ready";
      readonly profit: SignedMoney;
      readonly purchase: Money;
      readonly basis: "exact" | "approximate";
    }
  | {
      readonly state:
        "missing-fx" | "missing-price" | "not-computable" | "empty";
    };
