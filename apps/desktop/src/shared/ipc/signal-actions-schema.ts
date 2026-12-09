import { z } from "zod";
import type { Result } from "../lib";
import type { OrderRequestOutcome } from "./estimate-views";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";

const rejectionReasons = {
  none: "other",
  "symbol-frozen": "symbol-frozen",
  "presence-denied": "presence-denied",
  "switch-off": "switch-off",
  "hourly-limit": "hourly-limit",
  "dialog-in-progress": "dialog-in-progress",
  cooldown: "cooldown",
  "already-consumed": "already-consumed",
  "proposal-unavailable": "proposal-unavailable",
  "market-closed": "market-closed",
  "conditions-changed": "conditions-changed",
  "high-value-rejected": "high-value-rejected",
  other: "other",
} as const;

const approvalReason = z.enum([
  "none",
  "symbol-frozen",
  "presence-denied",
  "switch-off",
  "hourly-limit",
  "dialog-in-progress",
  "cooldown",
  "already-consumed",
  "proposal-unavailable",
  "market-closed",
  "conditions-changed",
  "high-value-rejected",
  "other",
]);

const approvalSchema = z
  .strictObject({
    status: z.enum([
      "submitted",
      "rejected",
      "broker-rejected",
      "outcome-unknown",
      "unavailable",
    ]),
    reason: approvalReason,
  })
  .transform((raw): OrderRequestOutcome => {
    switch (raw.status) {
      case "submitted":
        return "requested";
      case "outcome-unknown":
        return "outcome-unknown";
      case "unavailable":
        return "unavailable";
      case "broker-rejected":
        return raw.reason === "high-value-rejected"
          ? "high-value-rejected"
          : "broker-rejected";
      case "rejected":
        return rejectionReasons[raw.reason];
    }
  });

const skipSchema = z
  .strictObject({ outcome: z.literal("recorded") })
  .transform((): "recorded" => "recorded");

export const settleSkip = (
  outcome: WireOutcome,
): Result<"recorded", IpcFailure> => settleWithSchema(outcome, skipSchema);

export const settleApproval = (
  outcome: WireOutcome,
): Result<OrderRequestOutcome, IpcFailure> =>
  settleWithSchema(outcome, approvalSchema);
