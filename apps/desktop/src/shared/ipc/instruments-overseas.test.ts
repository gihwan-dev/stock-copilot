import { expect, test } from "vitest";
import { parseCoreTicker, parseTicker } from "../lib";
import { settleInstruments } from "./instruments-schema";
import { wire } from "./schema";

test("settleInstruments keeps the list when it holds overseas tickers", () => {
  const result = settleInstruments({
    status: "ok",
    data: wire({
      rows: [
        { symbol: "005930", name: "Samsung", origin: "holding", today: null },
        { symbol: "AAPL", name: "Apple", origin: "holding", today: null },
        {
          symbol: "BRK.B",
          name: "Berkshire",
          origin: "watchlist",
          today: null,
        },
      ],
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.rows.map((row) => row.ticker)).toStrictEqual([
    "005930",
    "AAPL",
    "BRK.B",
  ]);
});

test("parseCoreTicker follows the core symbol rule while input stays six characters", () => {
  expect(
    ["005930", "AAPL", "QQQ", "BRK.B", "BF-B", "a".repeat(32)].map(
      (value) => parseCoreTicker(value).kind,
    ),
  ).toStrictEqual(Array.from({ length: 6 }, () => "ok"));
  expect(
    ["", ".A", "-A", "A B", "A_B", "Ａ", "a".repeat(33)].map(
      (value) => parseCoreTicker(value).kind,
    ),
  ).toStrictEqual(Array.from({ length: 7 }, () => "err"));
  expect(parseTicker("AAPL").kind).toBe("err");
});
