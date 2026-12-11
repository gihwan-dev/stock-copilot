import { act, render } from "@testing-library/react";
import type { ReactElement } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import {
  parseFreeText,
  text,
  type DockPanel,
  type DockWidgetLoading,
  type FreeText,
} from "../lib";
import { DockLoading } from "./docking/DockLoading";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type Phase = DockWidgetLoading["phase"];
type Ms = 1 | 99 | 299 | 399 | 499 | 2000;
type Html = {
  readonly has: (fragment: FreeText) => void;
  readonly lacks: (fragment: FreeText) => void;
};
type Mounted = {
  readonly rerender: (node: Readonly<ReactElement>) => void;
  readonly unmount: () => void;
};

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => (parsed.kind === "ok" ? parsed.value : expect.unreachable());
const frag = (
  raw:
    | "data-dock-loading"
    | 'role="status"'
    | 'aria-live="polite"'
    | "fade-in-indicator motion-reduce:animate-none"
    | 'data-dock-slot-room="label"',
): FreeText => must(parseFreeText(raw));
const label = text("app.retry", "ko");

const setupDom = async (onFinished: OnFinished): Promise<Html> => {
  const box = {};
  const env = await builtinEnvironments.jsdom.setup(box, {});
  expect.assert(
    "document" in box &&
      "Node" in box &&
      "Element" in box &&
      "HTMLElement" in box &&
      "SVGElement" in box,
  );
  const timers = vi
    .stubGlobal("window", box)
    .stubGlobal("document", box.document)
    .stubGlobal("Node", box.Node)
    .stubGlobal("Element", box.Element)
    .stubGlobal("HTMLElement", box.HTMLElement)
    .stubGlobal("SVGElement", box.SVGElement)
    .stubGlobal("IS_REACT_ACT_ENVIRONMENT", true)
    .useFakeTimers()
    .setSystemTime(Date.now() + 3_600_000);
  onFinished(() => {
    expect(timers.useRealTimers()).toBeDefined();
    return env.teardown(box);
  });
  return {
    has: (fragment): void => {
      expect(box.document).toHaveProperty(
        "body.innerHTML",
        expect.stringContaining(fragment),
      );
    },
    lacks: (fragment): void => {
      expect(box.document).toHaveProperty(
        "body.innerHTML",
        expect.not.stringContaining(fragment),
      );
    },
  };
};

const wait = (ms: Ms): void => {
  act(() => {
    expect(vi.advanceTimersByTime(ms)).toBeDefined();
  });
};

const dockAt = (panel: DockPanel, phase: Phase): ReactElement => (
  <DockLoading panel={panel} place="border" loading={{ phase, label }} />
);

test("a remounted tab bar badge stays visible while the same panel is still loading", async ({
  onTestFinished,
}) => {
  const html = await setupDom(onTestFinished);
  const first: Mounted = render(dockAt("economy", "fetching"));
  wait(399);
  wait(1);
  html.has(frag("data-dock-loading"));
  first.unmount();
  html.lacks(frag("data-dock-loading"));
  const second: Mounted = render(dockAt("economy", "fetching"));
  html.has(frag("data-dock-loading"));
  second.rerender(dockAt("economy", "idle"));
  html.lacks(frag("data-dock-loading"));
  second.unmount();
  const third: Mounted = render(dockAt("economy", "fetching"));
  onTestFinished(third.unmount);
  html.lacks(frag("data-dock-loading"));
});

test("a badge left long ago is not restored on the next mount", async ({
  onTestFinished,
}) => {
  const html = await setupDom(onTestFinished);
  const first: Mounted = render(dockAt("positions", "fetching"));
  wait(399);
  wait(1);
  html.has(frag("data-dock-loading"));
  first.unmount();
  wait(399);
  wait(1);
  const second: Mounted = render(dockAt("positions", "fetching"));
  onTestFinished(second.unmount);
  html.lacks(frag("data-dock-loading"));
});

test("switching the selected panel follows each panel's own reveal state", async ({
  onTestFinished,
}) => {
  const html = await setupDom(onTestFinished);
  const mounted: Mounted = render(dockAt("holdings", "fetching"));
  onTestFinished(mounted.unmount);
  wait(399);
  wait(1);
  html.has(frag("data-dock-loading"));
  mounted.rerender(dockAt("allocation", "fetching"));
  html.lacks(frag("data-dock-loading"));
  wait(399);
  html.lacks(frag("data-dock-loading"));
  mounted.rerender(dockAt("holdings", "fetching"));
  html.has(frag("data-dock-loading"));
  mounted.rerender(dockAt("holdings", "idle"));
  html.lacks(frag("data-dock-loading"));
  mounted.rerender(dockAt("allocation", "fetching"));
  html.lacks(frag("data-dock-loading"));
  wait(399);
  wait(1);
  html.has(frag("data-dock-loading"));
});

test("a badge moved to another parent in the same commit keeps showing", async ({
  onTestFinished,
}) => {
  const html = await setupDom(onTestFinished);
  const mounted: Mounted = render(
    <span key="a">{dockAt("signals", "fetching")}</span>,
  );
  onTestFinished(mounted.unmount);
  wait(399);
  wait(1);
  html.has(frag("data-dock-loading"));
  wait(2000);
  wait(2000);
  html.has(frag("data-dock-loading"));
  mounted.rerender(<span key="b">{dockAt("signals", "fetching")}</span>);
  html.has(frag("data-dock-loading"));
});

test("the wide label slot keeps the reduced motion fallback", async ({
  onTestFinished,
}) => {
  const html = await setupDom(onTestFinished);
  const mounted: Mounted = render(
    <DockLoading panel="briefing" loading={{ phase: "fetching", label }} />,
  );
  onTestFinished(mounted.unmount);
  wait(399);
  wait(1);
  html.has(frag('data-dock-slot-room="label"'));
  html.has(frag("data-dock-loading"));
  html.has(frag("fade-in-indicator motion-reduce:animate-none"));
});

test("a record from a clock that moved backwards counts as stale", async ({
  onTestFinished,
}) => {
  const html = await setupDom(onTestFinished);
  const first: Mounted = render(dockAt("overview", "fetching"));
  wait(399);
  wait(1);
  html.has(frag("data-dock-loading"));
  first.unmount();
  expect(vi.setSystemTime(Date.now() - 60_000)).toBeDefined();
  const second: Mounted = render(dockAt("overview", "fetching"));
  onTestFinished(second.unmount);
  html.lacks(frag("data-dock-loading"));
});
