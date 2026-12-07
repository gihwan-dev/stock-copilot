import { z } from "zod";
import {
  parseMoney,
  parsePercentDisplay,
  type Money,
  type PercentDisplay,
} from "../lib";

const moneyInput = z.strictObject({
  amount: z.string(),
  currency: z.enum(["KRW", "USD"]),
});

export const readMoney = (
  raw: Readonly<z.output<typeof moneyInput>>,
  context: Readonly<z.RefinementCtx>,
): Money => {
  const parsed = parseMoney(raw.amount, raw.currency);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "money" });
  return z.NEVER;
};

export const moneySchema = moneyInput.transform(readMoney);

export const krwInput = moneyInput.extend({ currency: z.literal("KRW") });

const percentSchema = z.string().transform((raw, context): PercentDisplay => {
  const parsed = parsePercentDisplay(raw);
  if (parsed.kind === "ok") return parsed.value;
  context.addIssue({ code: "custom", message: "percent" });
  return z.NEVER;
});

export const signedSchema = z.strictObject({
  amount: moneySchema,
  rate: percentSchema,
  direction: z.enum(["up", "down", "flat"]),
});

export const krwSignedSchema = signedSchema.extend({
  amount: krwInput.transform(readMoney),
});
