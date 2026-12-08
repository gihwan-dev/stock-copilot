import { z } from "zod";
import {
  chatIdSchema,
  parseEntityId,
  freeTextSchema,
  parseChartDecimal,
  parseQuantity,
  parseTimestamp,
  type ChartDecimal,
  type Quantity,
  type Result,
  type Timestamp,
} from "../lib";
import type {
  AllocationRow,
  AllocationView,
  CurrencyValue,
  HoldingRow,
  PortfolioView,
} from "./screen-sources";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";
import {
  krwInput,
  krwSignedSchema,
  moneySchema,
  readMoney,
  signedSchema,
} from "./portfolio-wire";

const percentSchema = signedSchema.shape.rate;

const withoutCostSchema = z
  .string()
  .regex(/^[1-9]\d*$/u)
  .transform((raw, context): ChartDecimal => {
    const parsed = parseChartDecimal(raw);
    if (parsed.kind === "ok") return parsed.value;
    context.addIssue({ code: "custom", message: "count" });
    return z.NEVER;
  })
  .nullish()
  .transform((value) => value ?? undefined);
import { optionalUnrealized } from "./unrealized-schema";

const timestampSchema = z.unknown().transform((value, context): Timestamp => {
  const parsed = parseTimestamp(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "timestamp" });
  return z.NEVER;
});

const usdConversionSchema = z
  .strictObject({
    krw_per_usd: krwInput
      .extend({
        amount: z.string().regex(/^(?!-|0(?:\.0+)?$)/u),
      })
      .transform(readMoney),
    holdings_krw: krwInput.transform(readMoney),
    buying_power_krw: krwInput.transform(readMoney),
    profit_krw: krwSignedSchema
      .nullish()
      .transform((value) => value ?? undefined),
  })
  .transform((raw): NonNullable<PortfolioView["usdConversion"]> => ({
    krwPerUsd: raw.krw_per_usd,
    holdingsKrw: raw.holdings_krw,
    buyingPowerKrw: raw.buying_power_krw,
    profitKrw: raw.profit_krw,
  }));

const quantitySchema = z.string().transform((raw, context): Quantity => {
  const parsed = parseQuantity(raw);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "quantity" });
  return z.NEVER;
});

const holdingSchema = z
  .strictObject({
    symbol: z.string().min(1).max(32),
    name: freeTextSchema,
    trading: z.enum(["trading", "suspended"]),
    quantity: quantitySchema,
    value: moneySchema,
    profit: signedSchema,
    observed_at: timestampSchema.optional(),
  })
  .transform((raw, context): HoldingRow => {
    const id = chatIdSchema.safeParse(raw.symbol);
    const ticker = freeTextSchema.safeParse(raw.symbol);
    if (!id.success || !ticker.success) {
      context.addIssue({ code: "custom", message: "symbol" });
      return z.NEVER;
    }
    return {
      id: id.data,
      name: raw.name,
      ticker: ticker.data,
      trading: raw.trading,
      quantity: raw.quantity,
      value: raw.value,
      profit: raw.profit,
      ...(raw.observed_at === undefined ? {} : { observedAt: raw.observed_at }),
    };
  });

const currencySchema = z
  .strictObject({
    currency: z.enum(["KRW", "USD"]),
    holdings: moneySchema,
    buying_power: z.union([moneySchema, z.null()]),
    profit: optionalUnrealized,
  })
  .transform((raw): CurrencyValue => ({
    currency: raw.currency,
    holdings: raw.holdings,
    buyingPower: raw.buying_power ?? undefined,
    profit: raw.profit,
  }));

const portfolioSchema = z
  .strictObject({
    recorded_at: timestampSchema,
    total: moneySchema,
    total_coverage: z.enum(["complete", "partial"]),
    exchange_rate_at: z.union([timestampSchema, z.null()]),
    usd_conversion: usdConversionSchema
      .nullish()
      .transform((value) => value ?? undefined),
    currencies: z.array(currencySchema),
    holdings: z.array(holdingSchema),
    today: z.union([signedSchema, z.null()]),
    unrealized: optionalUnrealized,
    holdings_without_cost: withoutCostSchema,
  })
  .refine(
    (raw) =>
      raw.usd_conversion === undefined ||
      (raw.total_coverage === "complete" && raw.exchange_rate_at !== null),
  )
  .transform((raw): PortfolioView => ({
    recordedAt: raw.recorded_at,
    connection: "live",
    totalApproximate: raw.total,
    totalCoverage: raw.total_coverage,
    exchangeRate:
      raw.usd_conversion === undefined || raw.exchange_rate_at === null
        ? undefined
        : { kind: "mid-rate", at: raw.exchange_rate_at },
    usdConversion: raw.usd_conversion,
    currencies: raw.currencies,
    holdings: raw.holdings,
    today: raw.today ?? undefined,
    unrealized: raw.unrealized,
    holdingsWithoutCost: raw.holdings_without_cost,
  }));

const weightLevelSchema = z.enum(["normal", "warning", "over-cap"]);

const allocationRowSchema = z.strictObject({
  id: chatIdSchema,
  kind: z.enum(["holding", "cash-krw", "cash-usd"]),
  name: freeTextSchema,
  value: moneySchema,
  weight: percentSchema,
  weight_range: z.enum(["below-unit", "at-least-unit"]),
  level: weightLevelSchema,
});

const sectorRowSchema = allocationRowSchema.extend({
  id: z
    .string()
    .min(1)
    .max(128)
    .transform((value, context) => {
      const id = parseEntityId(value);
      if (id.kind === "ok") return id.value;
      context.addIssue({ code: "custom", message: "sector" });
      return z.NEVER;
    }),
  kind: z.enum(["sector", "etf-fund", "cash", "unclassified"]),
  level: weightLevelSchema.nullable(),
});

const allocationRow = (
  raw: Readonly<
    z.output<typeof allocationRowSchema> | z.output<typeof sectorRowSchema>
  >,
): AllocationRow => ({
  id: raw.id,
  kind: raw.kind,
  label: raw.name,
  value: raw.value,
  weight: raw.weight,
  weightRange: raw.weight_range,
  level: raw.level,
});

const allocationSchema = z
  .strictObject({
    instruments: z.array(allocationRowSchema.transform(allocationRow)),
    sectors: z.array(sectorRowSchema.transform(allocationRow)),
    sector_refresh: z.enum(["pending", "settled"]),
    concentration: z.enum(["balanced", "concentrated"]),
    recorded_at: timestampSchema.optional(),
  })
  .transform((raw): AllocationView => ({
    instruments: raw.instruments,
    sectors: raw.sectors,
    sectorRefresh: raw.sector_refresh,
    concentration: raw.concentration,
    ...(raw.recorded_at === undefined ? {} : { recordedAt: raw.recorded_at }),
  }));

export const settlePortfolio = (
  outcome: WireOutcome,
): Result<PortfolioView, IpcFailure> =>
  settleWithSchema(outcome, portfolioSchema);

export const settleAllocation = (
  outcome: WireOutcome,
): Result<AllocationView, IpcFailure> =>
  settleWithSchema(outcome, allocationSchema);
