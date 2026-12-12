import {
  candleTools,
  dockFloat,
  dockProfileQueries,
  parseInputValue,
  type CandleThemePalette,
  type DockPanel,
  type DockProfile,
  type DockSnapshot,
  type DockSources,
  type EntityId,
  type ExcerptActivation,
  type FloatDrag,
  type InputValue,
  type PanelDrag,
} from "../lib";
import {
  decodeDockLayout,
  dockKey,
  loadDockProfile,
  saveDockProfile,
  useAppearanceState,
  useInitialDock,
} from "./detach";
import { readPaletteKey, subscribeRootTheme } from "./canvasTheme";
import { defaultStringifySearch } from "@tanstack/react-router";
import { useMemo, useSyncExternalStore, type ReactElement } from "react";
import { createRoot } from "react-dom/client";

export { detach, useDockPersistence, applyDockAction } from "./detach";
export { useCoreEvent, useNavigationEvent } from "./useCoreEvent";
export {
  showSignalCards,
  useSignalCardRequests,
  useSignalDockRequests,
  useApprovalRequestMemory,
  useSignalSpotlight,
} from "./signal-guide";
export {
  allowQuoteDrop,
  receiveQuoteDrop,
  showDockMenu,
  showFrameMenu,
  useQuoteRequests,
} from "./quote";
export { pacedRefetchMs, retryPacedRefetchMs } from "./refetch-pace";
export const mountApp = (app: Readonly<ReactElement>): void => {
  const container = document.getElementById("root");
  if (container !== null) createRoot(container).render(app);
};
export { focusFirstTarget, readCanvasTheme } from "./canvasTheme";

export const useCanvasChartTheme = (
  theme: "light" | "dark",
): CandleThemePalette | undefined => {
  const raw = useSyncExternalStore(
    subscribeRootTheme,
    () => readPaletteKey(theme),
    (): "empty" => "empty",
  );
  return useMemo(() => candleTools.paletteFromJoined(raw), [raw]);
};
const readScheme = (): "light" | "dark" => {
  const f = document.documentElement.getAttribute("data-theme");
  if (f === "dark" || f === "light") return f;
  return typeof matchMedia === "function" &&
    matchMedia("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
};
export const useColorScheme = (): "light" | "dark" =>
  useSyncExternalStore(
    subscribeRootTheme,
    readScheme,
    (): "light" | "dark" => "light",
  );

const scrollViewport = (target: Readonly<Element>): Element | undefined =>
  Array.from(document.querySelectorAll("[data-scroll-viewport]")).findLast(
    (n) => n.contains(target) && n.scrollHeight > n.clientHeight,
  );
const revealNearest = (target: Readonly<HTMLElement>): void => {
  target.focus({ preventScroll: true });
  const scroller = scrollViewport(target);
  if (scroller === undefined) {
    target.scrollIntoView({ block: "nearest" });
    return;
  }
  const vp = scroller.getBoundingClientRect();
  const item = target.getBoundingClientRect();
  const top = Math.max(0, vp.top) + 16;
  const bottom =
    Math.min(document.documentElement.clientHeight, vp.bottom) - 16;
  if (item.top < top) scroller.scrollBy({ top: item.top - top });
  else if (item.bottom > bottom)
    scroller.scrollBy({ top: item.bottom - bottom });
};
const focusDockTab = (panel?: DockPanel): void => {
  const c = new AbortController();
  const cancel = (): void => {
    c.abort();
  };
  const opts = { capture: true, signal: c.signal };
  document.addEventListener("keydown", cancel, opts);
  document.addEventListener("pointerdown", cancel, opts);
  requestAnimationFrame(() => {
    const aborted = c.signal.aborted;
    c.abort();
    if (aborted) return;
    const ws = document.querySelector("[data-dock-workspace]");
    const tab =
      panel === undefined
        ? null
        : ws?.querySelector<HTMLElement>(
            `#flexlayout-tabbutton-${panel}, [data-tab-id="${panel}"]`,
          );
    (
      tab ??
      ws?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]') ??
      document.querySelector<HTMLElement>('[data-dock-trigger="add"]')
    )?.focus({ preventScroll: true });
  });
};
export const focusResearchSection = (
  target: Exclude<DockPanel, "overview" | "briefing"> | "daily-briefing",
  source?: EntityId,
  reveal?: () => void,
): void => {
  const focus = (): void => {
    const s = document.getElementById(
      source === undefined ? target : `${target}-${source}`,
    );
    if (s === null) return;
    if (source === undefined) {
      s.focus({ preventScroll: true });
      s.scrollIntoView({ block: "start" });
    } else revealNearest(s);
  };
  if (reveal === undefined) focus();
  else {
    reveal();
    requestAnimationFrame(focus);
  }
};
const subscribeLayout = (change: () => void): (() => void) => {
  const qs =
    typeof matchMedia === "function"
      ? dockProfileQueries.map(([, q]) => matchMedia(q))
      : [];
  qs.forEach((q) => {
    q.addEventListener("change", change);
  });
  return (): void => {
    qs.forEach((q) => {
      q.removeEventListener("change", change);
    });
  };
};
const readLayout = (): DockProfile =>
  typeof matchMedia === "function"
    ? (dockProfileQueries.find(([, q]) => matchMedia(q).matches)?.[0] ??
      "compact")
    : "compact";
export const useWindowLayout = (): DockProfile =>
  useSyncExternalStore(
    subscribeLayout,
    readLayout,
    (): DockProfile => "compact",
  );
export const preserveExcerptPosition = (
  next: "open" | "closed",
  activation: ExcerptActivation,
  change: (value: "open" | "closed") => void,
): void => {
  const trigger = document.getElementById(activation.trigger);
  const content = document.getElementById(
    trigger?.getAttribute("aria-controls") ?? "",
  );
  if (trigger === null || content === null) {
    change(next);
    return;
  }
  const scroller = scrollViewport(trigger);
  const initialScroll = scroller?.scrollTop ?? 0;
  const initialTop = trigger.getBoundingClientRect().top;
  const shown = content.querySelectorAll("li").length;
  change(next);
  requestAnimationFrame(() => {
    if (next === "open" && activation.input === "keyboard") {
      const item = Array.from(content.querySelectorAll("li")).at(shown);
      if (item !== undefined)
        revealNearest(
          item.querySelector<HTMLElement>('[role="link"], a[href]') ?? item,
        );
    } else if (scroller !== undefined)
      scroller.scrollTo({
        top:
          next === "open"
            ? initialScroll
            : scroller.scrollTop +
              (trigger.getBoundingClientRect().top - initialTop),
      });
  });
};
const readPref = (
  key: InputValue | ReturnType<typeof dockKey>,
): InputValue | undefined => {
  const v = parseInputValue(localStorage.getItem(key));
  return v.kind === "ok" ? v.value : undefined;
};
const writePref = (key: InputValue, value: InputValue): void => {
  localStorage.setItem(key, value);
};
const readDock = (p: DockProfile): Promise<DockSnapshot> =>
  loadDockProfile(p, () => decodeDockLayout(p, readPref));
const writeDock: DockSources["persist"] = (p, m) => {
  saveDockProfile(p, m, () => {
    localStorage.setItem(dockKey(p, "v2"), defaultStringifySearch(m.layout));
  });
};
export const useWidgetPreferences = (): ReturnType<typeof useAppearanceState> =>
  useAppearanceState({ read: readPref, write: writePref });
export const useDashboardDockPreferences = (): DockSources => {
  const profile = useWindowLayout();
  return {
    profile,
    initial: useInitialDock(profile, readDock),
    mode: typeof ResizeObserver === "function" ? "resizable" : "static",
    persist: writeDock,
    onFocusTab: focusDockTab,
  };
};
export const dragFloatGroup: FloatDrag = (drag, e) => {
  const node = e.target instanceof Element ? e.target : undefined;
  const frame = node?.closest(dockFloat.handle)?.closest(dockFloat.frame);
  const group = dockFloat
    .groups(drag.model)
    .find((c) => frame?.contains(c.getLayoutRef()) === true);
  if (drag.layoutHandle.current === null || group === undefined) return;
  document.addEventListener("dragend", drag.begin(group), { once: true });
  e.stopPropagation();
  drag.layoutHandle.current.moveTabWithDragAndDrop(e.nativeEvent, group);
};
export const dragDockPanel: PanelDrag = (drag, e) => {
  const layout = drag.layoutHandle.current;
  if (layout === null || drag.tab === undefined) return;
  layout.addTabWithDragAndDrop(e.nativeEvent, drag.tab, drag.onDrop);
  requestAnimationFrame(drag.onStart);
};
