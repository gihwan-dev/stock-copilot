import { QueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import {
  idleContextPicker,
  nextPickerPreview,
  parseEntityId,
  screenPx,
  spotlightScrollDelta,
  type ContextPickerHandlers,
  type ContextPickerSetter,
  type EntityId,
  type InspectorPoint,
} from "../lib";
import { paintInspectorCanvas } from "./canvasTheme";
import {
  markFallbackIfUnhandled,
  useApprovalMemoryState,
  useSignalDockState,
  useSpotlightState,
} from "./useCoreEvent";
const showEvent = "stock-copilot:show-signals";
const eventTokens = new WeakMap<Event, EntityId>();
const store = new QueryClient({
  defaultOptions: { queries: { gcTime: Infinity } },
});
const pointerKey = ["picker-pointer"] as const;
const guardKey = ["picker-guard"] as const;
const seqKey = ["signal-seq"] as const;
const abortOf = (c: Readonly<AbortController>): (() => void) => {
  return (): void => {
    c.abort();
  };
};
const nextToken = (): EntityId | undefined => {
  const n = (store.getQueryData<EntityId>(seqKey)?.length ?? 0) + 1;
  const p = parseEntityId(`sig-${n.toString()}`);
  if (p.kind !== "ok") return undefined;
  store.setQueryData<EntityId>(seqKey, p.value);
  return p.value;
};
const subscribeShow = (onToken: (token: EntityId) => void): (() => void) => {
  const c = new AbortController();
  const on = (e: Readonly<Event>): void => {
    const t = eventTokens.get(e) ?? nextToken();
    if (t !== undefined) onToken(t);
  };
  document.addEventListener(showEvent, on, { signal: c.signal });
  return abortOf(c);
};
export const showSignalCards = (): void => {
  const req = new Event(showEvent);
  const t = nextToken();
  if (t !== undefined) eventTokens.set(req, t);
  document.dispatchEvent(req);
  if (t !== undefined) markFallbackIfUnhandled(t);
};
export const useSignalCardRequests = (onShow: () => void): void => {
  useEffect(() => {
    const c = new AbortController();
    document.addEventListener(showEvent, onShow, { signal: c.signal });
    return abortOf(c);
  }, [onShow]);
};
export const useSignalDockRequests = (
  show: ((panel: "signals") => void) | undefined,
): void => {
  useSignalDockState(show, subscribeShow);
};
export const useApprovalRequestMemory = (): void => {
  useApprovalMemoryState(subscribeShow);
};
const revealSpotlight = (): void => {
  const card = document.querySelector("[data-spotlight]");
  const all =
    card === null
      ? []
      : Array.from(document.querySelectorAll("[data-scroll-viewport]"));
  const scroller = all.findLast(
    (n) => card !== null && n.contains(card) && n.scrollHeight > n.clientHeight,
  );
  if (card === null || scroller === undefined) return;
  const v = scroller.getBoundingClientRect();
  const act = card.querySelector("button:not([aria-expanded])");
  scroller.scrollBy({
    top: spotlightScrollDelta({
      viewTop: screenPx(v.top),
      viewBottom: screenPx(v.bottom),
      cardTop: screenPx(card.getBoundingClientRect().top),
      actionBottom:
        act === null ? undefined : screenPx(act.getBoundingClientRect().bottom),
    }),
  });
};
const spotlightHooks = {
  reveal: (): (() => void) => {
    const f = requestAnimationFrame(revealSpotlight);
    return (): void => {
      cancelAnimationFrame(f);
    };
  },
  afterFade: (onDone: () => void): (() => void) => {
    const t = setTimeout(onDone, 4000);
    return (): void => {
      clearTimeout(t);
    };
  },
};
export const useSignalSpotlight = (
  cards?: readonly { readonly proposal?: EntityId | undefined }[],
): EntityId | undefined => useSpotlightState(cards, spotlightHooks);
const cancelSel = "[data-context-picker-cancel]";
const blockSel =
  "[data-assistant-shell], [data-context-picker-hud], input, textarea, [contenteditable='true']";
const hitSel = (
  t: Readonly<EventTarget> | null,
  sel: typeof cancelSel | typeof blockSel,
): "yes" | "no" =>
  t instanceof Element && t.closest(sel) !== null ? "yes" : "no";
const stopEvt = (e: Readonly<Event>): void => {
  e.preventDefault();
  e.stopPropagation();
};
const enterPicker = (
  e: Readonly<MouseEvent>,
  cfg: {
    readonly sup: "suppress" | "none";
    readonly mode: "idle" | "picking";
    readonly set: ContextPickerSetter;
  },
): void => {
  if (
    !e.ctrlKey ||
    e.metaKey ||
    e.altKey ||
    hitSel(e.target, blockSel) === "yes"
  )
    return;
  stopEvt(e);
  if (cfg.mode !== "idle") return;
  store.setQueryData<"suppress" | "none">(guardKey, cfg.sup);
  store.setQueryData<InspectorPoint>(pointerKey, {
    x: screenPx(e.clientX),
    y: screenPx(e.clientY),
  });
  cfg.set({ mode: "picking", preview: undefined });
};
export const attachGlobalPicker = (
  mode: "idle" | "picking",
  set: ContextPickerSetter,
): (() => void) => {
  const c = new AbortController();
  const o = { capture: true, signal: c.signal };
  const onDown = (e: Readonly<MouseEvent>): void => {
    if (e.button === 0) enterPicker(e, { sup: "suppress", mode, set });
  };
  const onMenu = (e: Readonly<MouseEvent>): void => {
    enterPicker(e, { sup: "none", mode, set });
  };
  const onKey = (e: Readonly<KeyboardEvent>): void => {
    const combo =
      e.ctrlKey &&
      e.shiftKey &&
      !e.metaKey &&
      !e.altKey &&
      e.key.toLowerCase() === "c";
    if (!combo && !(mode === "picking" && e.key === "Escape")) return;
    stopEvt(e);
    set((cur) =>
      combo && cur.mode === "idle"
        ? { mode: "picking", preview: undefined }
        : idleContextPicker,
    );
  };
  document.addEventListener("mousedown", onDown, o);
  document.addEventListener("contextmenu", onMenu, o);
  document.addEventListener("keydown", onKey, o);
  return abortOf(c);
};
const onPickClick = (
  e: Readonly<MouseEvent>,
  h: ContextPickerHandlers,
): void => {
  if (hitSel(e.target, cancelSel) === "yes") return;
  stopEvt(e);
  if (store.getQueryData<"suppress" | "none">(guardKey) === "suppress") {
    store.setQueryData<"suppress" | "none">(guardKey, "none");
    return;
  }
  const q = h.quote({ x: screenPx(e.clientX), y: screenPx(e.clientY) });
  if (q !== undefined) h.announce(q);
  h.onPickerChange(idleContextPicker);
};
export const attachActivePicker = (h: ContextPickerHandlers): (() => void) => {
  const c = new AbortController();
  const o = { capture: true, signal: c.signal };
  const hover = (pt: InspectorPoint): void => {
    store.setQueryData<InspectorPoint>(pointerKey, pt);
    const hit = h.inspect(pt);
    paintInspectorCanvas({ pointer: pt, box: hit?.box });
    h.onPickerChange((cur) => nextPickerPreview(cur, hit?.preview));
  };
  const onMove = (e: Readonly<MouseEvent>): void => {
    hover({ x: screenPx(e.clientX), y: screenPx(e.clientY) });
  };
  const onDown = (e: Readonly<PointerEvent>): void => {
    store.setQueryData<"suppress" | "none">(guardKey, "none");
    if (hitSel(e.target, cancelSel) === "no") stopEvt(e);
  };
  const onClick = (e: Readonly<MouseEvent>): void => {
    onPickClick(e, h);
  };
  const repaint = (): void => {
    const p = store.getQueryData<InspectorPoint>(pointerKey);
    if (p !== undefined) hover(p);
  };
  document.addEventListener("pointermove", onMove, o);
  document.addEventListener("mousemove", onMove, o);
  document.addEventListener("pointerdown", onDown, o);
  document.addEventListener("click", onClick, o);
  document.addEventListener("scroll", repaint, o);
  const resize =
    typeof ResizeObserver === "function"
      ? new ResizeObserver(repaint)
      : undefined;
  resize?.observe(document.documentElement);
  const frame = requestAnimationFrame(repaint);
  return (): void => {
    cancelAnimationFrame(frame);
    c.abort();
    resize?.disconnect();
    store.setQueryData<"suppress" | "none">(guardKey, "none");
    store.setQueryData<InspectorPoint | undefined>(pointerKey, undefined);
    paintInspectorCanvas({});
  };
};
export const pinViewport = (vp: Readonly<HTMLElement>): (() => void) => {
  const end = (): void => {
    if ("scrollTo" in vp) vp.scrollTo({ top: vp.scrollHeight });
  };
  const mo =
    typeof MutationObserver === "function"
      ? new MutationObserver(end)
      : undefined;
  mo?.observe(vp, { childList: true, subtree: true, characterData: true });
  end();
  return (): void => {
    mo?.disconnect();
  };
};
