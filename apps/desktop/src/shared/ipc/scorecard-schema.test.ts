import { expect, test } from "vitest";
import { parsePercentDisplay, text, type PercentDisplay } from "../lib";
import type { ScorecardCombination } from "./estimate-views";
import { wire } from "./schema";
import { settleScorecard } from "./scorecard-schema";
import { responses } from "./testing/responses";

const percents = (
  values: readonly ("4.2" | "1.5" | "-0.8" | "5.6")[],
): readonly PercentDisplay[] =>
  values
    .map(parsePercentDisplay)
    .flatMap((parsed): readonly PercentDisplay[] =>
      parsed.kind === "ok" ? [parsed.value] : [],
    );

const returnNumbers = (
  card: ScorecardCombination | undefined,
): readonly PercentDisplay[] =>
  card === undefined
    ? []
    : [
        ...(card.signalReturn === undefined ? [] : [card.signalReturn]),
        ...(card.benchmarkReturn === undefined ? [] : [card.benchmarkReturn]),
        ...(card.intervalLow === undefined ? [] : [card.intervalLow]),
        ...(card.intervalHigh === undefined ? [] : [card.intervalHigh]),
      ];

test("settleScorecard reads an empty scorecard", () => {
  expect(
    settleScorecard({ status: "ok", data: wire(responses.getScorecard) }),
  ).toStrictEqual({ kind: "ok", value: { combinations: [] } });
});

test("settleScorecard labels horizons and bins from messages and drops empty bins", () => {
  const result = settleScorecard({
    status: "ok",
    data: wire({
      combinations: [
        {
          model: "claude-opus",
          horizon: "few-days",
          judged: "31",
          verdict: "ready",
          brier: "0.2100",
          comparisons: "2",
          bins: [
            {
              bin: "below-50",
              count: "0",
              mean_prediction: null,
              hit_rate: null,
            },
            {
              bin: "60-70",
              count: "12",
              mean_prediction: "0.6400",
              hit_rate: "0.5833",
            },
          ],
        },
      ],
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind === "ok") {
    const [card] = result.value.combinations;
    expect(card?.horizon).toBe(text("horizon.few-days", "ko"));
    expect(card?.bins.map((bin) => bin.label)).toStrictEqual([
      text("bin.60-70", "ko"),
    ]);
    expect(card?.brier).toBe("0.2100");
  }
  expect(
    settleScorecard({
      status: "ok",
      data: wire({ combinations: [{ model: "m", horizon: "years" }] }),
    }).kind,
  ).toBe("err");
});

test("settleScorecard parses optional return and interval percentages", () => {
  const ready = settleScorecard({
    status: "ok",
    data: wire({
      combinations: [
        {
          model: "claude-opus",
          horizon: "few-days",
          judged: "31",
          verdict: "ready",
          brier: "0.2100",
          comparisons: "2",
          signal_return: "4.2",
          benchmark_return: "1.5",
          interval_low: "-0.8",
          interval_high: "5.6",
          interval_edge: "unconfirmed",
          bins: [],
        },
      ],
    }),
  });
  expect(ready.kind).toBe("ok");
  if (ready.kind !== "ok") return;
  expect(returnNumbers(ready.value.combinations[0])).toStrictEqual(
    percents(["4.2", "1.5", "-0.8", "5.6"]),
  );
  expect(ready.value.combinations[0]?.intervalEdge).toBe("unconfirmed");
});

test("settleScorecard treats omitted returns as empty and rejects invalid percent strings", () => {
  const pending = settleScorecard({
    status: "ok",
    data: wire({
      combinations: [
        {
          model: "claude-opus",
          horizon: "few-days",
          judged: "29",
          verdict: "pending",
          brier: null,
          comparisons: "1",
          bins: [],
        },
      ],
    }),
  });
  expect(pending.kind).toBe("ok");
  if (pending.kind === "ok") {
    expect(returnNumbers(pending.value.combinations[0])).toStrictEqual([]);
    expect(pending.value.combinations[0]?.intervalEdge).toBeUndefined();
  }
  const malformed = settleScorecard({
    status: "ok",
    data: wire({
      combinations: [
        {
          model: "claude-opus",
          horizon: "few-days",
          judged: "31",
          verdict: "ready",
          brier: "0.2100",
          comparisons: "2",
          signal_return: "invalid-percent",
          bins: [],
        },
      ],
    }),
  });
  expect(malformed.kind).toBe("err");
  const malformedEdge = settleScorecard({
    status: "ok",
    data: wire({
      combinations: [
        {
          model: "claude-opus",
          horizon: "few-days",
          judged: "31",
          verdict: "ready",
          brier: "0.2100",
          comparisons: "2",
          interval_edge: "unknown",
          bins: [],
        },
      ],
    }),
  });
  expect(malformedEdge.kind).toBe("err");
});
