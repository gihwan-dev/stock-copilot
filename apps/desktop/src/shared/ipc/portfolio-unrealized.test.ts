import { expect, test } from "vitest";
import { parseChartDecimal, parseMoney } from "../lib";
import { settlePortfolio } from "./portfolio-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

const recorded = responses.getPortfolio;
const gap = {
  state: "missing-fx",
  profit: null,
  purchase: null,
  basis: null,
};

test("carries total and per-currency unrealized profit from the recorded response", () => {
  const result = settlePortfolio({ status: "ok", data: wire(recorded) });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const total = result.value.unrealized;
  expect(total?.state).toBe("ready");
  if (total?.state !== "ready") return;
  expect({ kind: "ok", value: total.purchase }).toStrictEqual(
    parseMoney("6500000", "KRW"),
  );
  expect(total.basis).toBe("exact");
  expect(result.value.currencies[0]?.profit?.state).toBe("ready");
  expect(result.value.holdingsWithoutCost).toBeUndefined();
});

test("names a missing rate and counts holdings without a purchase price", () => {
  const result = settlePortfolio({
    status: "ok",
    data: wire({ ...recorded, unrealized: gap, holdings_without_cost: "2" }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.unrealized).toStrictEqual({ state: "missing-fx" });
  expect({
    kind: "ok",
    value: result.value.holdingsWithoutCost,
  }).toStrictEqual(parseChartDecimal("2"));
});

test.each([
  { ...recorded, unrealized: { ...gap, state: "ready" } },
  { ...recorded, unrealized: { ...gap, profit: recorded.today } },
  { ...recorded, holdings_without_cost: "0" },
  { ...recorded, holdings_without_cost: "-1" },
])("rejects an inconsistent unrealized shape", (data) => {
  expect(settlePortfolio({ status: "ok", data: wire(data) }).kind).toBe("err");
});

test("older responses without unrealized fields still parse", () => {
  const { unrealized, holdings_without_cost, ...older } = recorded;
  expect(unrealized.state).toBe("ready");
  expect(holdings_without_cost).toBeNull();
  const result = settlePortfolio({ status: "ok", data: wire(older) });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.unrealized).toBeUndefined();
});
