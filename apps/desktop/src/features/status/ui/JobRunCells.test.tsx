import { expect, test, vi } from "vitest";
import { Badge, Button, Text } from "../../../shared/ds";
import type { DataJobStatus, DataRunOutcome } from "../../../shared/ipc";
import { parseTimestamp } from "../../../shared/lib";
import { statusText } from "../messages";
import { RunAction, RunState } from "./JobRunCells";

const row = (outcome: DataRunOutcome | undefined): DataJobStatus => {
  const at = parseTimestamp("2026-11-25T08:20:00+09:00");
  if (at.kind === "err") return expect.unreachable();
  return {
    job: "estimates",
    lastSuccess: undefined,
    nextRun: undefined,
    lastRun: outcome === undefined ? undefined : { at: at.value, outcome },
  };
};

test("a running job shows that it is updating instead of its last result", () => {
  const cell = RunState({
    row: row("failed"),
    state: { activity: "running", manualRun: "available" },
  });
  expect(cell).toMatchObject({
    type: Badge,
    props: { tone: "primary", children: statusText("activity.running", "ko") },
  });
});

test.each(["queued" as const, "requesting" as const])(
  "a %s job shows that it starts soon",
  (activity) => {
    const cell = RunState({
      row: row("succeeded"),
      state: { activity, manualRun: "available" },
    });
    expect(cell.type).toBe(Badge);
    expect(cell.props).toStrictEqual({
      children: statusText("activity.queued", "ko"),
    });
  },
);

test.each([
  "waiting-busy" as const,
  "waiting-limit" as const,
  "waiting-unavailable" as const,
])("a %s job says what it is waiting for", (activity) => {
  const cell = RunState({
    row: row("succeeded"),
    state: { activity, manualRun: "available" },
  });
  expect(cell.type).toBe(Badge);
  expect(cell.props).toStrictEqual({
    children: statusText(`activity.${activity}`, "ko"),
  });
  expect(statusText(`activity.${activity}`, "ko")).not.toBe(
    statusText("activity.queued", "ko"),
  );
});

test("a refused request is shown as an alert on its row", () => {
  const cell = RunState({
    row: row("succeeded"),
    state: { activity: "request-failed", manualRun: "available" },
  });
  expect(cell).toMatchObject({
    type: Badge,
    props: {
      tone: "alert",
      children: statusText("activity.request-failed", "ko"),
    },
  });
});

test("an idle job shows its last result and marks a failure as an alert", () => {
  const idle = { activity: "idle", manualRun: "available" } as const;
  expect(RunState({ row: row("failed"), state: idle })).toMatchObject({
    type: Badge,
    props: { tone: "alert", children: statusText("run.failed", "ko") },
  });
  expect(RunState({ row: row("succeeded"), state: idle })).toMatchObject({
    type: Text,
    props: { children: statusText("run.succeeded", "ko") },
  });
  expect(RunState({ row: row(undefined), state: idle })).toMatchObject({
    type: Text,
    props: { children: statusText("dataNever", "ko") },
  });
});

test("the run button is offered only for jobs that can be run by hand", () => {
  const onRun = vi.fn<() => void>();
  expect(
    RunAction({
      state: { activity: "idle", manualRun: "unavailable" },
      onRun,
      onCancel: vi.fn<() => void>(),
    }),
  ).toBeNull();
  const button = RunAction({
    state: { activity: "idle", manualRun: "available" },
    onRun,
    onCancel: vi.fn<() => void>(),
  });
  expect(button).toMatchObject({
    type: Button,
    props: {
      disabled: "enabled",
      children: statusText("runNow", "ko"),
      onClick: onRun,
    },
  });
});

test.each([
  "waiting-busy" as const,
  "waiting-limit" as const,
  "waiting-unavailable" as const,
])("a %s row offers to cancel the request instead", (activity) => {
  const onCancel = vi.fn<() => void>();
  const button = RunAction({
    state: { activity, manualRun: "available" },
    onRun: vi.fn<() => void>(),
    onCancel,
  });
  expect(button).toMatchObject({
    type: Button,
    props: { children: statusText("cancelRun", "ko"), onClick: onCancel },
  });
  expect(button?.props).not.toHaveProperty("disabled");
});

test.each(["queued" as const, "running" as const, "requesting" as const])(
  "the run button is disabled while the job is %s",
  (activity) => {
    const button = RunAction({
      state: { activity, manualRun: "available" },
      onRun: vi.fn<() => void>(),
      onCancel: vi.fn<() => void>(),
    });
    expect(button?.props).toHaveProperty("disabled", "disabled");
  },
);
