import { expect, test } from "vitest";
import { Badge, Button, Card } from "../../../shared/ds";
import type { EstimateActivityView } from "../../../shared/ipc";
import { parseEntityId, type EntityId } from "../../../shared/lib";
import { instrumentsText } from "../messages";
import { estimatePhase, rowBadge } from "../model/estimate-runs";
import {
  EstimateAction,
  EstimateRun,
  EstimateState,
  RowActivity,
} from "./EstimateRun";

const instrument = (symbol: "005930" | "AAPL" | "MSFT"): EntityId => {
  const parsed = parseEntityId(symbol);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const view = (): EstimateActivityView => ({
  instruments: [
    { instrument: instrument("005930"), activity: "running" },
    { instrument: instrument("AAPL"), activity: "failed" },
  ],
  manualRun: "available",
});

const noop = (): void => undefined;

test("an instrument takes its own state and others stay idle", () => {
  expect(estimatePhase(view(), instrument("005930"), "none")).toBe("running");
  expect(estimatePhase(view(), instrument("AAPL"), "none")).toBe("failed");
  expect(estimatePhase(view(), instrument("MSFT"), "none")).toBe("idle");
  expect(estimatePhase(undefined, instrument("MSFT"), "none")).toBe("idle");
});

test("a request state shows only over a settled instrument", () => {
  expect(estimatePhase(view(), instrument("MSFT"), "pending")).toBe(
    "requesting",
  );
  expect(estimatePhase(view(), instrument("AAPL"), "failed")).toBe(
    "request-failed",
  );
  expect(estimatePhase(view(), instrument("005930"), "failed")).toBe("running");
});

test.each([
  ["idle" as const, "none" as const],
  ["updated" as const, "none" as const],
  ["skipped" as const, "none" as const],
  ["request-failed" as const, "none" as const],
  ["requesting" as const, "waiting" as const],
  ["queued" as const, "waiting" as const],
  ["waiting-busy" as const, "waiting" as const],
  ["waiting-limit" as const, "waiting" as const],
  ["waiting-unavailable" as const, "waiting" as const],
  ["running" as const, "running" as const],
  ["failed" as const, "failed" as const],
])("the %s phase gives the %s row badge", (phase, badge) => {
  expect(rowBadge(phase)).toBe(badge);
});

test("a row shows a badge only while updating, waiting or failed", () => {
  expect(RowActivity({ phase: "idle" })).toBeNull();
  expect(RowActivity({ phase: "updated" })).toBeNull();
  expect(RowActivity({ phase: "running" })).toMatchObject({
    type: Badge,
    props: { tone: "primary", children: instrumentsText("row.running", "ko") },
  });
  expect(RowActivity({ phase: "queued" })).toMatchObject({
    type: Badge,
    props: { children: instrumentsText("row.waiting", "ko") },
  });
  expect(RowActivity({ phase: "failed" })).toMatchObject({
    type: Badge,
    props: { tone: "alert", children: instrumentsText("row.failed", "ko") },
  });
});

test("the estimate state marks running and failures with a badge", () => {
  expect(EstimateState({ phase: "running" })).toMatchObject({
    type: Badge,
    props: { tone: "primary" },
  });
  expect(EstimateState({ phase: "failed" })).toMatchObject({
    type: Badge,
    props: {
      tone: "alert",
      children: instrumentsText("estimate.failed", "ko"),
    },
  });
  expect(EstimateState({ phase: "request-failed" })).toMatchObject({
    type: Badge,
    props: { tone: "alert" },
  });
  expect(EstimateState({ phase: "waiting-limit" }).props).toHaveProperty(
    "children",
    instrumentsText("estimate.waiting-limit", "ko"),
  );
});

test("the action runs when settled, cancels while waiting and locks while busy", () => {
  const idle = EstimateAction({ phase: "idle", onRun: noop, onCancel: noop });
  expect(idle).toMatchObject({
    type: Button,
    props: {
      disabled: "enabled",
      onClick: noop,
      children: instrumentsText("estimateRun", "ko"),
    },
  });
  const cancel = (): void => undefined;
  expect(
    EstimateAction({ phase: "waiting-busy", onRun: noop, onCancel: cancel }),
  ).toMatchObject({
    type: Button,
    props: {
      onClick: cancel,
      children: instrumentsText("estimateCancel", "ko"),
    },
  });
  expect(
    EstimateAction({ phase: "running", onRun: noop, onCancel: noop }),
  ).toMatchObject({ props: { disabled: "disabled" } });
});

test("the estimate card hides when nothing can run and nothing happened", () => {
  const hidden = EstimateRun({
    phase: "idle",
    manualRun: "unavailable",
    onRun: noop,
    onCancel: noop,
  });
  expect(hidden).toBeNull();
});

test("the estimate card shows state alone when a run cannot be asked", () => {
  const card = EstimateRun({
    phase: "running",
    manualRun: "unavailable",
    onRun: noop,
    onCancel: noop,
  });
  expect(card).toMatchObject({
    type: Card,
    props: { title: instrumentsText("estimateTitle", "ko") },
  });
  expect(card?.props).toHaveProperty("children.props.children.length", 1);
});

test("the estimate card carries the action when a run can be asked", () => {
  const card = EstimateRun({
    phase: "idle",
    manualRun: "available",
    onRun: noop,
    onCancel: noop,
  });
  expect(card?.props).toHaveProperty("children.props.children.length", 2);
  expect(card?.props).toHaveProperty(
    "children.props.children.1.type",
    EstimateAction,
  );
});
