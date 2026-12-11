import { render } from "@testing-library/react";
import type { ReactElement } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import {
  parseFreeText,
  parseTimestamp,
  referenceTimestampScope,
  text,
  type FreeText,
  type Timestamp,
  type UiText,
} from "../lib";
import { Card } from "./Card";
import { TimestampText } from "./Numbers";
import { Page } from "./Page";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type DomAssert = {
  readonly mount: (
    reference: Timestamp | undefined,
    node: Readonly<ReactElement>,
  ) => { readonly unmount: () => void };
  readonly has: (fragment: FreeText) => void;
  readonly lacks: (fragment: FreeText) => void;
};

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => (parsed.kind === "ok" ? parsed.value : expect.unreachable());

const setupDom = async (onFinished: OnFinished): Promise<DomAssert> => {
  const sandbox = {};
  const environment = await builtinEnvironments.jsdom.setup(sandbox, {});
  expect.assert(
    "document" in sandbox &&
      "Node" in sandbox &&
      "Element" in sandbox &&
      "HTMLElement" in sandbox &&
      "SVGElement" in sandbox,
  );
  const stubbed = vi
    .stubGlobal("window", sandbox)
    .stubGlobal("document", sandbox.document)
    .stubGlobal("Node", sandbox.Node)
    .stubGlobal("Element", sandbox.Element)
    .stubGlobal("HTMLElement", sandbox.HTMLElement)
    .stubGlobal("SVGElement", sandbox.SVGElement);
  expect(stubbed).toBeDefined();
  onFinished(() => environment.teardown(sandbox));
  return {
    mount: (reference, node): { readonly unmount: () => void } =>
      render(
        reference === undefined ? (
          node
        ) : (
          <referenceTimestampScope.Provider value={reference}>
            {node}
          </referenceTimestampScope.Provider>
        ),
      ),
    has: (fragment): void => {
      expect(sandbox.document).toHaveProperty(
        "body.innerHTML",
        expect.stringContaining(fragment),
      );
    },
    lacks: (fragment): void => {
      expect(sandbox.document).toHaveProperty(
        "body.innerHTML",
        expect.not.stringContaining(fragment),
      );
    },
  };
};

const refMidday = must(parseTimestamp("2026-04-20T09:15:00+09:00"));
const todayWord = text("time.today", "ko");
const yesterdayWord = text("time.yesterday", "ko");
const monthWord = text("time.month", "ko");
const dayWord = text("time.day", "ko");

test("TimestampText renders KST today, yesterday, same-year past, previous-year, rollover, and future", async ({
  onTestFinished,
}) => {
  const dom = await setupDom(onTestFinished);
  const cases = [
    [refMidday, "2026-04-20T09:10:00+09:00", `${todayWord} 09:10`, "fresh"],
    [refMidday, "2026-04-19T15:30:00+09:00", `${yesterdayWord} 15:30`, "stale"],
    [
      refMidday,
      "2026-04-15T14:20:00+09:00",
      `04${monthWord} 15${dayWord} 14:20`,
      "stale",
    ],
    [refMidday, "2025-12-31T14:00:00Z", "2025-12-31 23:00", "stale"],
    [
      must(parseTimestamp("2027-01-02T09:15:00+09:00")),
      "2026-12-30T15:30:00+09:00",
      "2026-12-30 15:30",
      "stale",
    ],
    [refMidday, "2026-04-21T08:00:00+09:00", "2026-04-21 08:00", "fresh"],
  ] as const;
  cases.forEach(([reference, raw, expected, state]) => {
    const view = dom.mount(
      reference,
      <TimestampText value={must(parseTimestamp(raw))} />,
    );
    dom.has(must(parseFreeText(expected)));
    dom.has(must(parseFreeText("tabular-nums")));
    if (state === "stale") dom.has(must(parseFreeText("bg-alert-soft")));
    else dom.lacks(must(parseFreeText("bg-alert-soft")));
    view.unmount();
  });
});

test("TimestampText converts Z and negative timezone offsets across KST midnight", async ({
  onTestFinished,
}) => {
  const dom = await setupDom(onTestFinished);
  const crossDay = dom.mount(
    must(parseTimestamp("2026-04-20T00:10:00+09:00")),
    <div>
      <TimestampText value={must(parseTimestamp("2026-04-19T15:05:00Z"))} />
      <TimestampText value={must(parseTimestamp("2026-04-19T14:55:00Z"))} />
    </div>,
  );
  dom.has(must(parseFreeText(`${todayWord} 00:05`)));
  dom.has(must(parseFreeText(`${yesterdayWord} 23:55`)));
  crossDay.unmount();

  const negOffset = dom.mount(
    refMidday,
    <TimestampText value={must(parseTimestamp("2026-04-19T20:10:00-04:00"))} />,
  );
  dom.has(must(parseFreeText(`${todayWord} 09:10`)));
  negOffset.unmount();
});

test("TimestampText respects freshness record, display absolute, and missing provider", async ({
  onTestFinished,
}) => {
  const dom = await setupDom(onTestFinished);
  const rec = dom.mount(
    refMidday,
    <TimestampText
      value={must(parseTimestamp("2026-04-19T15:30:00+09:00"))}
      freshness="record"
    />,
  );
  dom.has(must(parseFreeText(`${yesterdayWord} 15:30`)));
  dom.lacks(must(parseFreeText("bg-alert-soft")));
  rec.unmount();

  const abs = dom.mount(
    refMidday,
    <TimestampText
      value={must(parseTimestamp("2026-04-20T09:10:00+09:00"))}
      display="absolute"
    />,
  );
  dom.has(must(parseFreeText("2026-04-20 09:10")));
  dom.lacks(must(parseFreeText(todayWord)));
  abs.unmount();

  const noProv = dom.mount(
    undefined,
    <TimestampText value={must(parseTimestamp("2026-04-20T09:10:00+09:00"))} />,
  );
  dom.has(must(parseFreeText("2026-04-20 09:10")));
  noProv.unmount();
});

test("Card activity slot keeps stable header height for live cards and preserves static cards", async ({
  onTestFinished,
}) => {
  const dom = await setupDom(onTestFinished);
  const title: UiText = text("app.retry", "ko");
  const body: UiText = text("app.readySummary", "ko");
  const fetching = dom.mount(
    undefined,
    <Card title={title} activity={{ phase: "fetching", label: title }}>
      <p>{body}</p>
    </Card>,
  );
  dom.has(must(parseFreeText("min-h-toolbar-height")));
  dom.lacks(must(parseFreeText('role="status"')));
  dom.has(must(parseFreeText(body)));
  fetching.unmount();

  const idle = dom.mount(
    undefined,
    <Card activity={{ phase: "idle", label: title }}>
      <p>{body}</p>
    </Card>,
  );
  dom.has(must(parseFreeText("data-ui-card-header")));
  dom.has(must(parseFreeText("min-h-toolbar-height")));
  dom.lacks(must(parseFreeText('role="status"')));
  idle.unmount();

  const plain = dom.mount(
    undefined,
    <Card title={title}>
      <p>{body}</p>
    </Card>,
  );
  dom.lacks(must(parseFreeText("min-h-toolbar-height")));
  plain.unmount();
});

test("Page renders headerOverlay trigger inside page header", async ({
  onTestFinished,
}) => {
  const dom = await setupDom(onTestFinished);
  const title: UiText = text("app.retry", "ko");
  const triggerLabel: UiText = text("app.statusTitle", "ko");
  const body: UiText = text("app.readySummary", "ko");
  const recordChange = (value: "open" | "closed"): void => {
    expect(["open", "closed"]).toContain(value);
  };
  const view = dom.mount(
    undefined,
    <Page
      title={title}
      headerOverlay={{
        label: triggerLabel,
        icon: "plug",
        trigger: <span>{triggerLabel}</span>,
        content: <div>{body}</div>,
        visibility: "closed",
        onChange: recordChange,
      }}
    >
      <div>{body}</div>
    </Page>,
  );
  dom.has(must(parseFreeText("anchor-page-header")));
  dom.has(must(parseFreeText(triggerLabel)));
  dom.has(must(parseFreeText(body)));
  view.unmount();
});
