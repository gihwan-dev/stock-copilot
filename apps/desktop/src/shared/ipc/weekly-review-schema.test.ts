import { expect, test } from "vitest";
import { wire } from "./schema";
import { responses } from "./testing/responses";
import { settleWeeklyReview } from "./weekly-review-schema";

test("settleWeeklyReview parses the recorded response fixture", () => {
  const result = settleWeeklyReview({
    status: "ok",
    data: wire(responses.getWeeklyReview),
  });
  expect(result.kind).toBe("ok");
  if (result.kind === "ok" && result.value.status === "ready") {
    expect(result.value.card.week).toBe(responses.getWeeklyReview.card.week);
    expect(result.value.card.findingsStatus).toBe("checked");
    expect(result.value.card.scorecard).toBe("refreshed");
    expect(result.value.card.narrativeStatus).toBe("written");
    expect(result.value.card.findings).toHaveLength(1);
    expect(result.value.card.findings[0]?.kind).toBe("instrument-warning");
    expect(result.value.card.findings[0]?.target).toBe(
      responses.getWeeklyReview.card.findings[0].target,
    );
  }
});

test("settleWeeklyReview accepts empty reviews and rejects malformed payloads", () => {
  expect(
    settleWeeklyReview({
      status: "ok",
      data: wire({ status: "empty", card: null }),
    }),
  ).toStrictEqual({ kind: "ok", value: { status: "empty" } });

  expect(
    settleWeeklyReview({
      status: "ok",
      data: wire({ status: "ready", card: null }),
    }).kind,
  ).toBe("err");

  expect(
    settleWeeklyReview({
      status: "ok",
      data: wire({ status: "empty", card: null, extra: true }),
    }).kind,
  ).toBe("err");
});

test("settleWeeklyReview parses security type and unassigned holding counts", () => {
  const result = settleWeeklyReview({
    status: "ok",
    data: wire({
      status: "ready",
      card: {
        week: "2026-12-05",
        findings_status: "checked",
        findings: [
          {
            kind: "excluded-type",
            target: null,
            security_type: "etf",
            count: null,
          },
          {
            kind: "sector-unassigned-holdings",
            target: null,
            security_type: null,
            count: "3",
          },
        ],
        scorecard: "failed",
        narrative_status: "interrupted",
        narrative: null,
      },
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind === "ok" && result.value.status === "ready") {
    expect(result.value.card.findings[0]?.securityType).toBe("etf");
    expect(result.value.card.findings[1]?.count).toBe("3");
    expect(result.value.card.scorecard).toBe("failed");
    expect(result.value.card.narrativeStatus).toBe("interrupted");
  }
});
