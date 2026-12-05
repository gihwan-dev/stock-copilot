import { expect, test } from "vitest";
import { settleBriefings } from "./briefing-schema";
import type { BriefingOutcome } from "./estimate-views";
import { wire, type Wire } from "./schema";
import { responses } from "./testing/responses";

const recorded = responses.getBriefings.latest;

const known = { state: "known", percent: "-1.20", direction: "down" };

const entry = {
  symbol: "005930",
  name: "Samsung",
  importance: "warning",
  reason: "large-contribution",
  change: known,
  contribution: { state: "known", percent: "-0.60", direction: "down" },
  weight: { state: "no-exchange-rate", percent: "", direction: "flat" },
  summary: "fell on the offering",
  market: "kr",
  coverage: "collected",
  evidence_count: "2",
  causes: [
    {
      kind: "disclosure",
      certainty: "confirmed",
      text: "offering decided",
      cites: ["1"],
    },
    { kind: "news", certainty: "candidate", text: "weak demand", cites: ["2"] },
  ],
  conflicts: [{ first: "1", second: "2" }],
};

const digest = {
  warning_count: "1",
  caution_count: "0",
  reference_count: "0",
  total: {
    state: "known",
    amount: { amount: "-2200", currency: "KRW" },
    direction: "down",
  },
  total_scope: "whole",
  entries: [entry],
  market: [{ text: "index fell", cites: [] }],
  market_figures: { state: "listed", lines: ["index 2650.30"] },
  account: "sync-failed",
};

const settle = (latest: Wire): ReturnType<typeof settleBriefings> =>
  settleBriefings({
    status: "ok",
    data: wire({ ...responses.getBriefings, latest }),
  });

const outcomeOf = (value: Wire): BriefingOutcome => {
  const result = settle(wire({ ...recorded, body: "", digest: value }));
  if (result.kind === "err") return expect.unreachable();
  return result.value.latest?.outcome ?? expect.unreachable();
};

test("a briefing with a digest becomes a per-instrument outcome with code figures", () => {
  const outcome = outcomeOf(wire(digest));
  if (outcome.kind !== "digest") return expect.unreachable();
  const first = outcome.digest.entries[0];
  expect(first).toMatchObject({
    symbol: "005930",
    importance: "warning",
    reason: "large-contribution",
    change: { kind: "known", direction: "down" },
    weight: { kind: "missing", gap: "no-exchange-rate" },
    market: "kr",
    coverage: "collected",
    evidenceCount: "2",
    conflicts: [{ first: "1", second: "2" }],
  });
  expect(first?.causes.map((cause) => [cause.kind, cause.certainty])).toEqual([
    ["disclosure", "confirmed"],
    ["news", "candidate"],
  ]);
  expect(outcome.digest.total).toMatchObject({
    kind: "known",
    direction: "down",
  });
  expect(outcome.digest.warningCount).toBe("1");
  expect(outcome.digest.account).toBe("sync-failed");
  expect(outcome.sources).toHaveLength(recorded.sources.length);
});

test("market figures and the total scope keep their state", () => {
  const listed = outcomeOf(wire(digest));
  if (listed.kind !== "digest") return expect.unreachable();
  expect(listed.digest.totalScope).toBe("whole");
  expect(listed.digest.marketFigures).toStrictEqual({
    kind: "listed",
    lines: ["index 2650.30"],
  });
  const missing = outcomeOf(
    wire({
      ...digest,
      total_scope: "partial",
      market_figures: { state: "unavailable", lines: [] },
    }),
  );
  if (missing.kind !== "digest") return expect.unreachable();
  expect(missing.digest.totalScope).toBe("partial");
  expect(missing.digest.marketFigures).toStrictEqual({ kind: "unavailable" });
  const left = outcomeOf(
    wire({ ...digest, market_figures: { state: "not-included", lines: [] } }),
  );
  if (left.kind !== "digest") return expect.unreachable();
  expect(left.digest.marketFigures).toStrictEqual({ kind: "not-included" });
});

test("a missing total keeps its reason instead of a number", () => {
  const outcome = outcomeOf(
    wire({
      ...digest,
      total: { state: "no-daily-change", amount: null, direction: "flat" },
    }),
  );
  if (outcome.kind !== "digest") return expect.unreachable();
  expect(outcome.digest.total).toStrictEqual({
    kind: "missing",
    gap: "no-daily-change",
  });
});

test.each(["stale-account", "market-closed", "session-unknown"])(
  "a figure withheld for %s keeps that reason",
  (gap) => {
    const outcome = outcomeOf(
      wire({
        ...digest,
        entries: [
          {
            ...entry,
            market: "us",
            coverage: "skipped",
            change: { state: gap, percent: "", direction: "flat" },
          },
        ],
      }),
    );
    if (outcome.kind !== "digest") return expect.unreachable();
    expect(outcome.digest.entries[0]).toMatchObject({
      market: "us",
      coverage: "skipped",
      change: { kind: "missing", gap },
    });
  },
);

test("a stored narrative briefing without a digest keeps the old reader outcome", () => {
  const result = settle(wire(recorded));
  if (result.kind === "err") return expect.unreachable();
  expect(result.value.latest?.outcome.kind).toBe("completed");
  const withNull = settle(wire({ ...recorded, digest: null }));
  if (withNull.kind === "err") return expect.unreachable();
  expect(withNull.value.latest?.outcome.kind).toBe("completed");
});

test.each([
  ["an importance outside the set", { ...entry, importance: "critical" }],
  ["a reason outside the set", { ...entry, reason: "ai-says-so" }],
  [
    "a cause kind outside the set",
    { ...entry, causes: [{ ...entry.causes[0], kind: "rumor" }] },
  ],
  [
    "a known figure without digits",
    { ...entry, change: { ...known, percent: "lots" } },
  ],
  ["an extra field", { ...entry, score: "9" }],
  ["a market outside the set", { ...entry, market: "jp" }],
  ["a coverage outside the set", { ...entry, coverage: "partial" }],
])("%s is rejected at the boundary", (name, broken) => {
  const result = settle(
    wire({ ...recorded, digest: { ...digest, entries: [broken] } }),
  );
  expect(result.kind, name).toBe("err");
});

test.each([
  ["a figure state outside the set", { change: { ...known, state: "guess" } }],
  [
    "a missing figure with a reason outside the set",
    { change: { state: "ai-could-not", percent: "", direction: "flat" } },
  ],
])("%s is rejected at the boundary", (name, broken) => {
  const result = settle(
    wire({
      ...recorded,
      digest: { ...digest, entries: [{ ...entry, ...broken }] },
    }),
  );
  expect(result.kind, name).toBe("err");
});

test.each([
  ["an extra field on the digest", { ...digest, verdict: "buy" }],
  [
    "a known total without an amount",
    { ...digest, total: { state: "known", amount: null, direction: "down" } },
  ],
  [
    "a total reason outside the set",
    { ...digest, total: { state: "unsure", amount: null, direction: "flat" } },
  ],
  ["a total scope outside the set", { ...digest, total_scope: "most" }],
  ["an account state outside the set", { ...digest, account: "frozen" }],
  [
    "a market figure state outside the set",
    { ...digest, market_figures: { state: "guessed", lines: [] } },
  ],
  [
    "an extra field on a market note",
    { ...digest, market: [{ text: "index fell", cites: [], weight: "1" }] },
  ],
])("%s is rejected at the boundary", (name, broken) => {
  const result = settle(wire({ ...recorded, digest: broken }));
  expect(result.kind, name).toBe("err");
});

test("one broken past digest fails the whole list instead of dropping that briefing", () => {
  const result = settleBriefings({
    status: "ok",
    data: wire({
      ...responses.getBriefings,
      latest: { ...recorded, body: "", digest },
      past: [
        { ...recorded, body: "", digest: { ...digest, total_scope: "most" } },
      ],
    }),
  });
  expect(result.kind).toBe("err");
});

test("the format failure is a known failure reason", () => {
  const result = settle(
    wire({ ...recorded, status: "failed", failure: "format", sources: [] }),
  );
  if (result.kind === "err") return expect.unreachable();
  expect(result.value.latest?.outcome).toStrictEqual({
    kind: "failed",
    reason: "format",
  });
});
