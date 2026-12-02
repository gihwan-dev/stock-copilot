import { expect, test } from "vitest";
import { Badge, Card } from "../../../shared/ds";
import type { BriefingSummary } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  parseTimestamp,
} from "../../../shared/lib";
import { briefingText } from "../messages";
import { Empty, Summary } from "./BriefingSummary";
import { Stamp, Updating } from "./BriefingReader";

const briefing = (): BriefingSummary => {
  const id = parseEntityId("morning-2026-11-25");
  const at = parseTimestamp("2026-11-25T08:20:00+09:00");
  const body = parseFreeText("body");
  if (id.kind === "err" || at.kind === "err" || body.kind === "err")
    return expect.unreachable();
  return {
    id: id.value,
    kind: "morning",
    finishedAt: at.value,
    outcome: { kind: "completed", body: body.value, sources: [] },
  };
};

const open = (): void => undefined;

test("the updating badge says a new briefing is being made", () => {
  expect(Updating()).toMatchObject({
    type: Badge,
    props: { tone: "primary", children: briefingText("updating", "ko") },
  });
});

test("the stamp carries the updating badge only while a briefing is made", () => {
  const idle = Stamp({ briefing: briefing(), activity: "idle" });
  const updating = Stamp({ briefing: briefing(), activity: "updating" });
  expect(idle.props).toHaveProperty("children.length", 2);
  expect(updating.props).toHaveProperty("children.length", 3);
  expect(updating.props).toHaveProperty("children.2.type", Updating);
  expect(Stamp({ briefing: briefing() }).props).toHaveProperty(
    "children.length",
    2,
  );
});

test("the dashboard summary passes the activity to its stamp", () => {
  const card = Summary({
    latest: briefing(),
    activity: "updating",
    layout: "flow",
    openSource: open,
    open,
  });
  expect(card).toMatchObject({
    type: Card,
    props: { meta: { type: Stamp, props: { activity: "updating" } } },
  });
});

test("an empty briefing card still shows that the first one is being made", () => {
  expect(Empty({ layout: "flow", activity: "updating" })).toMatchObject({
    type: Card,
    props: { meta: { type: Updating } },
  });
  expect(Empty({ layout: "flow", activity: "idle" }).props).toHaveProperty(
    "meta",
    undefined,
  );
});
