import { act, render } from "@testing-library/react";
import type { ReactElement } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import {
  dockLoadingPace,
  parseFreeText,
  revealedDockLoading,
  text,
  type DockPanel,
  type DockWidgetLoading,
  type FreeText,
} from "../lib";
import { Card } from "./Card";
import { DockLoading } from "./docking/DockLoading";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type Phase = DockWidgetLoading["phase"];
type Kind = "dock" | "card";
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
    | "fade-in-indicator motion-reduce:animate-none",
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
    .useFakeTimers();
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

const view = (kind: Kind, phase: Phase): ReactElement =>
  kind === "dock" ? (
    <DockLoading panel="candidates" place="border" loading={{ phase, label }} />
  ) : (
    <Card title={label} activity={{ phase, label }}>
      <p>{label}</p>
    </Card>
  );
const badge = (kind: Kind): FreeText =>
  kind === "dock" ? frag("data-dock-loading") : frag('role="status"');
const slot = (kind: Kind): FreeText =>
  must(
    parseFreeText(
      kind === "dock" ? 'data-dock-slot="candidates"' : "data-ui-card-header",
    ),
  );

const wait = (ms: Ms): void => {
  act(() => {
    expect(vi.advanceTimersByTime(ms)).toBeDefined();
  });
};

const mount = (kind: Kind, onFinished: OnFinished): Mounted => {
  const mounted: Mounted = render(view(kind, "fetching"));
  onFinished(mounted.unmount);
  return mounted;
};

test("reveal pace waits 400ms before showing and keeps a shown badge 600ms", () => {
  expect(dockLoadingPace).toEqual({ revealMs: 400, holdMs: 600 });
  expect(revealedDockLoading("hidden", "fetching")).toBe("idle");
  expect(revealedDockLoading("fresh", "idle")).toBe("fetching");
  expect(revealedDockLoading("settled", "fetching")).toBe("fetching");
  expect(revealedDockLoading("settled", "idle")).toBe("idle");
});

test.for<readonly [Kind]>([["dock"], ["card"]])(
  "%s badge stays hidden for a short load but keeps its place",
  async ([kind], { onTestFinished }) => {
    const html = await setupDom(onTestFinished);
    const mounted = mount(kind, onTestFinished);
    html.lacks(badge(kind));
    html.has(slot(kind));
    wait(399);
    html.lacks(badge(kind));
    mounted.rerender(view(kind, "idle"));
    wait(2000);
    html.lacks(badge(kind));
    html.has(slot(kind));
  },
);

test.for<readonly [Kind]>([["dock"], ["card"]])(
  "%s badge shows after 400ms and stays 600ms when the load ends early",
  async ([kind], { onTestFinished }) => {
    const html = await setupDom(onTestFinished);
    const mounted = mount(kind, onTestFinished);
    wait(399);
    html.lacks(badge(kind));
    wait(1);
    html.has(badge(kind));
    html.has(frag("fade-in-indicator motion-reduce:animate-none"));
    html.has(
      kind === "dock" ? frag("data-dock-loading") : frag('aria-live="polite"'),
    );
    wait(99);
    mounted.rerender(view(kind, "idle"));
    html.has(badge(kind));
    wait(499);
    html.has(badge(kind));
    wait(1);
    html.has(badge(kind));
    wait(1);
    html.lacks(badge(kind));
    html.has(slot(kind));
  },
);

test.for<readonly [Kind]>([["dock"], ["card"]])(
  "%s badge stays through a long load, hides when it ends, and waits again next time",
  async ([kind], { onTestFinished }) => {
    const html = await setupDom(onTestFinished);
    const mounted = mount(kind, onTestFinished);
    wait(399);
    wait(1);
    wait(2000);
    html.has(badge(kind));
    mounted.rerender(view(kind, "idle"));
    html.lacks(badge(kind));
    mounted.rerender(view(kind, "fetching"));
    wait(399);
    html.lacks(badge(kind));
    wait(1);
    html.has(badge(kind));
  },
);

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
  wait(399);
  wait(1);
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
