import { expect, test } from "vitest";
import { wire } from "./schema";
import { settleSignals } from "./signals-schema";

const card = {
  symbol: "005930",
  name: "Samsung",
  direction: "buy",
  market: "open",
  order_switch: "on",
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

test("settleSignals carries the shown occurrence snapshot", () => {
  const result = settleSignals({
    status: "ok",
    data: wire({ cards: [{ ...card, snapshot: "snap-1" }] }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.cards[0]?.snapshot).toBe("snap-1");
});

test("settleSignals leaves the snapshot out when the card has none and refuses an empty one", () => {
  const plain = settleSignals({ status: "ok", data: wire({ cards: [card] }) });
  expect(plain.kind).toBe("ok");
  if (plain.kind === "ok") {
    expect("snapshot" in (plain.value.cards[0] ?? {})).toBe(false);
  }
  expect(
    settleSignals({
      status: "ok",
      data: wire({ cards: [{ ...card, snapshot: "" }] }),
    }).kind,
  ).toBe("err");
});
