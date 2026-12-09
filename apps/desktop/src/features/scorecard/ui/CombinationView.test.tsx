import { expect, test } from "vitest";
import {
  Badge,
  DataText,
  Inline,
  Percent,
  Stack,
  Text,
} from "../../../shared/ds";
import type { ScorecardCombination } from "../../../shared/ipc";
import {
  emptyFreeText,
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parsePercentDisplay,
  text,
  type FreeText,
  type PercentDisplay,
  type Result,
  type UiText,
} from "../../../shared/lib";
import { scorecardText } from "../messages";
import { CombinationView } from "./CombinationView";

const okValue = <T, E>(result: Result<T, E>): T =>
  result.kind === "ok" ? result.value : expect.unreachable();

const asFreeText = (value: UiText): FreeText => {
  const parsed = parseFreeText(value);
  return parsed.kind === "ok" ? parsed.value : emptyFreeText;
};

const pct = (raw: "4.2" | "1.5" | "1.2" | "-0.8" | "5.6"): PercentDisplay =>
  okValue(parsePercentDisplay(raw));

const baseCombo = (): ScorecardCombination => ({
  id: okValue(parseEntityId("claude-opus:few-days")),
  model: okValue(parseFreeText("claude-opus")),
  horizon: asFreeText(text("horizon.few-days", "ko")),
  judged: okValue(parseChartDecimal("31")),
  verdict: "ready",
  brier: okValue(parseChartDecimal("0.2100")),
  bins: [],
  signalReturn: pct("4.2"),
  benchmarkReturn: pct("1.5"),
  intervalLow: undefined,
  intervalHigh: undefined,
  intervalEdge: undefined,
  comparisons: okValue(parseChartDecimal("2")),
});

type TextNode = {
  readonly type: typeof Text;
  readonly props: { readonly children: UiText };
};
type PctNode = {
  readonly type: typeof Percent;
  readonly props: { readonly value: PercentDisplay };
};
type LineNode<T> = {
  readonly type: typeof Inline;
  readonly props: { readonly children: readonly [TextNode, T] };
};
type RangeNode = {
  readonly type: typeof Inline;
  readonly props: {
    readonly wrap: "wrap";
    readonly children: readonly [PctNode, TextNode, PctNode];
  };
};
type ReturnsNode<S, B, I> = {
  readonly type: typeof Stack;
  readonly props: {
    readonly children: readonly [LineNode<S>, LineNode<B>, LineNode<I>];
  };
};

const lineOf = <T,>(label: UiText, child: T): LineNode<T> => ({
  type: Inline,
  props: { children: [{ type: Text, props: { children: label } }, child] },
});

const notYet: TextNode = {
  type: Text,
  props: { children: scorecardText("scorecard.notYet", "ko") },
};

const pctNode = (value: PercentDisplay): PctNode => ({
  type: Percent,
  props: { value },
});

const rangeNode = (low: PercentDisplay, high: PercentDisplay): RangeNode => ({
  type: Inline,
  props: {
    wrap: "wrap",
    children: [
      pctNode(low),
      {
        type: Text,
        props: { children: scorecardText("scorecard.intervalTo", "ko") },
      },
      pctNode(high),
    ],
  },
});

const returnsOf = <S, B, I>(
  signal: S,
  bench: B,
  interval: I,
): ReturnsNode<S, B, I> => ({
  type: Stack,
  props: {
    children: [
      lineOf(scorecardText("scorecard.signalReturn", "ko"), signal),
      lineOf(scorecardText("scorecard.benchmark", "ko"), bench),
      lineOf(scorecardText("scorecard.interval", "ko"), interval),
    ],
  },
});

test("CombinationView renders 95% excess return interval, unconfirmed badge, and omits empty pending stack", () => {
  const low = pct("-0.8");
  const high = pct("5.6");
  const ready: ScorecardCombination = {
    ...baseCombo(),
    intervalLow: low,
    intervalHigh: high,
    intervalEdge: "unconfirmed",
  };
  const badge = {
    type: Badge,
    props: {
      tone: "neutral",
      children: scorecardText("scorecard.edgeUnconfirmed", "ko"),
    },
  };
  expect(CombinationView({ combination: ready })).toMatchObject({
    type: Stack,
    props: {
      children: [
        lineOf(scorecardText("scorecard.judged", "ko"), {
          type: DataText,
          props: { value: ready.judged },
        }),
        lineOf(scorecardText("scorecard.brier", "ko"), {
          type: DataText,
          props: { value: ready.brier },
        }),
        { props: { data: [] } },
        { props: { combination: ready } },
        returnsOf(pctNode(pct("4.2")), pctNode(pct("1.5")), {
          type: Inline,
          props: { wrap: "wrap", children: [rangeNode(low, high), badge] },
        }),
        lineOf(scorecardText("scorecard.comparisons", "ko"), {
          type: DataText,
          props: { value: ready.comparisons },
        }),
      ],
    },
  });
});

test("CombinationView hides unconfirmed badge when excess return interval is strictly positive", () => {
  const low = pct("1.2");
  const high = pct("5.6");
  const positive: ScorecardCombination = {
    ...baseCombo(),
    intervalLow: low,
    intervalHigh: high,
    intervalEdge: "positive",
  };
  expect(CombinationView({ combination: positive })).toMatchObject({
    type: Stack,
    props: {
      children: [
        { type: Inline },
        { type: Inline },
        { props: { data: [] } },
        { props: { combination: positive } },
        returnsOf(pctNode(pct("4.2")), pctNode(pct("1.5")), {
          type: Inline,
          props: { wrap: "wrap", children: [rangeNode(low, high)] },
        }),
        { type: Inline },
      ],
    },
  });
});

test("CombinationView renders single not-yet message without tilde and pending notice when unavailable", () => {
  const singleCluster = baseCombo();
  expect(CombinationView({ combination: singleCluster })).toMatchObject({
    type: Stack,
    props: {
      children: [
        { type: Inline },
        { type: Inline },
        { props: { data: [] } },
        { props: { combination: singleCluster } },
        returnsOf(pctNode(pct("4.2")), pctNode(pct("1.5")), notYet),
        { type: Inline },
      ],
    },
  });

  const pending: ScorecardCombination = {
    ...baseCombo(),
    judged: okValue(parseChartDecimal("29")),
    verdict: "pending",
    brier: undefined,
    signalReturn: undefined,
    benchmarkReturn: undefined,
  };
  expect(CombinationView({ combination: pending })).toMatchObject({
    type: Stack,
    props: {
      children: [
        { type: Inline },
        {
          type: Text,
          props: { children: scorecardText("scorecard.pending", "ko") },
        },
        lineOf(scorecardText("scorecard.brier", "ko"), notYet),
        { props: { data: [] } },
        { props: { combination: pending } },
        returnsOf(notYet, notYet, notYet),
        { type: Inline },
      ],
    },
  });
});
