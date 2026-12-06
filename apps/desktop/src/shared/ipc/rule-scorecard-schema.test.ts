import { expect, test } from "vitest";
import { parsePercentDisplay, type PercentDisplay } from "../lib";
import { wire } from "./schema";
import { settleRuleScorecard } from "./rule-scorecard-schema";
import type { RuleSummaryView } from "./rule-views";
import { responses } from "./testing/responses";

const tooFew = {
  readiness: "too-few",
  stock: null,
  benchmark: null,
  excess: null,
  mae: null,
  interval: null,
} as const;

const readyWithoutNumbers = { ...tooFew, readiness: "ready" } as const;

const ready = {
  readiness: "ready",
  stock: "2.4",
  benchmark: "0.8",
  excess: "1.6",
  mae: "3.0",
  interval: { low: "-0.4", high: "3.9" },
} as const;

const empty = {
  status: "empty",
  version: "current-only",
  older: "0",
  minimum: "20",
  rules: [],
} as const;

type Summary = typeof tooFew | typeof readyWithoutNumbers | typeof ready;

const settleView = (
  summary: Summary,
  horizon: "60" | "10",
): ReturnType<typeof settleRuleScorecard> =>
  settleRuleScorecard({
    status: "ok",
    data: wire({
      ...empty,
      status: "ready",
      rules: [
        {
          direction: "sell",
          signals: "31",
          horizons: [
            {
              horizon,
              resolved: "25",
              pending: "4",
              unavailable: "2",
              summary,
              responses: [{ group: "skipped", resolved: "3", summary: tooFew }],
            },
          ],
        },
      ],
    }),
  });

const percents = (
  values: readonly (
    | "2.0"
    | "0.5"
    | "1.5"
    | "3.1"
    | "2.4"
    | "0.8"
    | "1.6"
    | "3.0"
    | "-0.4"
    | "3.9"
  )[],
): readonly PercentDisplay[] =>
  values
    .map(parsePercentDisplay)
    .flatMap((parsed): readonly PercentDisplay[] =>
      parsed.kind === "ok" ? [parsed.value] : [],
    );

const numbers = (
  summary: RuleSummaryView | undefined,
): readonly PercentDisplay[] =>
  summary?.readiness === "ready"
    ? [
        summary.stock,
        summary.benchmark,
        summary.excess,
        summary.mae,
        ...(summary.interval === undefined
          ? []
          : [summary.interval.low, summary.interval.high]),
      ]
    : [];

test("settleRuleScorecard reads the recorded scorecard response", () => {
  const result = settleRuleScorecard({
    status: "ok",
    data: wire(responses.getRuleSignalScorecard),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.version).toBe("older-excluded");
  expect(result.value.rules.map((rule) => rule.direction)).toStrictEqual([
    "buy",
    "sell",
  ]);
  const five = result.value.rules[0]?.horizons[0];
  expect(numbers(five?.summary)).toStrictEqual(
    percents(["2.0", "0.5", "1.5", "3.1"]),
  );
  expect(
    five?.summary.readiness === "ready" ? five.summary.interval : "too-few",
  ).toBeUndefined();
  expect(five?.responses.map((group) => group.summary.readiness)).toStrictEqual(
    ["too-few", "too-few", "too-few"],
  );
});

test("settleRuleScorecard keeps the interval and gives each row a distinct id", () => {
  const result = settleView(ready, "60");
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  const horizon = result.value.rules[0]?.horizons[0];
  expect(numbers(horizon?.summary)).toStrictEqual(
    percents(["2.4", "0.8", "1.6", "3.0", "-0.4", "3.9"]),
  );
  expect([
    result.value.rules[0]?.id,
    horizon?.id,
    horizon?.responses[0]?.id,
  ]).toStrictEqual(["sell", "sell:60", "sell:60:skipped"]);
});

test("settleRuleScorecard refuses a ready summary without numbers, unknown horizons and unknown fields", () => {
  expect(settleView(readyWithoutNumbers, "60").kind).toBe("err");
  expect(settleView(ready, "10").kind).toBe("err");
  expect(
    settleRuleScorecard({
      status: "ok",
      data: wire({ ...empty, extra: "1" }),
    }).kind,
  ).toBe("err");
});

test("settleRuleScorecard reads an empty scorecard", () => {
  expect(
    settleRuleScorecard({ status: "ok", data: wire(empty) }),
  ).toStrictEqual({ kind: "ok", value: { ...empty, rules: [] } });
});
