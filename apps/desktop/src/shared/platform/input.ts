import {
  clampPanelShare,
  floatDrag as D,
  parseFreeText,
  parseInputValue,
  screenPx as px,
  type ClipboardResult as Clip,
  type FreeText,
  type PanelShare,
} from "../lib";
import {
  useEffect,
  useState,
  useSyncExternalStore,
  type ChangeEvent as Evt,
  type KeyboardEvent as RKey,
  type RefObject,
} from "react";
type Comp = "idle" | "composing" | "ending";
type Host = Parameters<typeof D.readRect>[0];
type Edge = Parameters<typeof D.stepMove>[1];
type Size = { readonly asPercentage: number | PanelShare };
type SheetArg =
  Size | { readonly rect: ReturnType<typeof D.readRect>; readonly host?: Host };
type RK<T> = Readonly<RKey<T>>;
type KIn = RK<HTMLInputElement>;
type KTa = RK<HTMLTextAreaElement>;
type PE = Readonly<PointerEvent>;
type G = readonly [Host, Edge, Readonly<AbortSignal>];
type Stop = (() => void) | undefined;
type Fol = "pinned" | "free";
const { keys: K, selectors: S, tools: T } = D;
const abortOf =
  (c: Readonly<AbortController>): (() => void) =>
  (): void => {
    c.abort();
  };
const doc = (): Document | undefined =>
  typeof document === "undefined" ? undefined : document;
const opt = (v: string | null | undefined): FreeText | undefined => {
  const p = parseFreeText(v);
  return p.kind === "ok" ? p.value : undefined;
};
const safely = (fn: () => void): void => {
  new Promise<void>((r) => {
    fn();
    r();
  }).catch((): void => undefined);
};
const ck = (
  e: KIn | KTa,
  c: Comp,
  k: "input" | "chat",
): "commit" | "ignore" => {
  const raw: { readonly keyCode: RKey["keyCode"] } = e.nativeEvent;
  const r = D.keyDecision(k, c, [
    e.key === "Enter" ? "yes" : "no",
    e.nativeEvent.isComposing || raw.keyCode === 229 ? "yes" : "no",
    e.shiftKey ? "yes" : "no",
  ]);
  if (r.prevent === "yes") e.preventDefault();
  return r.action;
};
export const inputEventValue = (
  e: Readonly<Evt<HTMLInputElement | HTMLSelectElement>>,
): ReturnType<typeof parseInputValue> => parseInputValue(e.currentTarget.value);
export const inputCommit = (e: KIn, c: Comp = "idle"): "commit" | "ignore" =>
  ck(e, c, "input");
export const pasteInputValue = (fn: (r: Clip) => void): void => {
  const s = ((): Clipboard | undefined => navigator.clipboard)();
  if (s === undefined) fn(D.clipErr.unavailable);
  else
    s.readText().then(
      (v): void => {
        fn(parseInputValue(v.trim()));
      },
      (): void => {
        fn(D.clipErr.denied);
      },
    );
};
export const focusDialogInput = (
  r: Readonly<RefObject<HTMLDivElement | null>>,
): void => {
  const p = r.current;
  const f = p?.querySelector<HTMLElement>(S.focus);
  (f ?? p?.querySelector<HTMLElement>(S.button) ?? p)?.focus();
};
export const chartNavigation = (
  e: RK<HTMLButtonElement>,
): "next" | "previous" | "first" | "last" | "ignore" => {
  const m = D.chartMove(opt(e.key));
  if (m === undefined) return "ignore";
  e.preventDefault();
  return m;
};
export const chatEventValue = (
  e: Readonly<Evt<HTMLTextAreaElement>>,
): ReturnType<typeof parseFreeText> => parseFreeText(e.currentTarget.value);
export const chatCommit = (e: KTa, c: Comp): "commit" | "ignore" =>
  ck(e, c, "chat");
export const shellDismiss = (e: RK<HTMLDivElement>): "dismiss" | "ignore" => {
  if (e.key !== "Escape") return "ignore";
  e.preventDefault();
  return "dismiss";
};
export const chatPanelLimits = T.chatLimits;
const mq = (): MediaQueryList | undefined =>
  typeof matchMedia === "function" ? matchMedia(K.wide) : undefined;
const subWide = (fn: () => void): (() => void) => {
  const c = new AbortController();
  mq()?.addEventListener("change", fn, { signal: c.signal });
  return abortOf(c);
};
export const panelSupport = (): "resizable" | "static" =>
  typeof ResizeObserver === "function" ? "resizable" : "static";
const readWide = (): "resizable" | "static" =>
  panelSupport() === "resizable" && mq()?.matches === true
    ? "resizable"
    : "static";
export const useShellResize = (): "resizable" | "static" =>
  useSyncExternalStore(subWide, readWide, (): "static" => "static");
export const initialChatShare = (): PanelShare =>
  D.initialShare(px(doc()?.documentElement.clientWidth ?? 232));
const write: Parameters<typeof D.makeStore>[0]["write"] = (entries) => {
  safely(() => {
    entries.forEach(([k, v]) => {
      if (v === undefined) localStorage.removeItem(k);
      else localStorage.setItem(k, v);
    });
  });
};
const get = (k: string): FreeText | undefined =>
  opt(typeof localStorage === "undefined" ? null : localStorage.getItem(k));
const st = D.makeStore({ get, write, initialChat: initialChatShare });
export const readChatShare = st.readChat;
export const saveChatShare = (s: Size): void => {
  if (typeof s.asPercentage === "string" || s.asPercentage > 0)
    write([[K.chat, clampPanelShare(s.asPercentage, T.chatBounds)]]);
};
export const sheetLimits = { ...T.limits, readRect: st.readRect } as const;
export const readSheetShare = st.readSheet;
const setAxes = (h: Host, a: ReturnType<typeof T.toAxes>): void => {
  h.hGroup?.setLayout(a.h);
  h.vGroup?.setLayout(a.v);
};
export const saveSheetShare = (s: SheetArg): void => {
  if ("rect" in s) {
    if (s.host !== undefined) setAxes(s.host, T.toAxes(s.rect));
    st.saveRect(s.rect);
  } else st.saveWidth(clampPanelShare(s.asPercentage, T.sheetBounds));
};
export const clearChatShare = st.clearChat;
const vp = (id: string, f: Fol, set: (n: Fol) => void): Stop => {
  const el = doc()?.getElementById(id)?.querySelector<HTMLElement>(S.viewport);
  if (el === null || el === undefined) return undefined;
  const c = new AbortController();
  const on = (): void => {
    set(D.followState(px(el.scrollHeight - el.scrollTop - el.clientHeight)));
  };
  el.addEventListener("scroll", on, { passive: true, signal: c.signal });
  if (f !== "pinned") return abortOf(c);
  const end = (): void => {
    if ("scrollTo" in el) el.scrollTo({ top: el.scrollHeight });
  };
  const mo =
    typeof MutationObserver === "function" ? new MutationObserver(end) : null;
  mo?.observe(el, { childList: true, subtree: true, characterData: true });
  end();
  return (): void => {
    c.abort();
    mo?.disconnect();
  };
};
const ed = (t: Readonly<EventTarget> | null, d?: "d"): Edge | undefined => {
  if (!(t instanceof Element)) return undefined;
  const attr = t.closest(S.resizeHandle)?.getAttribute(S.resizeAttr);
  const e = D.parseEdge(opt(attr));
  if (e !== undefined || d !== "d") return e;
  return t.closest(S.skipDrag) === null && t.closest(S.dragHandle) !== null
    ? "move"
    : undefined;
};
const run = (e: PE, b: Readonly<DOMRect>, g: G): void => {
  e.preventDefault();
  const [host, edge, parent] = g;
  const [bw, bh] = [px(b.width), px(b.height)];
  const start = D.readRect(host, st.readRect());
  const [ac, moved] = [new AbortController(), new AbortController()];
  const o = { signal: ac.signal };
  const cap = e.target instanceof Element ? e.target : null;
  if (edge !== "move" && cap instanceof HTMLElement) cap.focus();
  safely(() => {
    cap?.setPointerCapture(e.pointerId);
  });
  const end = (): void => {
    if (ac.signal.aborted) return;
    ac.abort();
    safely(() => {
      cap?.releasePointerCapture(e.pointerId);
    });
    if (moved.signal.aborted) st.saveRect(D.readRect(host, st.readRect()));
  };
  const onMove = (m: PE): void => {
    const [dx, dy] = [px(m.clientX - e.clientX), px(m.clientY - e.clientY)];
    if (m.buttons === 0) end();
    else if (dx !== 0 || dy !== 0) {
      moved.abort();
      setAxes(host, D.stepMove(start, edge, [dx, dy, bw, bh]));
    }
  };
  document.addEventListener("pointermove", onMove, o);
  D.endEvents.forEach((t) => {
    document.addEventListener(t, end, o);
  });
  if (typeof addEventListener === "function") addEventListener("blur", end, o);
  parent.addEventListener("abort", end, o);
};
const drag = (hGroup: Host["hGroup"], vGroup: Host["vGroup"]): Stop => {
  const win = doc()?.querySelector<HTMLElement>(S.win) ?? null;
  const frame = win?.closest<HTMLElement>(S.shell) ?? null;
  if (frame === null || win === null) return undefined;
  const host: Host = { state: "open", hGroup, vGroup };
  const ac = new AbortController();
  const o = { signal: ac.signal };
  const onDown = (e: PE): void => {
    const b = frame.getBoundingClientRect();
    if (e.button !== 0 || b.width <= 0 || b.height <= 0) return;
    const edge = ed(e.target, "d");
    if (edge !== undefined) run(e, b, [host, edge, ac.signal]);
  };
  const onKey = (e: Readonly<KeyboardEvent>): void => {
    const b = frame.getBoundingClientRect();
    const [w, h, k] = [px(b.width), px(b.height), opt(e.key)];
    const next = D.keyStep(host, st.readRect(), [ed(e.target), k, w, h]);
    if (next === undefined) return;
    e.preventDefault();
    saveSheetShare({ rect: next, host });
  };
  win.addEventListener("pointerdown", onDown, o);
  win.addEventListener("keydown", onKey, o);
  return abortOf(ac);
};
export const useFollowEnd = (id: string, m: "end" | "none", o?: Host): void => {
  const [f, setF] = useState<Fol>("pinned");
  useEffect(() => (m === "end" ? vp(id, f, setF) : undefined), [id, m, f]);
  const [h, v] = o?.state === "open" ? [o.hGroup, o.vGroup] : [null, null];
  useEffect(() => (h !== null && v !== null ? drag(h, v) : undefined), [h, v]);
};
