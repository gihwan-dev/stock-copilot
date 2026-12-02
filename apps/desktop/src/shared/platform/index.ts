import {
  ContextMenuBuilder,
  showPopupMenu,
  type ILayoutProps,
} from "flexlayout-react";
import {
  dockFloat,
  dockProfileQueries,
  parseInputValue,
  type FloatDrag,
  type PanelDrag,
  type DockSources,
  type InputValue,
  type DockSnapshot,
  type DockPanel,
  type DockProfile,
  type EntityId,
  type ExcerptActivation,
} from "../lib";
import {
  dockKey,
  decodeDockLayout,
  loadDockProfile,
  saveDockProfile,
  useAppearanceState,
  useInitialDock,
} from "./detach";
import { defaultStringifySearch } from "@tanstack/react-router";
import { useSyncExternalStore, type ReactElement } from "react";
import { createRoot } from "react-dom/client";

export { detach, useDockPersistence, applyDockAction } from "./detach";
export { useCoreEvent, useNavigationEvent } from "./useCoreEvent";
export const mountApp = (app: Readonly<ReactElement>): void => {
  const container = document.getElementById("root");
  if (container !== null) createRoot(container).render(app);
};
export {
  readCanvasTheme,
  useCanvasChartTheme,
  useColorScheme,
} from "./canvasTheme";
const scrollViewport = (target: Readonly<Element>): Element | undefined =>
  Array.from(document.querySelectorAll("[data-scroll-viewport]")).findLast(
    (node) => node.contains(target) && node.scrollHeight > node.clientHeight,
  );

const revealNearest = (target: Readonly<HTMLElement>): void => {
  target.focus({ preventScroll: true });
  const scroller = scrollViewport(target);
  if (scroller === undefined) {
    target.scrollIntoView({ block: "nearest" });
    return;
  }
  const viewport = scroller.getBoundingClientRect();
  const item = target.getBoundingClientRect();
  const margin = 16;
  const top = Math.max(0, viewport.top) + margin;
  const bottom =
    Math.min(document.documentElement.clientHeight, viewport.bottom) - margin;
  if (item.top < top) scroller.scrollBy({ top: item.top - top });
  else if (item.bottom > bottom)
    scroller.scrollBy({ top: item.bottom - bottom });
};

const focusDockTab = (panel?: DockPanel): void => {
  const interaction = new AbortController();
  const cancel = (): void => {
    interaction.abort();
  };
  const options = { capture: true, signal: interaction.signal };
  document.addEventListener("keydown", cancel, options);
  document.addEventListener("pointerdown", cancel, options);
  requestAnimationFrame(() => {
    const interrupted = interaction.signal.aborted;
    interaction.abort();
    if (interrupted) return;
    const workspace = document.querySelector("[data-dock-workspace]");
    const tab =
      panel === undefined
        ? null
        : workspace?.querySelector<HTMLElement>(
            `#flexlayout-tabbutton-${panel}, [data-tab-id="${panel}"]`,
          );
    const fallback = workspace?.querySelector<HTMLElement>(
      '[role="tab"][aria-selected="true"]',
    );
    const trigger = document.querySelector<HTMLElement>(
      '[data-dock-trigger="add"]',
    );
    (tab ?? fallback ?? trigger)?.focus({ preventScroll: true });
  });
};

export const focusResearchSection = (
  target: Exclude<DockPanel, "overview" | "briefing"> | "daily-briefing",
  source?: EntityId,
  reveal?: () => void,
): void => {
  const focus = (): void => {
    const section = document.getElementById(
      source === undefined ? target : `${target}-${source}`,
    );
    if (section === null) return;
    if (source === undefined) {
      section.focus({ preventScroll: true });
      section.scrollIntoView({ block: "start" });
    } else revealNearest(section);
  };
  if (reveal === undefined) focus();
  else {
    reveal();
    requestAnimationFrame(focus);
  }
};

const subscribeLayout = (change: () => void): (() => void) => {
  const queries =
    typeof matchMedia === "function"
      ? dockProfileQueries.map(([, query]) => matchMedia(query))
      : [];
  queries.forEach((query) => {
    query.addEventListener("change", change);
  });
  return (): void => {
    queries.forEach((query) => {
      query.removeEventListener("change", change);
    });
  };
};

const readLayout = (): DockProfile =>
  typeof matchMedia === "function"
    ? (dockProfileQueries.find(([, query]) => matchMedia(query).matches)?.[0] ??
      "compact")
    : "compact";

export const useWindowLayout = (): DockProfile =>
  useSyncExternalStore(
    subscribeLayout,
    readLayout,
    (): DockProfile => "compact",
  );

const focusNewExcerpt = (item: Readonly<HTMLLIElement> | undefined): void => {
  if (item === undefined) return;
  const citation = item.querySelector<HTMLElement>('[role="link"], a[href]');
  revealNearest(citation ?? item);
};

export const preserveExcerptPosition = (
  next: "open" | "closed",
  activation: ExcerptActivation,
  change: (value: "open" | "closed") => void,
): void => {
  const trigger = document.getElementById(activation.trigger);
  const controlled = trigger?.getAttribute("aria-controls");
  const content = document.getElementById(controlled ?? "");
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
      focusNewExcerpt(Array.from(content.querySelectorAll("li")).at(shown));
    } else if (scroller !== undefined) {
      const relativeTop = trigger.getBoundingClientRect().top - initialTop;
      scroller.scrollTo({
        top: next === "open" ? initialScroll : scroller.scrollTop + relativeTop,
      });
    }
  });
};

const readLocalPreference = (
  key: InputValue | ReturnType<typeof dockKey>,
): InputValue | undefined => {
  const value = parseInputValue(localStorage.getItem(key));
  return value.kind === "ok" ? value.value : undefined;
};
const writeLocalPreference = (key: InputValue, value: InputValue): void => {
  localStorage.setItem(key, value);
};

const readDockLayout = (profile: DockProfile): Promise<DockSnapshot> =>
  loadDockProfile(profile, () =>
    decodeDockLayout(profile, readLocalPreference),
  );
const writeDockLayout: DockSources["persist"] = (profile, model) => {
  saveDockProfile(profile, model, () => {
    localStorage.setItem(
      dockKey(profile, "v2"),
      defaultStringifySearch(model.layout),
    );
  });
};
export const useWidgetPreferences = (): ReturnType<typeof useAppearanceState> =>
  useAppearanceState({
    read: readLocalPreference,
    write: writeLocalPreference,
  });
export const useDashboardDockPreferences = (): DockSources => {
  const profile = useWindowLayout();
  const initial = useInitialDock(profile, readDockLayout);
  return {
    profile,
    initial,
    mode: typeof ResizeObserver === "function" ? "resizable" : "static",
    persist: writeDockLayout,
    onFocusTab: focusDockTab,
  };
};
export const showDockMenu: NonNullable<ILayoutProps["onContextMenu"]> = (
  node,
  event,
) => {
  event.preventDefault();
  event.stopPropagation();
  const container = node.getLayoutRef();
  if (container === null) return;
  showPopupMenu({
    container,
    anchor: { x: event.clientX, y: event.clientY },
    items: new ContextMenuBuilder(node).addStandard().build(),
    onClose: (): void => undefined,
  });
};

export const dragFloatGroup: FloatDrag = (drag, event) => {
  const node = event.target instanceof Element ? event.target : undefined;
  const frame = node?.closest(dockFloat.handle)?.closest(dockFloat.frame);
  const group = dockFloat
    .groups(drag.model)
    .find((candidate) => frame?.contains(candidate.getLayoutRef()) === true);
  document.addEventListener("dragend", drag.begin(group), { once: true });
  if (drag.layoutHandle.current === null || group === undefined) return;
  event.stopPropagation();
  drag.layoutHandle.current.moveTabWithDragAndDrop(event.nativeEvent, group);
};
export const dragDockPanel: PanelDrag = (drag, event) => {
  const layout = drag.layoutHandle.current;
  if (layout === null || drag.tab === undefined) return;
  layout.addTabWithDragAndDrop(event.nativeEvent, drag.tab, drag.onDrop);
  requestAnimationFrame(drag.onStart);
};
