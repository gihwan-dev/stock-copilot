import { expect, test } from "vitest";
import { DataText, Stack, Text } from "../../../shared/ds";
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

const percent = (raw: "4.2" | "1.5" | "-0.8" | "5.6"): PercentDisplay =>
  okValue(parsePercentDisplay(raw));

const combination = (
  returns: { readonly kind: "ready" } | { readonly kind: "pending" },
): ScorecardCombination => ({
  id: okValue(parseEntityId("claude-opus:few-days")),
  model: okValue(parseFreeText("claude-opus")),
  horizon: asFreeText(text("horizon.few-days", "ko")),
  judged: okValue(parseChartDecimal(returns.kind === "ready" ? "31" : "29")),
  verdict: returns.kind,
  brier:
    returns.kind === "ready" ? okValue(parseChartDecimal("0.2100")) : undefined,
  bins: [],
  signalReturn: returns.kind === "ready" ? percent("4.2") : undefined,
  benchmarkReturn: returns.kind === "ready" ? percent("1.5") : undefined,
  intervalLow: returns.kind === "ready" ? percent("-0.8") : undefined,
  intervalHigh: returns.kind === "ready" ? percent("5.6") : undefined,
  comparisons: okValue(parseChartDecimal("2")),
});

test("CombinationView passes all four ready return percentages to Returns and hides pending notice", () => {
  const ready = combination({ kind: "ready" });
  expect(CombinationView({ combination: ready })).toMatchObject({
    type: Stack,
    props: {
      children: [
        {
          props: {
            label: scorecardText("scorecard.judged", "ko"),
            children: { type: DataText, props: { value: ready.judged } },
          },
        },
        { type: Stack, props: { children: [] } },
        {
          props: {
            label: scorecardText("scorecard.brier", "ko"),
            children: { type: DataText, props: { value: ready.brier } },
          },
        },
        { props: { data: [] } },
        { props: { combination: ready } },
        { props: { combination: ready } },
        {
          props: {
            label: scorecardText("scorecard.comparisons", "ko"),
            children: { type: DataText, props: { value: ready.comparisons } },
          },
        },
      ],
    },
  });
});

test("CombinationView shows pending notice and not-yet brier when return fields are absent", () => {
  const pending = combination({ kind: "pending" });
  expect(CombinationView({ combination: pending })).toMatchObject({
    type: Stack,
    props: {
      children: [
        { props: { label: scorecardText("scorecard.judged", "ko") } },
        {
          type: Text,
          props: { children: scorecardText("scorecard.pending", "ko") },
        },
        {
          props: {
            label: scorecardText("scorecard.brier", "ko"),
            children: {
              type: Text,
              props: { children: scorecardText("scorecard.notYet", "ko") },
            },
          },
        },
        { props: { data: [] } },
        { props: { combination: pending } },
        { props: { combination: pending } },
        { props: { label: scorecardText("scorecard.comparisons", "ko") } },
      ],
    },
  });
});
