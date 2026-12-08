import {
  clampPanelShare,
  floatDrag as D,
  layoutPercent,
  parseFreeText,
  parseInputValue,
  type ClipboardResult,
  type FloatHostControl,
  type FloatingChatRect,
  type FreeText,
  type PanelShare,
} from "../lib";
import {
  useEffect,
  useState,
  useSyncExternalStore,
  type ChangeEvent,
  type KeyboardEvent,
  type RefObject,
} from "react";
type Comp = "idle" | "composing" | "ending";
type Follow = "pinned" | "free";
type Size = { readonly asPercentage: number | PanelShare };
type KeyEvt = Readonly<KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>>;
type Cleanup = (() => void) | undefined;
const { keys: K, selectors: S, tools: T } = D;
const doc = (): Document | undefined =>
  typeof document === "undefined" ? undefined : document;
const optText = (v: string | null): FreeText | undefined => {
  const p = parseFreeText(v);
  return p.kind === "ok" ? p.value : undefined;
};
const keyFlag = (e: KeyEvt): "other" | "comp" | "shift" | "enter" => {
  if (e.key !== "Enter") return "other";
  const raw: { readonly keyCode: KeyboardEvent["keyCode"] } = e.nativeEvent;
  if (e.nativeEvent.isComposing || raw.keyCode === 229) return "comp";
  return e.shiftKey ? "shift" : "enter";
};
const commitKey = (
  e: KeyEvt,
  c: Comp,
  k: "input" | "chat",
): "commit" | "ignore" => {
  const r = D.decideKey(k, c, keyFlag(e));
  if (r.prevent === "yes") e.preventDefault();
  return r.action;
};
export const inputEventValue = (
  e: Readonly<ChangeEvent<HTMLInputElement | HTMLSelectElement>>,
): ReturnType<typeof parseInputValue> => parseInputValue(e.currentTarget.value);
export const inputCommit = (
  e: Readonly<KeyboardEvent<HTMLInputElement>>,
  c: Comp = "idle",
): "commit" | "ignore" => commitKey(e, c, "input");
const clip = (): Clipboard | undefined => navigator.clipboard;
export const pasteInputValue = (fn: (r: ClipboardResult) => void): void => {
  const s = clip();
  if (s === undefined) fn(D.clipErr.unavailable);
  else
    s.readText().then(
      (raw): void => {
        fn(parseInputValue(raw.trim()));
      },
      (): void => {
        fn(D.clipErr.denied);
      },
    );
};
export const focusDialogInput = (
  ref: Readonly<RefObject<HTMLDivElement | null>>,
): void => {
  const p = ref.current;
  (
    p?.querySelector<HTMLElement>(S.focus) ??
    p?.querySelector<HTMLElement>(S.button) ??
    p
  )?.focus();
};
export const chartNavigation = (
  e: Readonly<KeyboardEvent<HTMLButtonElement>>,
): "next" | "previous" | "first" | "last" | "ignore" => {
  const m = D.chartMove(optText(e.key));
  if (m === undefined) return "ignore";
  e.preventDefault();
  return m;
};
export const chatEventValue = (
  e: Readonly<ChangeEvent<HTMLTextAreaElement>>,
): ReturnType<typeof parseFreeText> => parseFreeText(e.currentTarget.value);
export const chatCommit = (
  e: Readonly<KeyboardEvent<HTMLTextAreaElement>>,
  c: Comp,
): "commit" | "ignore" => commitKey(e, c, "chat");
export const shellDismiss = (
  e: Readonly<KeyboardEvent<HTMLDivElement>>,
): "dismiss" | "ignore" => {
  if (e.key !== "Escape") return "ignore";
  e.preventDefault();
  return "dismiss";
};
export const chatPanelLimits = T.chatLimits;
const wide = (): MediaQueryList | undefined =>
  typeof matchMedia === "function" ? matchMedia(K.wide) : undefined;
const subWide = (fn: () => void): (() => void) => {
  const m = wide();
  m?.addEventListener("change", fn);
  return (): void => {
    m?.removeEventListener("change", fn);
  };
};
export const panelSupport = (): "resizable" | "static" =>
  typeof ResizeObserver === "function" ? "resizable" : "static";
const readWide = (): "resizable" | "static" =>
  panelSupport() === "resizable" && wide()?.matches === true
    ? "resizable"
    : "static";
export const useShellResize = (): "resizable" | "static" =>
  useSyncExternalStore(subWide, readWide, (): "static" => "static");
export const initialChatShare = (): PanelShare => {
  const w = (doc()?.documentElement.clientWidth ?? 232) - 232;
  return clampPanelShare(w > 0 ? (384 / w) * 100 : 33, T.chatBounds);
};
const write = (entries: readonly (readonly [string, string?])[]): void => {
  if (typeof localStorage !== "undefined")
    new Promise<void>((r) => {
      entries.forEach(([k, v]) => {
        if (v === undefined) localStorage.removeItem(k);
        else localStorage.setItem(k, v);
      });
      r();
    }).catch((): void => undefined);
};
const getItem = (k: string): string | null =>
  typeof localStorage === "undefined" ? null : localStorage.getItem(k);
export const readChatShare = (): PanelShare =>
  clampPanelShare(getItem(K.chat) ?? initialChatShare(), T.chatBounds);
export const saveChatShare = (s: Size): void => {
  if (typeof s.asPercentage === "string" || s.asPercentage > 0)
    write([[K.chat, clampPanelShare(s.asPercentage, T.chatBounds)]]);
};
const readRect = (): FloatingChatRect =>
  D.decodeStored(optText(getItem(K.rect)), optText(getItem(K.sheet)));
export const sheetLimits = { ...T.limits, readRect } as const;
export const readSheetShare = (): PanelShare => D.shareText(readRect().width);
export const saveSheetShare = (
  s: Size | { readonly rect: FloatingChatRect },
): void => {
  const n =
    "rect" in s
      ? T.clamp(s.rect)
      : T.nextWidth(readRect(), clampPanelShare(s.asPercentage, T.sheetBounds));
  write(D.sheetEntries(n));
};
export const clearChatShare = (): void => {
  write([[K.chat]]);
};
const pinVp = (vp: Readonly<HTMLElement>): (() => void) => {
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
const attachVp = (id: string, f: Follow, set: (n: Follow) => void): Cleanup => {
  const vp = doc()?.getElementById(id)?.querySelector<HTMLElement>(S.viewport);
  if (vp === null || vp === undefined) return undefined;
  const c = new AbortController();
  const on = (): void => {
    const gap = vp.scrollHeight - vp.scrollTop - vp.clientHeight;
    set(gap <= 48 ? "pinned" : "free");
  };
  vp.addEventListener("scroll", on, { passive: true, signal: c.signal });
  const stop = f === "pinned" ? pinVp(vp) : undefined;
  return (): void => {
    c.abort();
    stop?.();
  };
};
const runDrag = (
  e: Readonly<PointerEvent>,
  b: Readonly<DOMRect>,
  host: FloatHostControl,
): void => {
  e.preventDefault();
  const start = D.readRect(host, readRect());
  const ac = new AbortController();
  const sig = { signal: ac.signal };
  const end = (): void => {
    ac.abort();
    saveSheetShare({ rect: D.readRect(host, readRect()) });
  };
  const move = (m: Readonly<PointerEvent>): void => {
    const l = D.nextAxes(
      start,
      layoutPercent((m.clientX - e.clientX) / b.width),
      layoutPercent((m.clientY - e.clientY) / b.height),
    );
    host.hGroup?.setLayout(l.h);
    host.vGroup?.setLayout(l.v);
  };
  document.addEventListener("pointermove", move, sig);
  document.addEventListener("pointerup", end, sig);
  document.addEventListener("pointercancel", end, sig);
};
const attachDrag = (host: FloatHostControl): Cleanup => {
  const win = doc()?.querySelector<HTMLElement>(S.win) ?? null;
  const frame = win?.closest<HTMLElement>(S.shell) ?? null;
  if (frame === null || win === null) return undefined;
  const ac = new AbortController();
  const onDown = (e: Readonly<PointerEvent>): void => {
    const b = frame.getBoundingClientRect();
    if (b.width <= 0 || b.height <= 0 || e.button !== 0) return;
    const el = e.target instanceof Element ? e.target : null;
    if (el?.closest(S.skipDrag) === null && el.closest(S.dragHandle) !== null)
      runDrag(e, b, host);
  };
  win.addEventListener("pointerdown", onDown, { signal: ac.signal });
  return (): void => {
    ac.abort();
  };
};
export const useFollowEnd = (
  id: string,
  mode: "end" | "none",
  host?: FloatHostControl,
): void => {
  const [follow, setFollow] = useState<Follow>("pinned");
  useEffect(
    () => (mode === "end" ? attachVp(id, follow, setFollow) : undefined),
    [id, mode, follow],
  );
  const h = host?.state === "open" ? host.hGroup : null;
  const v = host?.state === "open" ? host.vGroup : null;
  useEffect(
    () =>
      h !== null && v !== null
        ? attachDrag({ state: "open", hGroup: h, vGroup: v })
        : undefined,
    [h, v],
  );
};
