import { expect, test } from "vitest";
import { settleHoldingStops } from "./holding-stops-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

const recorded = responses.getHoldingStops;

test("each recorded row keeps its symbol and the reading the core decided", () => {
  const result = settleHoldingStops({ status: "ok", data: wire(recorded) });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.rows.map((row) => [row.id, row.reading.kind])).toEqual([
    ["000660", "no-entry"],
    ["005930", "ready"],
  ]);
  const ready = result.value.rows[1]?.reading;
  expect(ready?.kind === "ready" ? ready.stop.standing : undefined).toBe(
    "holding",
  );
  expect(ready?.kind === "ready" ? ready.storedAt : "missing").toBe(undefined);
});

test("a row judged against the stored price carries when that price was stored", () => {
  const row = {
    ...recorded.rows[1],
    stored_price_at: "2026-12-04T15:30:00+09:00",
  };
  const result = settleHoldingStops({
    status: "ok",
    data: wire({ rows: [row] }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const reading = result.value.rows[0]?.reading;
  expect(reading?.kind === "ready" ? reading.storedAt : undefined).toBe(
    "2026-12-04T15:30:00+09:00",
  );
});

test("unavailable rows distinguish delayed lookups from permanent uncomputable holdings", () => {
  const result = settleHoldingStops({
    status: "ok",
    data: wire({
      rows: [
        {
          symbol: "000660",
          status: "unavailable",
          stop: null,
          stored_price_at: null,
          unavailable_reason: "delayed",
        },
        {
          symbol: "ANT",
          status: "unavailable",
          stop: null,
          stored_price_at: null,
          unavailable_reason: "uncomputable",
        },
      ],
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.rows.map((row) => [row.id, row.reading.kind])).toEqual([
    ["000660", "delayed"],
    ["ANT", "unavailable"],
  ]);
});

test("a status that disagrees with the stop field is refused", () => {
  const ready = recorded.rows[1];
  const line = ready.stop;
  const kinds = [
    { ...ready, stop: null },
    { symbol: "000660", status: "no-entry", stop: line },
    { symbol: "000660", status: "unavailable", stop: line },
    {
      symbol: "000660",
      status: "unavailable",
      stop: null,
      stored_price_at: null,
    },
    { ...ready, unavailable_reason: "delayed" },
    {
      symbol: "000660",
      status: "no-entry",
      stop: null,
      stored_price_at: null,
      unavailable_reason: "uncomputable",
    },
    { symbol: "000660", status: "estimated", stop: null },
    { symbol: "000660", status: "no-entry" },
    {
      symbol: "000660",
      status: "no-entry",
      stop: null,
      stored_price_at: "2026-12-04T15:30:00+09:00",
    },
    { ...ready, stored_price_at: "yesterday" },
  ].map(
    (row) =>
      settleHoldingStops({ status: "ok", data: wire({ rows: [row] }) }).kind,
  );
  expect(kinds).toEqual([
    "err",
    "err",
    "err",
    "err",
    "err",
    "err",
    "err",
    "err",
    "err",
    "err",
  ]);
});
