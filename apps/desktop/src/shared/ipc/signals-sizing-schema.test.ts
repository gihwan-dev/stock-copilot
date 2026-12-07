import { expect, test } from "vitest";
import { parseMoney, parsePercentDisplay, parseQuantity } from "../lib";
import { wire, type Wire } from "./schema";
import { settleSignals } from "./signals-schema";

const card = {
  symbol: "005930",
  name: "Samsung",
  direction: "buy",
  market: "open",
  order_switch: "on",
  price: { amount: "35000", currency: "KRW" },
  ai_probability: "62.0",
  tracked_probability: "58.5",
  threshold: "55.0",
  bin_hit_rate: null,
  bin_count: "0",
  rationale: "memory",
  counterargument: "foundry",
  sources: [],
  proposal: "p-0123abcd-1795566600000000000",
};

const sized = {
  status: "sized",
  reason: null,
  quantity: "2",
  amount: { amount: "70000", currency: "KRW" },
  amount_basis: "fixed",
  costs: { amount: "11", currency: "KRW" },
  weight_after: "70.00",
  weight_gap: null,
};

const unavailable = {
  status: "unavailable",
  reason: "price-unknown",
  quantity: null,
  amount: null,
  amount_basis: null,
  costs: null,
  weight_after: null,
  weight_gap: null,
};

const settled = (sizing: Wire): ReturnType<typeof settleSignals> =>
  settleSignals({ status: "ok", data: wire({ cards: [{ ...card, sizing }] }) });

test("a sized preview carries the quantity, amount, costs and weight the core computed", () => {
  const result = settled(wire(sized));
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const view = result.value.cards[0]?.sizing;
  expect(view?.kind).toBe("sized");
  if (view?.kind !== "sized") return;
  expect({ kind: "ok", value: view.quantity }).toStrictEqual(
    parseQuantity("2"),
  );
  expect({ kind: "ok", value: view.amount }).toStrictEqual(
    parseMoney("70000", "KRW"),
  );
  expect({ kind: "ok", value: view.costs }).toStrictEqual(
    parseMoney("11", "KRW"),
  );
  expect({ kind: "ok", value: view.weightAfter }).toStrictEqual(
    parsePercentDisplay("70.00"),
  );
  expect(view.amountBasis).toBe("fixed");
  expect(view.weightGap === undefined).toBe(true);
});

test.each([
  "insufficient-cash",
  "sell-exceeds-holding",
  "account-unreadable",
  "not-computable",
])("an empty weight keeps the reason %s the core gave", (gap) => {
  const result = settled(
    wire({
      ...sized,
      amount_basis: "estimated",
      costs: null,
      weight_after: null,
      weight_gap: gap,
    }),
  );
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const view = result.value.cards[0]?.sizing;
  expect(view?.kind).toBe("sized");
  if (view?.kind !== "sized") return;
  expect(view.costs === undefined).toBe(true);
  expect(view.weightAfter === undefined).toBe(true);
  expect(view.weightGap).toBe(gap);
  expect(view.amountBasis).toBe("estimated");
});

test.each(["no-proposal", "unreadable", "price-unknown", "not-computable"])(
  "an unavailable preview keeps the reason %s the core gave",
  (reason) => {
    const result = settled(wire({ ...unavailable, reason }));
    expect(result.kind).toBe("ok");
    if (result.kind !== "ok") return;
    expect(result.value.cards[0]?.sizing).toStrictEqual({
      kind: "unavailable",
      reason,
    });
  },
);

test.each([
  { ...unavailable, amount: sized.amount },
  { ...unavailable, reason: null },
  { ...sized, reason: "unreadable" },
  { ...sized, amount: null },
  { ...sized, quantity: null },
  { ...sized, status: "guessed" },
  { ...sized, reason: "later" },
  { ...sized, weight_gap: "account-unreadable" },
  { ...sized, weight_after: null },
  { ...sized, amount_basis: null },
  { ...sized, amount_basis: "guessed" },
  { ...unavailable, weight_gap: "not-computable" },
  { ...unavailable, amount_basis: "fixed" },
])("a preview whose status disagrees with its values is refused", (broken) => {
  expect(settled(wire(broken)).kind).toBe("err");
});
