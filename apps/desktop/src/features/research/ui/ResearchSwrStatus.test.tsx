import { expect, test } from "vitest";
import { Badge, Text } from "../../../shared/ds";
import type {
  QuantComparisonRowView,
  ResearchEntryView,
  ResearchLayerCardView,
  ResearchSection,
} from "../../../shared/ipc";
import {
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
} from "../../../shared/lib";
import { researchText } from "../messages";
import { ResearchStatusLine } from "./ResearchStatusLine";

const sampleEntry = (): ResearchEntryView => {
  const body = parseFreeText("preserved summary body");
  if (body.kind !== "ok") return expect.unreachable();
  return {
    symbol: null,
    displayName: null,
    body: body.value,
    detail: "unavailable",
  };
};

const sampleRow = (): QuantComparisonRowView => {
  const symbol = parseEntityId("005930");
  const name = parseFreeText("Samsung");
  if (symbol.kind !== "ok" || name.kind !== "ok") return expect.unreachable();
  return {
    symbol: symbol.value,
    displayName: name.value,
    market: "kr",
    role: "held",
    detail: "available",
    data: "keyMissing",
    scores: null,
  };
};

const sampleLayerCard = (): ResearchLayerCardView => {
  const count = parseChartDecimal("1");
  if (count.kind !== "ok") return expect.unreachable();
  return {
    status: "noDisclosure",
    heldCount: count.value,
    factors: [],
    metrics: [],
  };
};

const emptyRefreshing = (): ResearchSection => ({
  status: "refreshing",
  asOf: null,
  entries: [],
  sources: [],
  notices: [],
});

test("ResearchStatusLine shows a calm badge while refreshing with preserved content", () => {
  const withEntry: ResearchSection = {
    ...emptyRefreshing(),
    entries: [sampleEntry()],
  };
  const withRows: ResearchSection = {
    ...emptyRefreshing(),
    comparisonRows: [sampleRow()],
  };
  const withLayer: ResearchSection = {
    ...emptyRefreshing(),
    layerCards: [sampleLayerCard()],
  };

  [withEntry, withRows, withLayer].forEach((report) => {
    expect(ResearchStatusLine({ report })).toMatchObject({
      type: Badge,
      props: { tone: "neutral", children: researchText.refreshingBadge },
    });
  });

  expect(ResearchStatusLine({ report: emptyRefreshing() })).toMatchObject({
    type: Text,
    props: { tone: "ink-muted", children: researchText.refreshing },
  });
});
