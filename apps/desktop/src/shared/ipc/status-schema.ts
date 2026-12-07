import { z } from "zod";
import {
  emptyFreeText,
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  text,
  type FreeText,
  type Result,
  type Timestamp,
  type UiText,
} from "../lib";
import { statusIpcText } from "./messages";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import type {
  AiUsageRow,
  CheckRecord,
  SelfCheckView,
  StatusView,
} from "./screen-sources";
import {
  aiTaskCodes,
  aiTaskKeys,
  checkDetailCodes,
  checkDetailKeys,
  checkKindCodes,
  checkKindKeys,
  runtimeProblemCodes,
  runtimeProblemKeys,
  sourceCodes,
  sourceKeys,
} from "./status-codes";

const asFreeText = (value: UiText): FreeText => {
  const parsed = parseFreeText(value);
  return parsed.kind === "ok" ? parsed.value : emptyFreeText;
};

const timestampSchema = z.unknown().transform((value, context) => {
  const parsed = parseTimestamp(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "timestamp" });
  return z.NEVER;
});

const entityIdSchema = z.unknown().transform((value, context) => {
  const parsed = parseEntityId(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "entityId" });
  return z.NEVER;
});

const chartDecimalSchema = z.unknown().transform((value, context) => {
  const parsed = parseChartDecimal(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "chartDecimal" });
  return z.NEVER;
});

const optionalTimestamp = z
  .union([timestampSchema, z.null()])
  .transform((value): Timestamp | undefined => value ?? undefined);

const checkRecordSchema = z
  .strictObject({
    id: entityIdSchema,
    at: timestampSchema,
    check: z.enum(checkKindCodes),
    detail: z.enum(checkDetailCodes),
  })
  .transform((raw): CheckRecord => ({
    id: raw.id,
    at: raw.at,
    check: asFreeText(statusIpcText(checkKindKeys[raw.check], "ko")),
    detail: asFreeText(statusIpcText(checkDetailKeys[raw.detail], "ko")),
  }));

const aiUsageRowSchema = z
  .strictObject({
    task: z.enum(aiTaskCodes),
    tokens: chartDecimalSchema,
    seconds: chartDecimalSchema,
  })
  .transform((raw, context): AiUsageRow => {
    const id = parseEntityId(raw.task);
    if (id.kind !== "ok") {
      context.addIssue({ code: "custom", message: "taskId" });
      return z.NEVER;
    }
    return {
      id: id.value,
      task: asFreeText(statusIpcText(aiTaskKeys[raw.task], "ko")),
      tokens: raw.tokens,
      seconds: raw.seconds,
    };
  });

const selfCheckSchema = z
  .strictObject({
    problem: z.enum([
      "none",
      "toss-key-invalid",
      "toss-key-permission",
      "toss-account-missing",
      "ip-not-allowed",
      "toss-key-shared",
      "claude-missing",
      "claude-signed-out",
      "order-risk-notice",
      "order-exchange-setting",
      "order-dollar-shortage",
    ]),
  })
  .transform((raw): SelfCheckView =>
    raw.problem === "none"
      ? { kind: "clear" }
      : { kind: "problem", problem: raw.problem },
  );

const statusSchema = z
  .strictObject({
    ai_runtime: z.enum(["ready", "missing"]),
    ai_runtime_problem: z.enum(runtimeProblemCodes).optional(),
    ai_resumes_at: optionalTimestamp,
    sources: z.array(
      z.strictObject({
        source: z.enum(sourceCodes),
        last_success: optionalTimestamp,
      }),
    ),
    web_model: z.enum(["blocked", "retrying"]).optional(),
    records: z.array(checkRecordSchema).optional(),
    ai_usage: z.array(aiUsageRowSchema).optional(),
  })
  .transform((raw, context): StatusView => {
    const sources = raw.sources.map((row) => {
      const id = parseEntityId(row.source);
      return id.kind === "ok"
        ? {
            id: id.value,
            name: asFreeText(text(sourceKeys[row.source], "ko")),
            lastSuccess: row.last_success,
          }
        : undefined;
    });
    const kept = sources.filter((row) => row !== undefined);
    if (kept.length !== sources.length) {
      context.addIssue({ code: "custom", message: "source" });
      return z.NEVER;
    }
    const unavailableReason =
      raw.ai_runtime_problem === undefined
        ? text("status.claudeMissing", "ko")
        : statusIpcText(runtimeProblemKeys[raw.ai_runtime_problem], "ko");
    return {
      records: raw.records ?? [],
      aiRuntime:
        raw.ai_runtime === "ready"
          ? { kind: "ready" }
          : {
              kind: "unavailable",
              reason: asFreeText(unavailableReason),
            },
      aiLimit:
        raw.ai_resumes_at === undefined
          ? { kind: "available" }
          : { kind: "waiting", resumesAt: raw.ai_resumes_at },
      sources: kept,
      aiUsage: raw.ai_usage ?? [],
      ...(raw.web_model === undefined
        ? {}
        : { webModel: { kind: raw.web_model } }),
    };
  });

export const settleSelfCheck = (
  outcome: WireOutcome,
): Result<SelfCheckView, IpcFailure> =>
  settleWithSchema(outcome, selfCheckSchema);

export const settleStatus = (
  outcome: WireOutcome,
): Result<StatusView, IpcFailure> => settleWithSchema(outcome, statusSchema);
