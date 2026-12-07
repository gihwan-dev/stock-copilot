import { expect, test } from "vitest";
import { wire } from "./schema";
import { settleWeeklyReview } from "./weekly-review-schema";

test("settleWeeklyReview parses ready reviews with instrument symbol and sector target", () => {
  const result = settleWeeklyReview({
    status: "ok",
    data: wire({
      status: "ready",
      card: {
        week: "2026-11-28",
        findings_status: "checked",
        findings: [
          {
            kind: "instrument-warning",
            target: "Samsung (005930)",
            symbol: "005930",
            security_type: null,
            count: null,
          },
          {
            kind: "sector-cap",
            target: "Semiconductors",
            symbol: null,
            security_type: null,
            count: null,
          },
        ],
        scorecard: "refreshed",
        narrative_status: "written",
        narrative: "Review concentration across top holdings.",
      },
    }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind === "ok" && result.value.status === "ready") {
    expect(result.value.card.week).toBe("2026-11-28");
    expect(result.value.card.findingsStatus).toBe("checked");
    expect(result.value.card.scorecard).toBe("refreshed");
    expect(result.value.card.narrativeStatus).toBe("written");
    expect(result.value.card.findings).toHaveLength(2);
    expect(result.value.card.findings[0]?.symbol).toBe("005930");
    expect(result.value.card.findings[1]?.target).toBe("Semiconductors");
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

test("settleWeeklyReview parses security type, non-common shares, and unassigned counts", () => {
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
            symbol: null,
            security_type: "etf",
            count: null,
          },
          {
            kind: "excluded-non-common-share",
            target: null,
            symbol: null,
            security_type: null,
            count: null,
          },
          {
            kind: "sector-unassigned-holdings",
            target: null,
            symbol: null,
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
    expect(result.value.card.findings[1]?.kind).toBe(
      "excluded-non-common-share",
    );
    expect(result.value.card.findings[2]?.count).toBe("3");
    expect(result.value.card.scorecard).toBe("failed");
    expect(result.value.card.narrativeStatus).toBe("interrupted");
  }
});
