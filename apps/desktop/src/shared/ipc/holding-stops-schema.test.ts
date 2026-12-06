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
});

test("a status that disagrees with the stop field is refused", () => {
  const ready = recorded.rows[1];
  const line = ready.stop;
  const kinds = [
    { ...ready, stop: null },
    { symbol: "000660", status: "no-entry", stop: line },
    { symbol: "000660", status: "unavailable", stop: line },
    { symbol: "000660", status: "estimated", stop: null },
    { symbol: "000660", status: "no-entry" },
  ].map(
    (row) =>
      settleHoldingStops({ status: "ok", data: wire({ rows: [row] }) }).kind,
  );
  expect(kinds).toEqual(["err", "err", "err", "err", "err"]);
});
