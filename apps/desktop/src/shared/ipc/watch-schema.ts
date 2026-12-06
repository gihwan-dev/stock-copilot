import { z } from "zod";
import {
  freeTextSchema,
  parseChartDecimal,
  parseCoreTicker,
  parseEntityId,
  parseMoney,
  type ChartDecimal,
  type EntityId,
  type FreeText,
  type Money,
  type Ticker,
} from "../lib";
import type { SignalWatchCardView } from "./watch-views";

export const buyConditionEnum = z.enum([
  "close_above_long_average",
  "short_average_above_long",
  "near_year_high",
  "index_outperformance",
  "squeeze_breakout",
  "no_risk_disclosure",
]);

export const watchDecimal = z
  .unknown()
  .transform((value, context): ChartDecimal => {
    const parsed = parseChartDecimal(
      typeof value === "number" && Number.isSafeInteger(value)
        ? String(value)
        : value,
    );
    if (parsed.kind === "ok") return parsed.value;
    context.addIssue({ code: "custom", message: "decimal" });
    return z.NEVER;
  });

export const watchSymbolSchema = z
  .unknown()
  .transform(
    (value, context): { readonly id: EntityId; readonly ticker: Ticker } => {
      const id = parseEntityId(value);
      const ticker = parseCoreTicker(value);
      if (id.kind === "ok" && ticker.kind === "ok")
        return { id: id.value, ticker: ticker.value };
      context.addIssue({ code: "custom", message: "symbol" });
      return z.NEVER;
    },
  );

const optionalFreeText = z
  .union([freeTextSchema, z.null()])
  .transform((value): FreeText | undefined => value ?? undefined);

const optionalWatchDecimal = z
  .union([watchDecimal, z.null()])
  .transform((value): ChartDecimal | undefined => value ?? undefined);

const optionalMoneyWithLabel = z
  .union([
    z
      .strictObject({
        amount: z.string(),
        currency: z.enum(["KRW", "USD"]),
      })
      .transform(
        (raw, context): { readonly money: Money; readonly label: FreeText } => {
          const parsedMoney = parseMoney(raw.amount, raw.currency);
          const parsedLabel = freeTextSchema.safeParse(
            `${raw.amount} ${raw.currency}`,
          );
          if (parsedMoney.kind === "ok" && parsedLabel.success)
            return { money: parsedMoney.value, label: parsedLabel.data };
          context.addIssue({ code: "custom", message: "money" });
          return z.NEVER;
        },
      ),
    z.null(),
  ])
  .transform(
    (
      value,
    ): {
      readonly money: Money | undefined;
      readonly label: FreeText | undefined;
    } =>
      value === null
        ? { money: undefined, label: undefined }
        : { money: value.money, label: value.label },
  );

const toNaturalHitsLabel = (
  hits: ChartDecimal | undefined,
): FreeText | undefined => {
  if (hits === undefined) return undefined;
  const parsed = freeTextSchema.safeParse(String(hits));
  return parsed.success ? parsed.data : undefined;
};

export const watchCardSchema = z
  .strictObject({
    symbol: watchSymbolSchema,
    name: freeTextSchema,
    origin: z.enum(["holding", "watchlist"]),
    direction: z.enum(["buy", "sell"]),
    watchState: z.enum([
      "signal_active",
      "near_threshold",
      "watch_neutral",
      "market_closed_standby",
    ]),
    market: z.enum(["open", "closed"]),
    price: optionalMoneyWithLabel,
    metConditions: z.array(buyConditionEnum),
    metCount: watchDecimal,
    shortfallPct: optionalFreeText,
    stopLine: optionalMoneyWithLabel,
    stopMarginPct: optionalFreeText,
    cappedProbability: optionalFreeText,
    capFlag: z.enum(["within_scale", "capped_seventy"]),
    deltaVsBasePp: optionalFreeText,
    naturalHitsPerHundred: optionalWatchDecimal,
    sampleReadiness: z.enum(["cold", "warming", "mature"]),
    aiCounterargument: optionalFreeText,
  })
  .transform((raw): SignalWatchCardView => ({
    id: raw.symbol.id,
    name: raw.name,
    ticker: raw.symbol.ticker,
    origin: raw.origin,
    direction: raw.direction,
    watchState: raw.watchState,
    market: raw.market,
    price: raw.price.money,
    priceLabel: raw.price.label,
    metConditions: raw.metConditions,
    metCount: raw.metCount,
    shortfallPct: raw.shortfallPct,
    stopLine: raw.stopLine.money,
    stopLineLabel: raw.stopLine.label,
    stopMarginPct: raw.stopMarginPct,
    cappedProbability: raw.cappedProbability,
    capFlag: raw.capFlag,
    deltaVsBasePp: raw.deltaVsBasePp,
    naturalHitsPerHundred: raw.naturalHitsPerHundred,
    naturalHitsLabel: toNaturalHitsLabel(raw.naturalHitsPerHundred),
    sampleReadiness: raw.sampleReadiness,
    aiCounterargument: raw.aiCounterargument,
  }));
