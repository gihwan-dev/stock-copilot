import {
  clampPanelShare,
  emptyFreeText,
  err,
  floatTools,
  panelShareText,
  parseFreeText,
  parseInputValue,
  type BrandError,
  type ClipboardResult,
  type FloatHostControl,
  type FloatingChatRect,
  type FreeText,
  type InputValue,
  type PanelShare,
  type Result,
} from "../lib";
import {
  useSyncExternalStore,
  type ChangeEvent,
  type KeyboardEvent,
  type RefObject,
} from "react";
import { attachFloatWindowDrag } from "./canvasTheme";
import { pinViewport } from "./signal-guide";
import { useFlagEffect, useFollowEffect } from "./useCoreEvent";

export const inputEventValue = (
  e: Readonly<ChangeEvent<HTMLInputElement | HTMLSelectElement>>,
): Result<InputValue, BrandError> => parseInputValue(e.currentTarget.value);
const legacyComp = (e: {
  readonly keyCode: KeyboardEvent["keyCode"];
}): "yes" | "no" => (e.keyCode === 229 ? "yes" : "no");
const isComp = (
  e: Readonly<KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>>,
  c: "idle" | "composing" | "ending",
): "yes" | "no" =>
  e.nativeEvent.isComposing ||
  legacyComp(e.nativeEvent) === "yes" ||
  c !== "idle"
    ? "yes"
    : "no";
const commitKey = (
  e: Readonly<KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>>,
  c: "idle" | "composing" | "ending",
  kind: "input" | "chat",
): "commit" | "ignore" => {
  if (e.key !== "Enter" || (kind === "chat" && e.shiftKey)) return "ignore";
  if (isComp(e, c) === "yes") {
    if (kind === "input" || c === "ending") e.preventDefault();
    return "ignore";
  }
  if (kind === "chat") e.preventDefault();
  return "commit";
};
export const inputCommit = (
  e: Readonly<KeyboardEvent<HTMLInputElement>>,
  c: "idle" | "composing" | "ending" = "idle",
): "commit" | "ignore" => commitKey(e, c, "input");
const clip = (): Clipboard | undefined => navigator.clipboard;
export const pasteInputValue = (
  receive: (r: ClipboardResult) => void,
): void => {
  const s = clip();
  if (s === undefined) {
    receive(err({ kind: "clipboard-unavailable" }));
    return;
  }
  s.readText().then(
    (raw): void => {
      receive(parseInputValue(raw.trim()));
    },
    (): void => {
      receive(err({ kind: "clipboard-denied" }));
    },
  );
};
export const focusDialogInput = (
  ref: Readonly<RefObject<HTMLDivElement | null>>,
): void => {
  const p = ref.current;
  const sel =
    'input:not([type="hidden"]):not([disabled]),select:not([disabled]),textarea:not([disabled])';
  (
    p?.querySelector<HTMLElement>(sel) ??
    p?.querySelector<HTMLElement>("button:not([disabled])") ??
    p
  )?.focus();
};
export const chartNavigation = (
  e: Readonly<KeyboardEvent<HTMLButtonElement>>,
): "next" | "previous" | "first" | "last" | "ignore" => {
  const k = parseFreeText(e.key);
  const m = k.kind === "ok" ? floatTools.chartMove(k.value) : undefined;
  if (m === undefined) return "ignore";
  e.preventDefault();
  return m;
};
export const chatEventValue = (
  e: Readonly<ChangeEvent<HTMLTextAreaElement>>,
): Result<FreeText, BrandError> => parseFreeText(e.currentTarget.value);
export const chatCommit = (
  e: Readonly<KeyboardEvent<HTMLTextAreaElement>>,
  c: "idle" | "composing" | "ending",
): "commit" | "ignore" => commitKey(e, c, "chat");
export const shellDismiss = (
  e: Readonly<KeyboardEvent<HTMLDivElement>>,
): "dismiss" | "ignore" => {
  if (e.key !== "Escape") return "ignore";
  e.preventDefault();
  return "dismiss";
};
const K = {
  chat: "stock-copilot.chat-share",
  sheet: "stock-copilot.chat-sheet-share",
  rect: "stock-copilot.chat-float-layout",
  wide: "(min-width: 80rem)",
} as const;
export const chatPanelLimits = floatTools.chatLimits;
const subWide = (fn: () => void): (() => void) => {
  const m = typeof matchMedia === "function" ? matchMedia(K.wide) : undefined;
  m?.addEventListener("change", fn);
  return (): void => {
    m?.removeEventListener("change", fn);
  };
};
export const panelSupport = (): "resizable" | "static" =>
  typeof ResizeObserver === "function" ? "resizable" : "static";
const readWide = (): "resizable" | "static" =>
  panelSupport() === "resizable" &&
  typeof matchMedia === "function" &&
  matchMedia(K.wide).matches
    ? "resizable"
    : "static";
export const useShellResize = (): "resizable" | "static" =>
  useSyncExternalStore(subWide, readWide, (): "static" => "static");
export const initialChatShare = (): PanelShare => {
  const w =
    typeof document === "undefined"
      ? 0
      : document.documentElement.clientWidth - 232;
  return clampPanelShare(w > 0 ? (384 / w) * 100 : 33, floatTools.chatBounds);
};
const writeStore = (fn: (s: Storage) => void): void => {
  if (typeof localStorage !== "undefined")
    new Promise<void>((r) => {
      fn(localStorage);
      r();
    }).catch((): void => undefined);
};
const getItem = (k: string): string | null =>
  typeof localStorage === "undefined" ? null : localStorage.getItem(k);
export const readChatShare = (): PanelShare =>
  clampPanelShare(getItem(K.chat) ?? initialChatShare(), floatTools.chatBounds);
export const saveChatShare = (size: {
  readonly asPercentage: number | PanelShare;
}): void => {
  if (typeof size.asPercentage === "string" || size.asPercentage > 0)
    writeStore((s) => {
      s.setItem(
        K.chat,
        clampPanelShare(size.asPercentage, floatTools.chatBounds),
      );
    });
};
const readRect = (): FloatingChatRect => {
  const r = parseFreeText(getItem(K.rect));
  const w = getItem(K.sheet);
  return floatTools.decode(
    r.kind === "ok" ? r.value : undefined,
    w === null ? undefined : clampPanelShare(w, floatTools.sheetBounds),
  );
};
export const sheetLimits = { ...floatTools.limits, readRect } as const;
export const readSheetShare = (): PanelShare =>
  panelShareText(readRect().width);
export const saveSheetShare = (
  size:
    | { readonly asPercentage: number | PanelShare }
    | { readonly rect: FloatingChatRect },
): void => {
  const next =
    "rect" in size
      ? floatTools.clamp(size.rect)
      : floatTools.nextWidth(
          readRect(),
          clampPanelShare(size.asPercentage, floatTools.sheetBounds),
        );
  writeStore((s) => {
    s.setItem(K.rect, floatTools.encode(next));
    s.setItem(K.sheet, panelShareText(next.width));
  });
};
export const clearChatShare = (): void => {
  writeStore((s) => {
    s.removeItem(K.chat);
  });
};
const attachVp = (
  id: string,
  follow: "pinned" | "free",
  set: (next: "pinned" | "free") => void,
): (() => void) | undefined => {
  const vp =
    typeof document === "undefined"
      ? null
      : (document
          .getElementById(id)
          ?.querySelector<HTMLElement>("[data-scroll-viewport]") ?? null);
  if (vp === null) return undefined;
  const c = new AbortController();
  const on = (): void => {
    set(
      vp.scrollHeight - vp.scrollTop - vp.clientHeight <= 48
        ? "pinned"
        : "free",
    );
  };
  vp.addEventListener("scroll", on, { passive: true, signal: c.signal });
  const stopPin = follow === "pinned" ? pinViewport(vp) : undefined;
  return (): void => {
    c.abort();
    stopPin?.();
  };
};
const commitRect = (rect: FloatingChatRect): void => {
  saveSheetShare({ rect });
};
export const useFollowEnd = (
  id: string,
  mode: "end" | "none",
  host?: FloatHostControl,
): void => {
  const p = parseFreeText(id);
  const key = p.kind === "ok" ? p.value : emptyFreeText;
  useFollowEffect(key, (f, set) =>
    mode === "end" ? attachVp(id, f, set) : undefined,
  );
  const open =
    host?.state === "open" && host.hGroup !== null && host.vGroup !== null;
  useFlagEffect(open ? "yes" : "no", key, () =>
    host === undefined
      ? undefined
      : attachFloatWindowDrag({
          ...host,
          fallback: readRect,
          commit: commitRect,
        }),
  );
};
