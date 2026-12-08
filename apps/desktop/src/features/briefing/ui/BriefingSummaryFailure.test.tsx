import { expect, test } from "vitest";
import { Badge, Card, Divider, Inline, Stack, Text } from "../../../shared/ds";
import type { BriefingSummary } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  parseTimestamp,
} from "../../../shared/lib";
import { briefingText } from "../messages";
import { selectSummaryBriefing } from "../model/briefings";
import type { BriefingRun } from "../model/runs";
import { Body, Stamp } from "./BriefingReader";
import { RunControl } from "./BriefingRun";
import { Summary } from "./BriefingSummary";

const makeCompleted = (
  rawId: "morning-2026-12-08" | "pre-us-2026-12-08",
  kind: "morning" | "pre-us-market",
): BriefingSummary => {
  const id = parseEntityId(rawId);
  const at = parseTimestamp("2026-12-08T08:20:00+09:00");
  const body = parseFreeText("previous morning body");
  if (id.kind === "err" || at.kind === "err" || body.kind === "err") {
    return expect.unreachable();
  }
  return {
    id: id.value,
    kind,
    finishedAt: at.value,
    outcome: { kind: "completed", body: body.value, sources: [] },
  };
};

const makeFailed = (
  rawId: "pre-us-2026-12-09" | "morning-2026-12-09",
  kind: "morning" | "pre-us-market",
): BriefingSummary => {
  const id = parseEntityId(rawId);
  const at = parseTimestamp("2026-12-09T21:00:00+09:00");
  if (id.kind === "err" || at.kind === "err") {
    return expect.unreachable();
  }
  return {
    id: id.value,
    kind,
    finishedAt: at.value,
    outcome: { kind: "failed", reason: "ai-unavailable" },
  };
};

const noop = (): void => undefined;

const availableRun = (): BriefingRun => ({
  state: { manualRun: "available", phase: "idle" },
  onRun: noop,
  onCancel: noop,
});

const hiddenRun = (): BriefingRun => ({
  state: { manualRun: "unavailable", phase: "idle" },
  onRun: noop,
  onCancel: noop,
});

test("selectSummaryBriefing preserves the latest successful briefing when the newest run failed", () => {
  const succeeded = makeCompleted("morning-2026-12-08", "morning");
  const failedLatest = makeFailed("pre-us-2026-12-09", "pre-us-market");
  const olderFailed = makeFailed("morning-2026-12-09", "morning");

  expect(selectSummaryBriefing(succeeded, [failedLatest])).toEqual({
    display: succeeded,
    failedUpdate: undefined,
  });

  expect(selectSummaryBriefing(failedLatest, [olderFailed, succeeded])).toEqual(
    {
      display: succeeded,
      failedUpdate: failedLatest,
    },
  );

  expect(selectSummaryBriefing(failedLatest, [olderFailed])).toEqual({
    display: failedLatest,
    failedUpdate: undefined,
  });
});

const expectedNoticeBody = {
  type: Stack,
  props: {
    children: [
      {
        type: Inline,
        props: {
          children: [
            {
              type: Badge,
              props: {
                tone: "alert",
                children: briefingText("updateFailed", "ko"),
              },
            },
            {
              type: Text,
              props: {
                children: briefingText("pre-us-market", "ko"),
              },
            },
          ],
        },
      },
      {
        type: Text,
        props: {
          children: briefingText("ai-unavailable", "ko"),
        },
      },
    ],
  },
};

test("Summary renders a top failure notice with retry control above the preserved briefing body", () => {
  const previous = makeCompleted("morning-2026-12-08", "morning");
  const failedLatest = makeFailed("pre-us-2026-12-09", "pre-us-market");
  const run = availableRun();
  const card = Summary({
    latest: previous,
    failedUpdate: failedLatest,
    activity: "idle",
    layout: "flow",
    openSource: noop,
    open: noop,
    run,
  });

  expect(card).toMatchObject({
    type: Card,
    props: {
      title: briefingText("morning", "ko"),
      meta: { type: Stamp, props: { briefing: previous, activity: "idle" } },
      children: {
        type: Stack,
        props: {
          children: [
            {
              type: Inline,
              props: {
                justify: "between",
                align: "center",
                wrap: "wrap",
                children: [
                  expectedNoticeBody,
                  { type: RunControl, props: { run } },
                ],
              },
            },
            { type: Divider },
            {
              type: Body,
              props: { briefing: previous, presentation: "dashboard" },
            },
          ],
        },
      },
    },
  });
});

test("Summary omits RunControl wrapper when manual run is hidden and separates notice with Divider", () => {
  const previous = makeCompleted("morning-2026-12-08", "morning");
  const failedLatest = makeFailed("pre-us-2026-12-09", "pre-us-market");
  [undefined, hiddenRun()].forEach((run) => {
    const card = Summary({
      latest: previous,
      failedUpdate: failedLatest,
      activity: "idle",
      layout: "flow",
      openSource: noop,
      open: noop,
      run,
    });

    expect(card).toMatchObject({
      type: Card,
      props: {
        children: {
          type: Stack,
          props: {
            children: [
              expectedNoticeBody,
              { type: Divider },
              {
                type: Body,
                props: { briefing: previous, presentation: "dashboard" },
              },
            ],
          },
        },
      },
    });
  });
});
