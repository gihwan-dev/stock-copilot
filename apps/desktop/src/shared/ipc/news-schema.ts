import { z } from "zod";
import { parseTimestamp } from "../lib";
import { toggleSchema } from "./ai-schema";
import { aliasSchema, storedContactSchema, tickerSchema } from "./schema";

const newsSources = [
  "KindDisclosure",
  "DartDisclosureApi",
  "DartDisclosureRss",
  "DartFundamentals",
  "Hankyung",
  "Maekyung",
  "Yonhap",
  "Edaily",
  "SegyeFinance",
  "GoogleNews",
  "YahooFinance",
  "SecEdgar",
  "BankOfKorea",
  "FederalReserve",
  "UsTreasury",
  "Fred",
] as const;
export const intervalMinutes = ["1", "2", "5", "10", "15", "30", "60"] as const;
export type IntervalMinutes = "1" | "2" | "5" | "10" | "15" | "30" | "60";
export const dailyMovePercents = ["3", "5", "7", "10"] as const;
export type DailyMovePercent = "3" | "5" | "7" | "10";
export const newsPerHourCounts = ["3", "5", "10", "20"] as const;
export type NewsPerHour = "3" | "5" | "10" | "20";
export type OptionalKey = "dart" | "fred" | "ecos";

const sourceSchema = z
  .object({
    source: z.enum(newsSources),
    state: toggleSchema,
    body_reading: z.enum(["on", "off", "locked"]),
    interval_minutes: z.enum(intervalMinutes),
  })
  .strict()
  .readonly();
export type SourceSetting = z.infer<typeof sourceSchema>;
const aliasRowSchema = z
  .object({ alias: aliasSchema, ticker: tickerSchema })
  .strict()
  .readonly();
export type AliasRow = z.infer<typeof aliasRowSchema>;
const presenceSchema = z.enum(["set", "unset"]);
const routeStateSchema = z.enum(["unset", "waiting", "connected", "failing"]);
export type RouteState = z.infer<typeof routeStateSchema>;
const routesSchema = z
  .object({ dart: routeStateSchema, sec: routeStateSchema })
  .strict()
  .readonly();
const keyCheckResults = [
  "confirmed",
  "key_rejected",
  "quota_exceeded",
  "rate_limited",
  "ip_blocked",
  "account_action",
  "unreachable",
  "service_trouble",
] as const;
export type KeyCheckResult =
  | "confirmed"
  | "key_rejected"
  | "quota_exceeded"
  | "rate_limited"
  | "ip_blocked"
  | "account_action"
  | "unreachable"
  | "service_trouble";
const checkedAtSchema = z.unknown().transform((value, context) => {
  const parsed = parseTimestamp(value);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "checked_at" });
  return z.NEVER;
});
const keyCheckSchema = z
  .object({ result: z.enum(keyCheckResults), checked_at: checkedAtSchema })
  .strict()
  .readonly();
export type KeyCheck = z.infer<typeof keyCheckSchema>;
const keyChecksSchema = z
  .object({
    dart: keyCheckSchema.nullable(),
    fred: keyCheckSchema.nullable(),
    ecos: keyCheckSchema.nullable(),
  })
  .strict()
  .readonly();
const wakeSchema = z
  .object({
    daily_move_percent: z.enum(dailyMovePercents),
    news_per_hour: z.enum(newsPerHourCounts),
  })
  .strict()
  .readonly();
export type WakeCriteria = z.infer<typeof wakeSchema>;
export const newsSettingsSchema = z
  .object({
    sources: z.array(sourceSchema).readonly(),
    keys: z
      .object({
        dart: presenceSchema,
        fred: presenceSchema,
        ecos: presenceSchema,
      })
      .strict()
      .readonly(),
    sec_contact: storedContactSchema.nullable(),
    wake: wakeSchema,
    aliases: z.array(aliasRowSchema).readonly(),
    routes: routesSchema.optional(),
    unreachable: z.array(z.enum(newsSources)).readonly().optional(),
    checks: keyChecksSchema.optional(),
  })
  .strict()
  .readonly();
export type NewsSettings = z.infer<typeof newsSettingsSchema>;
