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
  OrderReconciliationIssue,
  OrderReconciliationView,
} from "./order-views";
import { parseDropFields, parseDropListSchema } from "./parse-drop-schema";
import type {
  AiUsageRow,
  CheckRecord,
  SelfCheckView,
  SourceStatus,
  StatusView,
} from "./screen-sources";
import { aiTaskCodes, aiTaskKeys } from "./ai-task-codes";
import {
  checkDetailCodes,
  checkDetailKeys,
  checkKindCodes,
  checkKindKeys,
  reconciliationIssueCodes,
  reconciliationIssueKeys,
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

const reconciliationIssueSchema = z
  .strictObject({
    kind: z.enum(reconciliationIssueCodes),
    client_order_id: z.string(),
    broker_order_id: z.union([z.string(), z.null()]).optional(),
  })
  .transform((raw, context): OrderReconciliationIssue => {
    const id = parseEntityId(`${raw.kind}:${raw.client_order_id}`);
    const shownOrder = parseFreeText(
      raw.broker_order_id ?? raw.client_order_id,
    );
    if (id.kind !== "ok" || shownOrder.kind !== "ok") {
      context.addIssue({ code: "custom", message: "reconciliationIssue" });
      return z.NEVER;
    }
    return {
      id: id.value,
      kind: raw.kind,
      orderId: shownOrder.value,
      detail: asFreeText(
        statusIpcText(reconciliationIssueKeys[raw.kind], "ko"),
      ),
    };
  });

const orderReconciliationSchema = z
  .strictObject({
    status: z.enum(["consistent", "mismatched", "incomplete", "failed"]),
    checked_at: timestampSchema,
    issues: z.array(reconciliationIssueSchema),
  })
  .transform((raw): OrderReconciliationView => ({
    status: raw.status,
    checkedAt: raw.checked_at,
    issues: raw.issues,
  }));

const rawSourceSchema = z.strictObject({
  source: z.enum(sourceCodes),
  last_success: optionalTimestamp,
});

const parseSources = (
  rawSources: readonly z.infer<typeof rawSourceSchema>[],
): readonly SourceStatus[] | undefined => {
  const mapped = rawSources.map((row) => {
    const id = parseEntityId(row.source);
    return id.kind === "ok"
      ? {
          id: id.value,
          name: asFreeText(text(sourceKeys[row.source], "ko")),
          lastSuccess: row.last_success,
        }
      : undefined;
  });
  const kept = mapped.filter((row) => row !== undefined);
  return kept.length === mapped.length ? kept : undefined;
};

const rawStatusSchema = z.strictObject({
  ai_runtime: z.enum(["ready", "missing"]),
  ai_runtime_problem: z.enum(runtimeProblemCodes).optional(),
  ai_resumes_at: optionalTimestamp,
  sources: z.array(rawSourceSchema),
  web_model: z.enum(["blocked", "retrying"]).optional(),
  records: z.array(checkRecordSchema).optional(),
  ai_usage: z.array(aiUsageRowSchema).optional(),
  order_reconciliation: orderReconciliationSchema.optional(),
  parse_drops: parseDropListSchema.optional(),
  checked_at: timestampSchema.optional(),
});

const buildAiState = (
  raw: Readonly<z.infer<typeof rawStatusSchema>>,
): Pick<StatusView, "aiRuntime" | "aiLimit" | "webModel"> => {
  const unavailableReason =
    raw.ai_runtime_problem === undefined
      ? text("status.claudeMissing", "ko")
      : statusIpcText(runtimeProblemKeys[raw.ai_runtime_problem], "ko");
  return {
    aiRuntime:
      raw.ai_runtime === "ready"
        ? { kind: "ready" }
        : { kind: "unavailable", reason: asFreeText(unavailableReason) },
    aiLimit:
      raw.ai_resumes_at === undefined
        ? { kind: "available" }
        : { kind: "waiting", resumesAt: raw.ai_resumes_at },
    ...(raw.web_model === undefined
      ? {}
      : { webModel: { kind: raw.web_model } }),
  };
};

const statusSchema = rawStatusSchema.transform((raw, context): StatusView => {
  const sources = parseSources(raw.sources);
  if (sources === undefined) {
    context.addIssue({ code: "custom", message: "source" });
    return z.NEVER;
  }
  return {
    records: raw.records ?? [],
    ...buildAiState(raw),
    sources,
    aiUsage: raw.ai_usage ?? [],
    ...parseDropFields(raw.parse_drops),
    ...(raw.order_reconciliation === undefined
      ? {}
      : { orderReconciliation: raw.order_reconciliation }),
    ...(raw.checked_at === undefined ? {} : { checkedAt: raw.checked_at }),
  };
});

export const settleSelfCheck = (
  outcome: WireOutcome,
): Result<SelfCheckView, IpcFailure> =>
  settleWithSchema(outcome, selfCheckSchema);
export const settleStatus = (
  outcome: WireOutcome,
): Result<StatusView, IpcFailure> => settleWithSchema(outcome, statusSchema);
