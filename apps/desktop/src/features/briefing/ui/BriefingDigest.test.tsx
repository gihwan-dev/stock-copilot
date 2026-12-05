import { expect, test, vi } from "vitest";
import { Disclosure, Text } from "../../../shared/ds";
import type { BriefingSummary } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  parsePercentDisplay,
  parseTimestamp,
  type EntityId,
  type ExternalUrl,
  type FreeText,
} from "../../../shared/lib";
import { briefingText } from "../messages";
import type {
  BriefingDigest,
  BriefingEntryView,
  BriefingFigure,
  BriefingImportance,
} from "../model/digest";
import { Details } from "./BriefingDetails";
import { Digest, DigestGlance, DigestHeader } from "./BriefingDigest";
import { Figure } from "./BriefingFigure";
import { Body } from "./BriefingReader";

const id = (raw: "005930" | "000660" | "AAPL" | "1" | "2" | "b"): EntityId => {
  const parsed = parseEntityId(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const words = (
  raw: "summary" | "filing" | "article" | "market" | "1" | "2",
): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const known = (): BriefingFigure => {
  const parsed = parsePercentDisplay("-1.20");
  return parsed.kind === "ok"
    ? { kind: "known", percent: parsed.value, direction: "down" }
    : expect.unreachable();
};

const entry = (
  symbol: "005930" | "000660" | "AAPL",
  importance: BriefingImportance,
): BriefingEntryView => ({
  symbol: id(symbol),
  name: words("summary"),
  importance,
  reason: importance === "reference" ? "routine" : "large-contribution",
  change: known(),
  contribution: known(),
  weight: { kind: "missing", gap: "no-exchange-rate" },
  summary: words("summary"),
  market: symbol === "AAPL" ? "us" : "kr",
  coverage: symbol === "AAPL" ? "skipped" : "collected",
  evidenceCount: words("2"),
  causes:
    importance === "warning"
      ? [
          {
            kind: "disclosure",
            certainty: "confirmed",
            text: words("filing"),
            cites: [id("1")],
          },
          {
            kind: "news",
            certainty: "candidate",
            text: words("article"),
            cites: [id("2")],
          },
        ]
      : [],
  conflicts:
    importance === "warning" ? [{ first: id("1"), second: id("2") }] : [],
});

const digest = (): BriefingDigest => ({
  warningCount: words("1"),
  cautionCount: words("1"),
  referenceCount: words("1"),
  total: { kind: "missing", gap: "no-daily-change" },
  totalScope: "whole",
  entries: [
    entry("005930", "warning"),
    entry("000660", "caution"),
    entry("AAPL", "reference"),
  ],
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

const openSource = vi.fn<(url: ExternalUrl) => void>();

test("a digest briefing is drawn as the per-instrument list, not as markdown", () => {
  const full = Body({
    briefing: briefing(),
    onOpenSource: openSource,
    presentation: "full",
  });
  expect(full.type).toBe(Digest);
  const glance = Body({
    briefing: briefing(),
    onOpenSource: openSource,
    presentation: "dashboard",
  });
  expect(glance.type).toBe(DigestGlance);
});

test("the list keeps the core order and ends with the market section and the notice", () => {
  const list = Digest({
    digest: digest(),
    sources: [],
    open: { source: openSource, instrument: undefined },
  });
  expect(list.props).toHaveProperty("children.length", 6);
  expect(list.props).toHaveProperty("children.0.key", "header");
  expect(list.props).toHaveProperty("children.1.key", "005930");
  expect(list.props).toHaveProperty("children.2.key", "000660");
  expect(list.props).toHaveProperty("children.3.key", "AAPL");
  expect(list.props).toHaveProperty("children.4.key", "market");
  expect(list.props).toHaveProperty("children.5.key", "notice");
});

test("every instrument row starts collapsed", () => {
  const list = Digest({
    digest: digest(),
    sources: [],
    open: { source: openSource, instrument: undefined },
  });
  const row = "children.1.props.children.1";
  expect(list.props).toHaveProperty(`${row}.type`, Disclosure);
  expect(list.props).not.toHaveProperty(`${row}.props.defaultOpen`);
  expect(list.props).not.toHaveProperty(`${row}.props.open`);
  expect(list.props).toHaveProperty(
    "children.3.props.children.1.type",
    Disclosure,
  );
});

test("the home card lists only warning and caution rows under the tally", () => {
  const glance = DigestGlance({ digest: digest() });
  expect(glance.props).toHaveProperty("children.length", 3);
  expect(glance.props).toHaveProperty("children.1.key", "005930");
  expect(glance.props).toHaveProperty("children.2.key", "000660");
});

test("details split confirmed and candidate causes and show the conflict box", () => {
  const details = Details({
    entry: entry("005930", "warning"),
    sources: [],
    open: {
      source: openSource,
      instrument: vi.fn<(symbol: EntityId) => void>(),
    },
  });
  expect(details.props).toHaveProperty("children.length", 5);
  expect(details.props).toHaveProperty("children.1.key", "confirmed");
  expect(details.props).toHaveProperty("children.1.props.causes.length", 1);
  expect(details.props).toHaveProperty("children.2.key", "candidate");
  expect(details.props).toHaveProperty("children.3.key", "conflicts");
  expect(details.props).toHaveProperty("children.4.key", "actions");
  expect(details.props).toHaveProperty("children.4.props.children.length", 1);
  expect(details.props).toHaveProperty(
    "children.4.props.children.0.key",
    "instrument",
  );
});

test("a partial total is marked next to the total", () => {
  const whole = DigestHeader({ digest: digest() });
  expect(whole.props).toHaveProperty("children.3.props.children.length", 3);
  const partial = DigestHeader({
    digest: { ...digest(), totalScope: "partial" },
  });
  expect(partial.props).toHaveProperty(
    "children.3.props.children.3.key",
    "partial",
  );
  expect(partial.props).toHaveProperty(
    "children.3.props.children.3.props.children",
    briefingText("partialTotal", "ko"),
  );
});

test("an instrument without causes says so and has no move button without a handler", () => {
  const plain = Details({
    entry: entry("000660", "reference"),
    sources: [],
    open: { source: openSource, instrument: undefined },
  });
  expect(plain.props).toHaveProperty("children.length", 2);
  expect(plain.props).toHaveProperty(
    "children.1.props.children",
    briefingText("noCauses", "ko"),
  );
});

test("an instrument left out of evidence collection says that instead of blaming the AI", () => {
  const skipped = Details({
    entry: entry("AAPL", "reference"),
    sources: [],
    open: { source: openSource, instrument: undefined },
  });
  expect(skipped.props).toHaveProperty(
    "children.1.props.children",
    briefingText("evidenceSkipped", "ko"),
  );
});

test("a figure the code could not compute says so with its reason", () => {
  const figure = Figure({
    field: "weight",
    figure: { kind: "missing", gap: "no-exchange-rate" },
    signed: "plain",
  });
  expect(figure.props).toHaveProperty("children.1.type", Text);
  expect(figure.props).toHaveProperty(
    "children.1.props.children",
    briefingText("noFigure", "ko"),
  );
  expect(figure.props).toHaveProperty(
    "children.2.props.children",
    briefingText("no-exchange-rate", "ko"),
  );
});
