import { expect, test } from "vitest";
import { settleInstrumentDetail } from "./instruments-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

const recorded = responses.getInstrumentDetail;
const line = { amount: "64000", currency: "KRW" };

test("a held instrument carries its trailing stop line and the gap to the price", () => {
  const result = settleInstrumentDetail({
    status: "ok",
    data: wire({
      ...recorded,
      holding: {
        ...recorded.holding,
        stop: { line, gap_rate: "-5.00", standing: "breached" },
      },
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const stop = result.value.holding?.stop;
  expect(stop?.standing).toBe("breached");
  expect(stop === undefined).toBe(false);
});

test("a missing stop line stays empty", () => {
  const result = settleInstrumentDetail({ status: "ok", data: wire(recorded) });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.holding === undefined).toBe(false);
  expect(result.value.holding?.stop).toBeUndefined();
});

test("an unknown standing, malformed line or missing stop field is refused", () => {
  const kinds = [
    {
      ...recorded.holding,
      stop: { line, gap_rate: "1", standing: "above" },
    },
    {
      ...recorded.holding,
      stop: {
        line: { amount: "1,000", currency: "KRW" },
        gap_rate: "1",
        standing: "holding",
      },
    },
    {
      quantity: recorded.holding.quantity,
      value: recorded.holding.value,
      profit: recorded.holding.profit,
      profit_rate: recorded.holding.profit_rate,
    },
  ].map(
    (holding) =>
      settleInstrumentDetail({
        status: "ok",
        data: wire({ ...recorded, holding }),
      }).kind,
  );
  expect(kinds).toStrictEqual(["err", "err", "err"]);
});
