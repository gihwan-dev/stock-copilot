import { expect, test } from "vitest";
import { wire } from "./schema";
import { settleSignals } from "./signals-schema";

const card = {
  symbol: "005930",
  name: "Samsung",
  direction: "buy",
  market: "closed",
  order_switch: "off",
  price: { amount: "71400", currency: "KRW" },
  ai_probability: "62.0",
  tracked_probability: "58.5",
  threshold: "55.0",
  bin_hit_rate: null,
  bin_count: "0",
  rationale: "memory",
  counterargument: "foundry",
  sources: [],
  proposal: null,
};

type WireBasis = {
  readonly kind: "probability" | "conditions" | "trailing_stop";
  readonly conditions: readonly (
    "near_year_high" | "index_outperformance" | "volume"
  )[];
  readonly stop_line: {
    readonly amount: "92200";
    readonly currency: "KRW";
  } | null;
};

const settle = (basis: WireBasis): ReturnType<typeof settleSignals> =>
  settleSignals({ status: "ok", data: wire({ cards: [{ ...card, basis }] }) });

test("settleSignals carries the met buy conditions", () => {
  const result = settle({
    kind: "conditions",
    conditions: ["near_year_high", "index_outperformance"],
    stop_line: null,
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.cards[0]?.basis).toStrictEqual({
    kind: "conditions",
    conditions: ["near_year_high", "index_outperformance"],
  });
});

test("settleSignals carries the trailing stop line for a sell", () => {
  const result = settle({
    kind: "trailing_stop",
    conditions: [],
    stop_line: { amount: "92200", currency: "KRW" },
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const basis = result.value.cards[0]?.basis;
  expect(basis?.kind).toBe("trailing-stop");
});

test("settleSignals refuses a stop basis without a line and an unknown condition", () => {
  expect(
    settle({ kind: "trailing_stop", conditions: [], stop_line: null }).kind,
  ).toBe("err");
  expect(
    settle({ kind: "conditions", conditions: ["volume"], stop_line: null })
      .kind,
  ).toBe("err");
});

test("settleSignals keeps cards without a basis as probability cards", () => {
  const result = settleSignals({
    status: "ok",
    data: wire({ cards: [card] }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.cards[0]?.basis).toBeUndefined();
});
