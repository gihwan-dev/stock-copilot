import { z } from "zod";
import { moneySchema, signedSchema } from "./portfolio-wire";
import type { UnrealizedPnl } from "./portfolio-views";

const readySchema = z.strictObject({
  state: z.literal("ready"),
  profit: signedSchema,
  purchase: moneySchema,
  basis: z.enum(["exact", "approximate"]),
});

const gapSchema = z.strictObject({
  state: z.enum(["missing-fx", "missing-price", "not-computable", "empty"]),
  profit: z.null(),
  purchase: z.null(),
  basis: z.null(),
});

const unrealizedSchema = z
  .union([readySchema, gapSchema])
  .transform((raw): UnrealizedPnl =>
    raw.state === "ready"
      ? {
          state: raw.state,
          profit: raw.profit,
          purchase: raw.purchase,
          basis: raw.basis,
        }
      : { state: raw.state },
  );

export const optionalUnrealized = unrealizedSchema
  .nullish()
  .transform((value) => value ?? undefined);
