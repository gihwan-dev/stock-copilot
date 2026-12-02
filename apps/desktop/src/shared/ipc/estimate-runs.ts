import { z } from "zod";
import { parseEntityId, type EntityId, type Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import type { ActivityRefreshMs, ManualRun } from "./job-activity-call";
import {
  settleWithSchema,
  wireOutcome,
  type IpcFailure,
  type WireOutcome,
} from "./schema";

export type EstimateActivity =
  | "queued"
  | "waiting-busy"
  | "waiting-limit"
  | "waiting-unavailable"
  | "running"
  | "updated"
  | "skipped"
  | "failed";

const estimateActivities = [
  "queued",
  "waiting-busy",
  "waiting-limit",
  "waiting-unavailable",
  "running",
  "updated",
  "skipped",
  "failed",
] as const satisfies readonly EstimateActivity[];

type EstimateActivityRow = {
  readonly instrument: EntityId;
  readonly activity: EstimateActivity;
};

export type EstimateActivityView = {
  readonly instruments: readonly EstimateActivityRow[];
  readonly manualRun: ManualRun;
};

type InstrumentRunReceipt = {
  readonly instrument: EntityId;
  readonly outcome: "accepted" | "already-active";
};

type InstrumentCancelReceipt = {
  readonly instrument: EntityId;
  readonly outcome: "cancelled" | "not-waiting";
};

const instrumentSchema = z.unknown().transform((value, context): EntityId => {
  const id = parseEntityId(value);
  if (id.kind === "ok") return id.value;
  context.addIssue({ code: "custom", message: "symbol" });
  return z.NEVER;
});

const estimateActivitySchema = z
  .strictObject({
    instruments: z.array(
      z.strictObject({
        symbol: instrumentSchema,
        activity: z.enum(estimateActivities),
      }),
    ),
    manual_run: z.enum(["available", "unavailable"]),
  })
  .transform((raw): EstimateActivityView => ({
    instruments: raw.instruments.map((row): EstimateActivityRow => ({
      instrument: row.symbol,
      activity: row.activity,
    })),
    manualRun: raw.manual_run,
  }));

const instrumentRunSchema = z
  .strictObject({
    symbol: instrumentSchema,
    outcome: z.enum(["accepted", "already-active"]),
  })
  .transform((raw): InstrumentRunReceipt => ({
    instrument: raw.symbol,
    outcome: raw.outcome,
  }));

const instrumentCancelSchema = z
  .strictObject({
    symbol: instrumentSchema,
    outcome: z.enum(["cancelled", "not-waiting"]),
  })
  .transform((raw): InstrumentCancelReceipt => ({
    instrument: raw.symbol,
    outcome: raw.outcome,
  }));

const settleEstimateActivity = (
  outcome: WireOutcome,
): Result<EstimateActivityView, IpcFailure> =>
  settleWithSchema(outcome, estimateActivitySchema);

const getEstimateActivity = (): Promise<
  Result<EstimateActivityView, IpcFailure>
> =>
  settleCall(commands.getEstimateActivity({ scope: "current" }), (outcome) =>
    settleEstimateActivity(wireOutcome(outcome)),
  );

const runInstrumentEstimate = (
  instrument: EntityId,
): Promise<Result<InstrumentRunReceipt, IpcFailure>> =>
  settleCall(
    commands.runInstrumentEstimate({ symbol: instrument }),
    (outcome) => settleWithSchema(wireOutcome(outcome), instrumentRunSchema),
  );

const cancelInstrumentEstimate = (
  instrument: EntityId,
): Promise<Result<InstrumentCancelReceipt, IpcFailure>> =>
  settleCall(
    commands.cancelInstrumentEstimate({ symbol: instrument }),
    (outcome) => settleWithSchema(wireOutcome(outcome), instrumentCancelSchema),
  );

const busyRefreshMs = 3000;
const idleRefreshMs = 0;

export const estimateRefreshMs = (
  reply: Result<EstimateActivityView, IpcFailure> | undefined,
): ActivityRefreshMs =>
  reply?.kind === "ok" &&
  reply.value.instruments.some(
    (row) => row.activity === "queued" || row.activity === "running",
  )
    ? busyRefreshMs
    : idleRefreshMs;

export type EstimateRunClient = {
  readonly load: () => Promise<Result<EstimateActivityView, IpcFailure>>;
  readonly run: (
    instrument: EntityId,
  ) => Promise<Result<InstrumentRunReceipt, IpcFailure>>;
  readonly cancel: (
    instrument: EntityId,
  ) => Promise<Result<InstrumentCancelReceipt, IpcFailure>>;
};

export const coreEstimateRuns: EstimateRunClient = {
  load: getEstimateActivity,
  run: runInstrumentEstimate,
  cancel: cancelInstrumentEstimate,
};
