import { expect, test, vi } from "vitest";
import type { BriefingSummary } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  parseTimestamp,
  type EntityId,
  type ExternalUrl,
  type FreeText,
} from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingDigest, BriefingEntryView } from "../model/digest";
import type { BriefingRun } from "../model/runs";
import { Details } from "./BriefingDetails";
import { Digest, DigestGlance } from "./BriefingDigest";
import { MarketFigures } from "./BriefingMarket";
import { Body } from "./BriefingReader";
import { RunControl } from "./BriefingRun";

const id = (raw: "000660" | "005930" | "b"): EntityId => {
  const parsed = parseEntityId(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const words = (
  raw: "summary" | "market" | "1" | "Samsung" | "Hynix",
): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const entry = (
  importance: BriefingEntryView["importance"],
): BriefingEntryView => ({
  symbol: id("000660"),
  name: words("summary"),
  importance,
  reason: "routine",
  change: { kind: "missing", gap: "no-daily-change" },
  contribution: { kind: "missing", gap: "no-daily-change" },
  weight: { kind: "missing", gap: "no-exchange-rate" },
  summary: words("summary"),
  market: "kr",
  coverage: "collected",
  evidenceCount: words("1"),
  causes: [],
  conflicts: [],
});

const digest = (): BriefingDigest => ({
  warningCount: words("1"),
  cautionCount: words("1"),
  referenceCount: words("1"),
  total: { kind: "missing", gap: "no-daily-change" },
  totalScope: "whole",
  entries: [entry("reference")],
  market: [{ text: words("market"), cites: [] }],
  marketFigures: { kind: "listed", lines: [words("market")] },
  account: "ready",
});

const briefing = (): BriefingSummary => {
  const at = parseTimestamp("2026-12-02T16:00:00+09:00");
  if (at.kind === "err") return expect.unreachable();
  return {
    id: id("b"),
    kind: "closing-review",
    finishedAt: at.value,
    outcome: { kind: "digest", digest: digest(), sources: [] },
  };
};

const run = (manualRun: "available" | "unavailable"): BriefingRun => ({
  state: { phase: "idle", manualRun },
  onRun: (): void => undefined,
  onCancel: (): void => undefined,
});

const openSource = vi.fn<(url: ExternalUrl) => void>();

test("opened details offer the update button when the briefing can be run by hand", () => {
  const details = Details({
    entry: entry("reference"),
    sources: [],
    open: {
      source: openSource,
      instrument: vi.fn<(symbol: EntityId) => void>(),
    },
    run: run("available"),
  });
  expect(details.props).toHaveProperty("children.2.key", "actions");
  expect(details.props).toHaveProperty(
    "children.2.props.children.1.type",
    RunControl,
  );
  const alone = Details({
    entry: entry("reference"),
    sources: [],
    open: { source: openSource, instrument: undefined },
    run: run("available"),
  });
  expect(alone.props).toHaveProperty(
    "children.2.props.children.0.type",
    RunControl,
  );
  const hidden = Details({
    entry: entry("reference"),
    sources: [],
    open: { source: openSource, instrument: undefined },
    run: run("unavailable"),
  });
  expect(hidden.props).toHaveProperty("children.length", 2);
});

test("the list hands the run to every row and to nothing on the home card", () => {
  const offered = run("available");
  const list = Digest({
    digest: digest(),
    sources: [],
    open: { source: openSource, instrument: undefined },
    run: offered,
  });
  expect(list.props).toHaveProperty(
    "children.1.props.children.1.props.children.props.run",
    offered,
  );
  const full = Body({
    briefing: briefing(),
    onOpenSource: openSource,
    presentation: "full",
    run: offered,
  });
  expect(full.props).toHaveProperty("run", offered);
});

test("market figures the code made are listed, and missing ones say so with the reason", () => {
  const listed = MarketFigures({
    figures: { kind: "listed", lines: [words("market")] },
  });
  expect(listed?.props).toHaveProperty("children.length", 1);
  expect(listed?.props).toHaveProperty(
    "children.0.props.value",
    words("market"),
  );
  const missing = MarketFigures({ figures: { kind: "unavailable" } });
  expect(missing?.props).toHaveProperty(
    "children.0.props.children",
    briefingText("noFigure", "ko"),
  );
  expect(missing?.props).toHaveProperty(
    "children.1.props.children",
    briefingText("marketFiguresMissing", "ko"),
  );
  expect(MarketFigures({ figures: { kind: "not-included" } })).toBeNull();
});

test("the market section stays for missing figures and goes away when nothing applies", () => {
  const open = { source: openSource, instrument: undefined };
  const missing = Digest({
    digest: { ...digest(), market: [], marketFigures: { kind: "unavailable" } },
    sources: [],
    open,
  });
  expect(missing.props).toHaveProperty("children.2.key", "market");
  const none = Digest({
    digest: {
      ...digest(),
      market: [],
      marketFigures: { kind: "not-included" },
    },
    sources: [],
    open,
  });
  expect(none.props).toHaveProperty("children.length", 3);
  expect(none.props).toHaveProperty("children.2.key", "notice");
});

test("each expand button carries its instrument name so the buttons differ", () => {
  const list = Digest({
    digest: {
      ...digest(),
      entries: [
        { ...entry("warning"), symbol: id("005930"), name: words("Samsung") },
        { ...entry("reference"), name: words("Hynix") },
      ],
    },
    sources: [],
    open: {
      source: vi.fn<(url: ExternalUrl) => void>(),
      instrument: undefined,
    },
  });
  const title = briefingText("details", "ko");
  expect(list.props).toHaveProperty(
    "children.1.props.children.1.props",
    expect.objectContaining({ title, detail: words("Samsung") }),
  );
  expect(list.props).toHaveProperty(
    "children.2.props.children.1.props",
    expect.objectContaining({ title, detail: words("Hynix") }),
  );
});

test("an account that is not ready is explained under the tally on both screens", () => {
  (
    ["not-connected", "not-received", "sync-failed", "access-blocked"] as const
  ).forEach((account) => {
    const given = { ...digest(), account };
    const text = briefingText(`account.${account}`, "ko");
    const list = Digest({
      digest: given,
      sources: [],
      open: {
        source: vi.fn<(url: ExternalUrl) => void>(),
        instrument: undefined,
      },
    });
    expect(list.props).toHaveProperty("children.1.key", "account");
    expect(list.props).toHaveProperty("children.1.props.children", text);
    const glance = DigestGlance({ digest: given });
    expect(glance.props).toHaveProperty("children.1.key", "account");
    expect(glance.props).toHaveProperty("children.1.props.children", text);
  });
});

test("a ready account adds no line", () => {
  const glance = DigestGlance({ digest: digest() });
  expect(glance.props).toHaveProperty("children.length", 1);
});
