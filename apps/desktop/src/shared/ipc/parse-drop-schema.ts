import { z } from "zod";
import {
  emptyFreeText,
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  text,
  type FreeText,
  type UiText,
} from "../lib";
import { statusIpcText } from "./messages";
import type { ParseDropRow } from "./screen-sources";
import {
  parseDropExtraSourceKeys,
  parseDropReasonCodes,
  parseDropReasonKeys,
  parseDropSourceCodes,
  parseDropStageCodes,
  parseDropStageKeys,
  sourceKeys,
} from "./status-codes";

type ParseDropSourceCode =
  keyof typeof sourceKeys | keyof typeof parseDropExtraSourceKeys;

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

const resolveParseDropSource = (source: ParseDropSourceCode): UiText =>
  source === "toss-broker" || source === "ai-analysis"
    ? statusIpcText(parseDropExtraSourceKeys[source], "ko")
    : text(sourceKeys[source], "ko");

export const parseDropRowSchema = z
  .strictObject({
    source: z.enum(parseDropSourceCodes),
    stage: z.enum(parseDropStageCodes),
    reason: z.enum(parseDropReasonCodes),
    dropped_count: z.number().int().nonnegative(),
    last_seen_at: timestampSchema,
    detail: z.string(),
  })
  .transform((raw, context): ParseDropRow => {
    const id = parseEntityId(`${raw.source}:${raw.stage}:${raw.reason}`);
    const count = parseChartDecimal(String(raw.dropped_count));
    if (id.kind !== "ok" || count.kind !== "ok") {
      context.addIssue({ code: "custom", message: "parseDropRow" });
      return z.NEVER;
    }
    const trimmedDetail = raw.detail.trim();
    const detail =
      trimmedDetail.length === 0 ? undefined : parseFreeText(trimmedDetail);
    return {
      id: id.value,
      source: asFreeText(resolveParseDropSource(raw.source)),
      stage: asFreeText(statusIpcText(parseDropStageKeys[raw.stage], "ko")),
      reason: asFreeText(statusIpcText(parseDropReasonKeys[raw.reason], "ko")),
      ...(detail?.kind === "ok" ? { detail: detail.value } : {}),
      droppedCount: count.value,
      lastSeenAt: raw.last_seen_at,
    };
  });
