import type { Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import type { OrderHistoryView } from "./order-views";
import { settleOrderHistory } from "./orders-schema";
import { wireOutcome, type IpcFailure } from "./schema";

export const getOrderHistory = (): Promise<
  Result<OrderHistoryView, IpcFailure>
> =>
  settleCall(commands.getTransactions({ scope: "orders" }), (outcome) =>
    settleOrderHistory(wireOutcome(outcome)),
  );
