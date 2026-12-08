import { z } from "zod";
import {
  emptyFreeText,
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  text,
  type ChartDecimal,
  type FreeText,
  type UiText,
} from "../lib";
import { statusIpcText } from "./messages";
import type { ParseDropRow, StatusView } from "./screen-sources";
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

const detailPrefixMap = [
  ["dart-missing-core-accounts", "parseDropDetail.dart-missing-core-accounts"],
  [
    "dart-unsupported-currency-rows",
    "parseDropDetail.dart-unsupported-currency-rows",
  ],
  [
    "dart-nonempty-list-yielded-no-lines",
    "parseDropDetail.dart-nonempty-list-yielded-no-lines",
  ],
  ["dart-amount-parse-failed", "parseDropDetail.dart-amount-parse-failed"],
  [
    "dart-share-count-row-unmapped",
    "parseDropDetail.dart-share-count-row-unmapped",
  ],
  ["dart-share-count-", "parseDropDetail.dart-share-count-unusable"],
  ["sec-invalid-end-date", "parseDropDetail.sec-invalid-end-date"],
  ["sec-unparseable-amount", "parseDropDetail.sec-unparseable-amount"],
  [
    "sec-annual-record-incomplete",
    "parseDropDetail.sec-annual-record-incomplete",
  ],
  [
    "sec-facts-no-mapped-annual-records",
    "parseDropDetail.sec-facts-no-mapped-annual-records",
  ],
  ["annual-statements-", "parseDropDetail.annual-statements-unusable"],
  ["share-count-unit-not-count", "parseDropDetail.share-count-unit-not-count"],
  [
    "macro-series-insufficient-for-zscore",
    "parseDropDetail.macro-series-insufficient-for-zscore",
  ],
  ["quant-currency-mismatch", "parseDropDetail.quant-currency-mismatch"],
  [
    "quant-candles-no-daily-bars",
    "parseDropDetail.quant-candles-no-daily-bars",
  ],
  ["feed-stored-items-unlinked", "parseDropDetail.feed-stored-items-unlinked"],
  ["dart-invalid-stock-code", "parseDropDetail.dart-invalid-stock-code"],
  ["sec-disclosure-missing-url", "parseDropDetail.sec-disclosure-missing-url"],
  [
    "sec-tracked-target-missing-cik",
    "parseDropDetail.sec-tracked-target-missing-cik",
  ],
  [
    "tracked-news-target-missing-link-id",
    "parseDropDetail.tracked-news-target-missing-link-id",
  ],
  ["history-skipped", "parseDropDetail.history-skipped"],
  ["open-orders-dropped", "parseDropDetail.orders-dropped"],
  ["closed-orders-dropped", "parseDropDetail.orders-dropped"],
  [
    "dashboard-research-audit-withheld",
    "parseDropDetail.dashboard-research-audit-withheld",
  ],
  ["deep-research-", "parseDropDetail.deep-research-rejected"],
] as const;

const resolveParseDropDetail = (rawDetail: FreeText): FreeText | undefined => {
  const trimmed = rawDetail.trim();
  if (trimmed.length === 0) return undefined;
  const matched = detailPrefixMap.find(([prefix]) =>
    trimmed.startsWith(prefix),
  );
  if (matched !== undefined) {
    return asFreeText(statusIpcText(matched[1], "ko"));
  }
  const parsed = parseFreeText(trimmed);
  return parsed.kind === "ok" ? parsed.value : undefined;
};

const rawParseDropRowSchema = z.strictObject({
  source: z.enum(parseDropSourceCodes),
  stage: z.enum(parseDropStageCodes),
  reason: z.enum(parseDropReasonCodes),
  dropped_count: z.number().int().nonnegative(),
  last_seen_at: timestampSchema,
  detail: z.string(),
});

const toParseDropRow = (
  raw: Readonly<z.infer<typeof rawParseDropRowSchema>>,
): ParseDropRow | undefined => {
  const id = parseEntityId(`${raw.source}:${raw.stage}:${raw.reason}`);
  const count = parseChartDecimal(String(raw.dropped_count));
  const detailText = parseFreeText(raw.detail);
  if (id.kind !== "ok" || count.kind !== "ok" || detailText.kind !== "ok")
    return undefined;
  const detail = resolveParseDropDetail(detailText.value);
  return {
    id: id.value,
    source: asFreeText(resolveParseDropSource(raw.source)),
    stage: asFreeText(statusIpcText(parseDropStageKeys[raw.stage], "ko")),
    reason: asFreeText(statusIpcText(parseDropReasonKeys[raw.reason], "ko")),
    ...(detail === undefined ? {} : { detail }),
    droppedCount: count.value,
    lastSeenAt: raw.last_seen_at,
  };
};

export type ParseDropBatch = {
  readonly rows: readonly ParseDropRow[];
  readonly total?: ChartDecimal | undefined;
};

export const parseDropListSchema = z
  .array(rawParseDropRowSchema)
  .transform((rawRows, context): ParseDropBatch => {
    const mapped = rawRows.map(toParseDropRow);
    const rows = mapped.filter((row) => row !== undefined);
    if (rows.length !== mapped.length) {
      context.addIssue({ code: "custom", message: "parseDropRow" });
      return z.NEVER;
    }
    if (rawRows.length === 0) return { rows };
    const totalNumber = rawRows.reduce(
      (sum, row) => sum + row.dropped_count,
      0,
    );
    const total = parseChartDecimal(String(totalNumber));
    return {
      rows,
      ...(total.kind === "ok" ? { total: total.value } : {}),
    };
  });

export const parseDropFields = (
  batch: ParseDropBatch | undefined,
): Pick<StatusView, "parseDrops" | "parseDropsTotal"> => ({
  parseDrops: batch?.rows ?? [],
  ...(batch?.total === undefined ? {} : { parseDropsTotal: batch.total }),
});
