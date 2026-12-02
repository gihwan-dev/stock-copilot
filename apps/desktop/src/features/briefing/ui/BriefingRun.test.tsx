import { expect, test } from "vitest";
import { Button, Text } from "../../../shared/ds";
import type { JobActivityView, ManualRunPhase } from "../../../shared/ipc";
import { briefingText } from "../messages";
import { briefingJob } from "../model/activity";
import { briefingRunState, type BriefingRun } from "../model/runs";
import { RunButton, RunControl, RunNote, runVisibility } from "./BriefingRun";
import { Empty } from "./BriefingSummary";

const noop = (): void => undefined;
const cancel = (): void => undefined;

const run = (
  phase: ManualRunPhase,
  manualRun: "available" | "unavailable",
): BriefingRun => ({
  state: { phase, manualRun },
  onRun: noop,
  onCancel: cancel,
});

const view = (): JobActivityView => ({
  jobs: [
    {
      job: "morning-briefing",
      activity: "waiting-limit",
      manualRun: "available",
    },
    { job: "closing-review", activity: "idle", manualRun: "available" },
    { job: "holdings", activity: "idle", manualRun: "unavailable" },
  ],
});

test("each briefing kind runs its own job", () => {
  expect(briefingJob("morning")).toBe("morning-briefing");
  expect(briefingJob("closing-review")).toBe("closing-review");
  expect(briefingJob("pre-us-market")).toBe("pre-us-market-check");
});

test("a briefing run takes the state of its own job", () => {
  expect(briefingRunState(view(), "morning-briefing", "none")).toStrictEqual({
    phase: "waiting-limit",
    manualRun: "available",
  });
  expect(briefingRunState(view(), "closing-review", "pending")).toStrictEqual({
    phase: "requesting",
    manualRun: "available",
  });
  expect(briefingRunState(view(), "closing-review", "failed")).toStrictEqual({
    phase: "request-failed",
    manualRun: "available",
  });
});

test("a job the core does not list cannot be run", () => {
  const missing = { phase: "idle", manualRun: "unavailable" };
  expect(
    briefingRunState(view(), "pre-us-market-check", "pending"),
  ).toStrictEqual(missing);
  expect(briefingRunState(undefined, "morning-briefing", "none")).toStrictEqual(
    missing,
  );
});

test("the note explains a wait and a failed request only", () => {
  expect(RunNote({ phase: "idle" })).toBeNull();
  expect(RunNote({ phase: "running" })).toBeNull();
  expect(RunNote({ phase: "waiting-limit" })).toMatchObject({
    type: Text,
    props: {
      tone: "ink-muted",
      children: briefingText("run.waiting-limit", "ko"),
    },
  });
  expect(RunNote({ phase: "request-failed" })).toMatchObject({
    type: Text,
    props: {
      tone: "alert",
      children: briefingText("run.request-failed", "ko"),
    },
  });
});

test("the button runs when idle, cancels while waiting and locks while busy", () => {
  expect(RunButton({ run: run("idle", "available") })).toMatchObject({
    type: Button,
    props: {
      disabled: "enabled",
      onClick: noop,
      children: briefingText("runNow", "ko"),
    },
  });
  expect(RunButton({ run: run("waiting-busy", "available") })).toMatchObject({
    type: Button,
    props: { onClick: cancel, children: briefingText("cancelRun", "ko") },
  });
  expect(RunButton({ run: run("queued", "available") })).toMatchObject({
    props: { disabled: "disabled" },
  });
  expect(RunButton({ run: run("requesting", "available") })).toMatchObject({
    props: { disabled: "disabled" },
  });
});

test("the control hides when a run cannot be asked", () => {
  expect(RunControl({ run: undefined })).toBeNull();
  expect(RunControl({ run: run("idle", "unavailable") })).toBeNull();
  expect(runVisibility(undefined)).toBe("hidden");
  expect(runVisibility(run("idle", "unavailable"))).toBe("hidden");
  expect(runVisibility(run("idle", "available"))).toBe("shown");
});

test("the control adds the note beside the button only when there is one", () => {
  const idle = RunControl({ run: run("idle", "available") });
  const waiting = RunControl({ run: run("waiting-unavailable", "available") });
  expect(idle?.props).toHaveProperty("children.length", 1);
  expect(idle?.props).toHaveProperty("children.0.type", RunButton);
  expect(waiting?.props).toHaveProperty("children.length", 2);
  expect(waiting?.props).toHaveProperty("children.0.type", RunNote);
});

test("an empty briefing card offers each session kind its own run", () => {
  const morning = run("idle", "available");
  const preMarket = run("waiting-limit", "available");
  const card = Empty({
    layout: "flow",
    activity: "idle",
    runs: [
      { kind: "morning", run: morning },
      { kind: "pre-us-market", run: preMarket },
      { kind: "closing-review", run: run("idle", "unavailable") },
    ],
  });
  expect(card.props).toHaveProperty("children.props.children.length", 3);
  expect(card.props).toHaveProperty("children.props.children.1.props.offered", {
    kind: "morning",
    run: morning,
  });
  expect(card.props).toHaveProperty("children.props.children.2.props.offered", {
    kind: "pre-us-market",
    run: preMarket,
  });
});

test("an empty briefing card shows no run when none can be asked", () => {
  const card = Empty({
    layout: "flow",
    activity: "idle",
    runs: [{ kind: "morning", run: run("idle", "unavailable") }],
  });
  expect(card.props).toHaveProperty("children.props.children.length", 1);
  expect(Empty({ layout: "flow", activity: "idle" }).props).toHaveProperty(
    "children.props.children.length",
    1,
  );
});
