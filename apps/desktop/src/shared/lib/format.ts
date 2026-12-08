import type {
  ChartDecimal,
  Count,
  EntityId,
  FormattedNumber,
  FreeText,
  Ticker,
  Timestamp,
  UiText,
} from "./brand";
import type { Money, Price, Quantity, PercentDisplay } from "./money";
import { readDecimalForNumberDisplay } from "./money";
import { text, type MessageKey } from "./messages";

type Direction = "up" | "down" | "flat";
type NumericInput =
  | {
      readonly kind: "money";
      readonly value: Money | Price;
      readonly notation?: "full" | "compact";
    }
  | { readonly kind: "quantity"; readonly value: Quantity }
  | { readonly kind: "percent" | "probability"; readonly value: PercentDisplay }
  | { readonly kind: "decimal"; readonly value: ChartDecimal }
  | { readonly kind: "unavailable" };
type AvailableInput = Exclude<NumericInput, { readonly kind: "unavailable" }>;
export type Display =
  | { readonly kind: "available"; readonly text: FormattedNumber }
  | { readonly kind: "unavailable"; readonly text: UiText };
const unavailable = (): Display => ({
  kind: "unavailable",
  text: text("number.unavailable", "ko"),
});
const group = (d: string): string => d.replace(/\B(?=(\d{3})+(?!\d))/gu, ",");
const compactPart = (p: readonly [string, MessageKey]): string =>
  /^0*$/u.test(p[0])
    ? ""
    : `${group(p[0].replace(/^0+/u, ""))}${text(p[1], "ko")}`;
const compactInteger = (d: string): string =>
  d.length <= 4
    ? group(d)
    : (
        [
          [d.slice(0, -12), "number.jo"],
          [d.slice(-12, -8), "number.eok"],
          [d.slice(-8, -4), "number.man"],
          [d.slice(-4), "number.empty"],
        ] as const
      )
        .map(compactPart)
        .filter((part): boolean => part !== "")
        .join(" ");
export const directionStatus = (d: unknown): "valid" | "invalid" =>
  d === "up" || d === "down" || d === "flat" ? "valid" : "invalid";
const currencyStatus = (c: unknown): "valid" | "invalid" =>
  c === "KRW" || c === "USD" ? "valid" : "invalid";
const directionMatches = (
  raw: string,
  d?: Direction,
): "matching" | "mismatched" => {
  if (d === undefined || /^-?0(?:\.0+)?$/u.test(raw)) return "matching";
  if (directionStatus(d) === "invalid" || d === "flat") return "mismatched";
  return raw.startsWith("-") === (d === "down") ? "matching" : "mismatched";
};
const sign = (raw: string, d?: Direction): string => {
  if (/^-?0(?:\.0+)?$/u.test(raw)) return "";
  if (raw.startsWith("-")) return "−";
  return d === "up" ? "+" : "";
};
const magnitude = (raw: string, input: AvailableInput): string => {
  const unsigned = raw.replace(/^-/u, "");
  if (
    input.kind === "money" &&
    input.value.currency === "KRW" &&
    input.notation === "compact" &&
    !raw.includes(".")
  )
    return compactInteger(unsigned);
  const [integer = "", fraction] = unsigned.split(".");
  return fraction === undefined
    ? group(integer)
    : `${group(integer)}.${fraction}`;
};
const unitText = (input: AvailableInput): string => {
  switch (input.kind) {
    case "money":
      return input.value.currency === "KRW" ? text("number.won", "ko") : "";
    case "quantity":
      return text("number.shares", "ko");
    case "percent":
    case "probability":
      return "%";
    case "decimal":
      return "";
  }
};
const valueStatus = (
  raw: string,
  input: AvailableInput,
): "valid" | "invalid" => {
  if (!/^-?(0|[1-9]\d*)(\.\d+)?$/u.test(raw)) return "invalid";
  if (input.kind === "probability" && !/^[1-9]\d?$/u.test(raw))
    return "invalid";
  if (
    input.kind === "money" &&
    currencyStatus(input.value.currency) === "invalid"
  )
    return "invalid";
  return "valid";
};
export const formatNumber = (
  input: NumericInput,
  direction?: Direction,
): Display => {
  if (input.kind === "unavailable") return unavailable();
  const raw =
    input.kind === "decimal"
      ? input.value
      : readDecimalForNumberDisplay(input.value);
  if (typeof raw !== "string" || valueStatus(raw, input) === "invalid")
    return unavailable();
  if (directionMatches(raw, direction) === "mismatched") return unavailable();
  const prefix =
    input.kind === "money" && input.value.currency === "USD" ? "$" : "";
  return {
    kind: "available",
    text: `${sign(raw, direction)}${prefix}${magnitude(raw, input)}${unitText(input)}` as FormattedNumber,
  };
};
export const formatPriceChange = (
  amount: Money,
  rate: PercentDisplay,
  direction: Direction | undefined,
): Display => {
  if (direction === undefined) return unavailable();
  const money = formatNumber({ kind: "money", value: amount }, direction);
  const percent = formatNumber({ kind: "percent", value: rate }, direction);
  if (money.kind === "unavailable" || percent.kind === "unavailable")
    return unavailable();
  return {
    kind: "available",
    text: `${money.text}${text("number.openRate", "ko")}${percent.text}${text("number.closeRate", "ko")}` as FormattedNumber,
  };
};
export type DataDisplayInput =
  FreeText | Ticker | Timestamp | EntityId | Count | ChartDecimal | UiText;
export const formatDataValue = (value: DataDisplayInput): FormattedNumber =>
  (typeof value === "number"
    ? group(value.toString())
    : value) as FormattedNumber;
export const dataValueWords = (
  value: FormattedNumber,
): readonly {
  readonly offset: number;
  readonly space: FormattedNumber;
  readonly word: FormattedNumber;
}[] =>
  Array.from(value.matchAll(/(\s*)(\S+)/gu), (match) => ({
    offset: match.index,
    space: (match[1] ?? "") as FormattedNumber,
    word: (match[2] ?? "") as FormattedNumber,
  }));
export const formatTimestampValue = (value: Timestamp): FormattedNumber =>
  (value.length >= 16 && value.charAt(10) === "T"
    ? `${value.slice(0, 10)} ${value.slice(11, 16)}`
    : value) as FormattedNumber;
const floor = Math.floor;
const pad2 = (n: number): string => String(n).padStart(2, "0");
const toInt = (raw: string): number =>
  Array.from(raw).reduce((acc, ch) => acc * 10 + ch.charCodeAt(0) - 48, 0);
const daysFromCivil = (y: number, m: number, d: number): number => {
  const yr = m <= 2 ? y - 1 : y;
  const era = floor((yr >= 0 ? yr : yr - 399) / 400);
  const yoe = yr - era * 400;
  const doy = floor((153 * (m + (m > 2 ? -3 : 9)) + 2) / 5) + d - 1;
  return (
    era * 146097 + yoe * 365 + floor(yoe / 4) - floor(yoe / 100) + doy - 719468
  );
};
const civilFromDays = (z: number): readonly [number, number, number] => {
  const s = z + 719468;
  const era = floor((s >= 0 ? s : s - 146096) / 146097);
  const doe = s - era * 146097;
  const yoe = floor(
    (doe - floor(doe / 1460) + floor(doe / 36524) - floor(doe / 146096)) / 365,
  );
  const doy = doe - (365 * yoe + floor(yoe / 4) - floor(yoe / 100));
  const mp = floor((5 * doy + 2) / 153);
  const m = mp + (mp < 10 ? 3 : -9);
  const md = doy - floor((153 * mp + 2) / 5) + 1;
  return [yoe + era * 400 + (m <= 2 ? 1 : 0), m, md];
};
type KstParts = readonly [number, number, number, number, string];
const parseZone = (z: string): number =>
  z === "Z"
    ? 0
    : (z.startsWith("-") ? -1 : 1) *
      (toInt(z.slice(1, 3)) * 60 + toInt(z.slice(4, 6)));
const parseKst = (raw: Timestamp): KstParts | undefined => {
  const m =
    /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::\d{2}(?:\.\d+)?)?(Z|[+-]\d{2}:\d{2})$/u.exec(
      raw,
    );
  if (m === null) return undefined;
  const [, y = "", mo = "", d = "", h = "", mn = "", z = "Z"] = m;
  const d0 = daysFromCivil(toInt(y), toInt(mo), toInt(d)) * 1440;
  const mins = d0 + toInt(h) * 60 + toInt(mn) - parseZone(z) + 540;
  const day = floor(mins / 1440);
  const rem = mins - day * 1440;
  const [ky, km, kd] = civilFromDays(day);
  return [day, ky, km, kd, `${pad2(floor(rem / 60))}:${pad2(rem % 60)}`];
};
export type RelativeTimestamp = {
  readonly recency: "today" | "yesterday" | "past" | "other" | "neutral";
  readonly stale: "yes" | "no";
  readonly text: FormattedNumber;
};
const rel = (
  recency: RelativeTimestamp["recency"],
  shown: string,
): RelativeTimestamp => ({
  recency,
  stale: recency === "yesterday" || recency === "past" ? "yes" : "no",
  text: shown as FormattedNumber,
});
export const formatRelativeTimestamp = (
  value: Timestamp,
  reference: Timestamp | undefined,
): RelativeTimestamp => {
  const t = parseKst(value);
  const r = reference === undefined ? undefined : parseKst(reference);
  if (t === undefined || r === undefined)
    return rel("neutral", formatTimestampValue(value));
  const diff = t[0] - r[0];
  if (diff === 0) return rel("today", `${text("time.today", "ko")} ${t[4]}`);
  if (diff === -1)
    return rel("yesterday", `${text("time.yesterday", "ko")} ${t[4]}`);
  if (diff <= -2) {
    const shown =
      t[1] === r[1]
        ? `${pad2(t[2])}${text("time.month", "ko")} ${pad2(t[3])}${text("time.day", "ko")} ${t[4]}`
        : `${String(t[1]).padStart(4, "0")}-${pad2(t[2])}-${pad2(t[3])} ${t[4]}`;
    return rel("past", shown);
  }
  return rel(
    "other",
    `${String(t[1]).padStart(4, "0")}-${pad2(t[2])}-${pad2(t[3])} ${t[4]}`,
  );
};
