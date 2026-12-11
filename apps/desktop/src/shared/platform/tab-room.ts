import { useEffect, useLayoutEffect, useState, type RefObject } from "react";
import {
  dockLoadingPace,
  dockTabMeasure,
  revealedDockLoading,
  nextDockTabRoom,
  screenPx as px,
  type DockLoadingReveal,
  type DockTabMeasure,
  type DockTabRoom,
  type DockWidgetLoading,
} from "../lib";

type Bar = { readonly strip: HTMLElement; readonly tabs: Element };
const tabBar = ".flexlayout__tabset_tabbar_outer";
const tabStrip = ".flexlayout__tabset_tabbar_inner";

const findBar = (slot: Readonly<HTMLElement>): Bar | undefined => {
  const strip = slot.closest(tabBar)?.querySelector<HTMLElement>(tabStrip);
  const tabs = strip?.firstElementChild;
  return strip === null ||
    strip === undefined ||
    tabs === null ||
    tabs === undefined
    ? undefined
    : { strip, tabs };
};

const measureRoom = (
  slot: Readonly<HTMLElement>,
  bar: Readonly<Bar>,
  prev: DockTabMeasure,
): DockTabMeasure =>
  nextDockTabRoom(
    prev,
    px(slot.offsetWidth),
    px(bar.strip.clientWidth + slot.offsetWidth - bar.tabs.scrollWidth),
  );

export const useTabRoom = (
  slotRef: Readonly<RefObject<HTMLElement | null>>,
  report?: (room: DockTabRoom | undefined) => void,
): DockTabRoom => {
  const [measure, setMeasure] = useState<DockTabMeasure>(dockTabMeasure);
  useLayoutEffect(() => {
    const slot = slotRef.current;
    const bar = slot === null ? undefined : findBar(slot);
    if (slot === null || bar === undefined) return undefined;
    if (typeof ResizeObserver !== "function") return undefined;
    const check = (): void => {
      setMeasure((prev) => measureRoom(slot, bar, prev));
    };
    check();
    const observer = new ResizeObserver(check);
    [slot.closest(tabBar) ?? bar.strip, bar.strip, bar.tabs].forEach((n) => {
      observer.observe(n);
    });
    return (): void => {
      observer.disconnect();
    };
  }, [slotRef]);
  useLayoutEffect(() => {
    if (report === undefined) return undefined;
    report(measure.room);
    return (): void => {
      report(undefined);
    };
  }, [report, measure.room]);
  return measure.room;
};

const reachable = (node: Readonly<Element>): HTMLElement | undefined =>
  node instanceof HTMLElement &&
  node.tabIndex >= 0 &&
  node.getAttribute("disabled") === null
    ? node
    : undefined;

const neighbour = (slot: Readonly<HTMLElement>): HTMLElement | undefined => {
  const siblings = [...(slot.parentElement?.children ?? [])];
  const at = siblings.indexOf(slot);
  const after = siblings.slice(at + 1).map(reachable);
  const before = siblings.slice(0, at).map(reachable);
  return (
    after.find((node) => node !== undefined) ??
    before.findLast((node) => node !== undefined)
  );
};

export const useFocusHandoff = (
  badgeRef: Readonly<RefObject<HTMLElement | null>>,
): void => {
  useLayoutEffect(() => {
    const badge = badgeRef.current;
    return (): void => {
      const slot = badge?.parentElement;
      if (
        badge === null ||
        slot === null ||
        slot === undefined ||
        badge.ownerDocument.activeElement !== badge
      )
        return;
      neighbour(slot)?.focus();
    };
  }, [badgeRef]);
};

type Phase = DockWidgetLoading["phase"];

const after = (
  ms: (typeof dockLoadingPace)[keyof typeof dockLoadingPace],
  done: () => void,
): (() => void) => {
  const t = setTimeout(done, ms);
  return (): void => {
    clearTimeout(t);
  };
};

export const useLoadingReveal = (phase: Phase): Phase => {
  const [reveal, setReveal] = useState<DockLoadingReveal>("hidden");
  if (reveal === "settled" && phase === "idle") setReveal("hidden");
  const waiting =
    reveal === "hidden" && phase === "fetching" ? "waiting" : "still";
  useEffect(() => {
    if (waiting === "still") return undefined;
    return after(dockLoadingPace.revealMs, () => {
      setReveal("fresh");
    });
  }, [waiting]);
  useEffect(() => {
    if (reveal !== "fresh") return undefined;
    return after(dockLoadingPace.holdMs, () => {
      setReveal("settled");
    });
  }, [reveal]);
  return revealedDockLoading(reveal, phase);
};
