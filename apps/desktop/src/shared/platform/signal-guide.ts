import { QueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import {
  contextTools,
  emptyFreeText,
  idleContextPicker,
  nextPickerPreview,
  parseEntityId,
  parseFreeText,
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
type ME = Readonly<MouseEvent>;
type AC = Readonly<AbortController>;
type Guard = "suppress" | "none";
const showEvent = "stock-copilot:show-signals";
const eventTokens = new WeakMap<Event, EntityId>();
const store = new QueryClient({
  defaultOptions: { queries: { gcTime: Infinity } },
});
const pointerKey = ["picker-pointer"] as const;
const guardKey = ["picker-guard"] as const;
const seqKey = ["signal-seq"] as const;
const abortOf =
  (c: Readonly<AbortController>): (() => void) =>
  (): void => {
    c.abort();
  };
const nextToken = (): EntityId | undefined => {
  const n = (store.getQueryData<EntityId>(seqKey)?.length ?? 0) + 1;
  const p = parseEntityId(`sig-${n.toString()}`);
  if (p.kind === "ok") store.setQueryData<EntityId>(seqKey, p.value);
  return p.kind === "ok" ? p.value : undefined;
};
const subscribeShow = (onToken: (token: EntityId) => void): (() => void) => {
  const c = new AbortController();
  document.addEventListener(
    showEvent,
    (e: Readonly<Event>): void => {
      const t = eventTokens.get(e) ?? nextToken();
      if (t !== undefined) onToken(t);
    },
    { signal: c.signal },
  );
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
  if (card === null) return;
  const scroller = Array.from(
    document.querySelectorAll("[data-scroll-viewport]"),
  ).findLast((n) => n.contains(card) && n.scrollHeight > n.clientHeight);
  if (scroller === undefined) return;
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
  e.stopImmediatePropagation();
};
const isPickerCombo = (e: Readonly<KeyboardEvent>): "yes" | "no" => {
  if (!e.ctrlKey || !e.shiftKey || e.metaKey || e.altKey) return "no";
  const [k, c] = [parseFreeText(e.key), parseFreeText(e.code)];
  const a = k.kind === "ok" ? k.value : emptyFreeText;
  return contextTools.isPickerKey(a, c.kind === "ok" ? c.value : emptyFreeText);
};
const guard = (): Guard | undefined => store.getQueryData<Guard>(guardKey);
const setGuard = (v: Guard): void => {
  store.setQueryData<Guard>(guardKey, v);
};
const pointOf = (e: ME): InspectorPoint => {
  const [x, y] = [screenPx(e.clientX), screenPx(e.clientY)];
  return { x, y };
};
const isCtrlOnly = (e: ME): "yes" | "no" =>
  e.ctrlKey && !e.metaKey && !e.altKey ? "yes" : "no";
const enterPicker = (e: ME, set: ContextPickerSetter): void => {
  if (isCtrlOnly(e) === "no" || hitSel(e.target, blockSel) === "yes") return;
  stopEvt(e);
  if (e.type !== "contextmenu") setGuard("suppress");
  store.setQueryData<InspectorPoint>(pointerKey, pointOf(e));
  set({ mode: "picking", preview: undefined });
};
export const attachGlobalPicker = (
  mode: "idle" | "picking",
  set: ContextPickerSetter,
): (() => void) => {
  const c = new AbortController();
  const o = { capture: true, signal: c.signal };
  const onDown = (e: ME): void => {
    if (mode === "idle" && (e.type === "contextmenu" || e.button === 0))
      enterPicker(e, set);
  };
  const onClick = (e: ME): void => {
    if (guard() !== "suppress") return;
    stopEvt(e);
    setGuard("none");
  };
  const onKey = (e: Readonly<KeyboardEvent>): void => {
    const combo = isPickerCombo(e) === "yes";
    if (!combo && !(mode === "picking" && e.key === "Escape")) return;
    stopEvt(e);
    set((cur) =>
      combo && cur.mode === "idle"
        ? { mode: "picking", preview: undefined }
        : idleContextPicker,
    );
  };
  (["pointerdown", "mousedown", "contextmenu"] as const).forEach((t) => {
    document.addEventListener(t, onDown, o);
  });
  document.addEventListener("click", onClick, o);
  document.addEventListener("keydown", onKey, o);
  return abortOf(c);
};
const onPickClick = (e: ME, h: ContextPickerHandlers, c: AC): void => {
  if (hitSel(e.target, cancelSel) === "yes") return;
  stopEvt(e);
  c.abort();
  const q = h.quote(pointOf(e));
  if (q !== undefined) h.announce(q);
  h.onPickerChange(idleContextPicker);
};
const pickEvts = ["pointerdown", "mousedown", "contextmenu", "click"] as const;
const onActiveEvt = (e: ME, h: ContextPickerHandlers, c: AC): void => {
  if (e.type === "pointerdown") setGuard("none");
  if (e.type === "click") onPickClick(e, h, c);
  else if (e.type === "contextmenu" && isCtrlOnly(e) === "yes") {
    if (guard() === "suppress") {
      setGuard("none");
      stopEvt(e);
    } else onPickClick(e, h, c);
  } else if (hitSel(e.target, cancelSel) === "no") stopEvt(e);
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
  const onMove = (e: ME): void => {
    const pt = pointOf(e);
    const prev = store.getQueryData<InspectorPoint>(pointerKey);
    if (prev?.x !== pt.x || prev.y !== pt.y) hover(pt);
  };
  const onEvt = (e: ME): void => {
    onActiveEvt(e, h, c);
  };
  const repaint = (): void => {
    const p = store.getQueryData<InspectorPoint>(pointerKey);
    if (p !== undefined) hover(p);
  };
  (["pointermove", "mousemove"] as const).forEach((t) => {
    document.addEventListener(t, onMove, o);
  });
  pickEvts.forEach((t) => {
    document.addEventListener(t, onEvt, o);
  });
  document.addEventListener("scroll", repaint, o);
  const ro =
    typeof ResizeObserver === "function"
      ? new ResizeObserver(repaint)
      : undefined;
  ro?.observe(document.documentElement);
  const frame = requestAnimationFrame(repaint);
  return (): void => {
    cancelAnimationFrame(frame);
    c.abort();
    ro?.disconnect();
    setGuard("none");
    store.setQueryData<InspectorPoint | undefined>(pointerKey, undefined);
    paintInspectorCanvas({});
  };
};
