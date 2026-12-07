import type { Money, PercentDisplay } from "../lib";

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
