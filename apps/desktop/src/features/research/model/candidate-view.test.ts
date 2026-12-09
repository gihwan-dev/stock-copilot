import { expect, test } from "vitest";
import type { ResearchEntryView } from "../../../shared/ipc";
import { parseEntityId, parseFreeText } from "../../../shared/lib";
import { filterEntriesByMarket } from "./candidate-view";

test("market filtering uses the reported market before guessing orphan symbols and keeps common entries", () => {
  const body = parseFreeText("summary");
  if (body.kind === "err") return expect.unreachable();
  const entry = (
    symbol: "NVDA" | "0123A0" | "ABCDEF" | null,
  ): ResearchEntryView => {
    const code = parseEntityId(symbol);
    if (symbol !== null && code.kind === "err") return expect.unreachable();
    return {
      symbol: code.kind === "ok" ? code.value : null,
      displayName: null,
      detail: "unavailable",
      body: body.value,
    };
  };
  const common = entry(null);
  const knownKr = entry("NVDA");
  const orphanKr = entry("0123A0");
  const orphanUs = entry("ABCDEF");
  const entries = [knownKr, orphanKr, orphanUs, common];
  const symbol = knownKr.symbol;
  if (symbol === null) return expect.unreachable();
  const rows = [
    {
      symbol,
      displayName: body.value,
      role: "held",
      market: "kr",
      detail: "available",
      data: "keyMissing",
      scores: null,
    },
  ] as const;
  expect(filterEntriesByMarket(entries, rows, "all")).toBe(entries);
  expect(filterEntriesByMarket(entries, rows, "us")).toEqual([
    orphanUs,
    common,
  ]);
  expect(filterEntriesByMarket(entries, rows, "kr")).toEqual([
    knownKr,
    orphanKr,
    common,
  ]);
});
