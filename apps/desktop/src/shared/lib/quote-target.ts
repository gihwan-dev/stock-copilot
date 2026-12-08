import {
  createContext,
  use,
  type DragEvent as ReactDragEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import type { GroupImperativeHandle } from "react-resizable-panels";
import {
  clampPanelShare,
  layoutPercent,
  panelShareText,
  type BrandError,
  type FreeText,
  type InputValue,
  type LayoutPercent,
  type PanelShare,
} from "./brand";
import type {
  ContextPreview,
  InspectorPoint,
  InspectorRect,
} from "./context-scope";
import type { DockPanel } from "./dock-panels";
import { floatTools, type FloatingChatRect } from "./floating-chat";
import type { Quote } from "./quote";
import { err, type Result } from "./result";

export type QuoteBusMessage =
  | { readonly kind: "quote"; readonly quote: Quote }
  | { readonly kind: "frame"; readonly panel: DockPanel };

export type ContextAttrName =
  | "aria-label"
  | "data-context-page"
  | "data-context-label"
  | "data-context-summary";

export type ClipboardResult = Result<
  InputValue,
  BrandError | { readonly kind: "clipboard-unavailable" | "clipboard-denied" }
>;

export type ContextPickerSnapshot = {
  readonly mode: "idle" | "picking";
  readonly preview: ContextPreview | undefined;
};

export type ContextPickerSetter = (
  update:
    | ContextPickerSnapshot
    | ((current: ContextPickerSnapshot) => ContextPickerSnapshot),
) => void;

export type ContextScopeHit = {
  readonly box: InspectorRect;
  readonly preview: ContextPreview;
};

export type InspectorScene = {
  readonly pointer?: InspectorPoint | undefined;
  readonly box?: InspectorRect | undefined;
};

export type ContextPickerHandlers = {
  readonly inspect: (point: InspectorPoint) => ContextScopeHit | undefined;
  readonly quote: (point: InspectorPoint) => Quote | undefined;
  readonly announce: (quote: Quote) => void;
  readonly onPickerChange: ContextPickerSetter;
};

export type QuoteRequestHooks = {
  readonly onQuote: (quote: Quote) => void;
  readonly onFrame: (panel: DockPanel) => void;
  readonly pickerMode?: "idle" | "picking";
  readonly onPickerChange?: ContextPickerSetter;
};

export type FloatHostControl = {
  readonly state: "open" | "closed";
  readonly hGroup: Readonly<GroupImperativeHandle> | null;
  readonly vGroup: Readonly<GroupImperativeHandle> | null;
};

const readAxis = (
  group: FloatHostControl["hGroup"],
  key:
    | "assistant-left"
    | "assistant-column"
    | "assistant-top"
    | "assistant-window",
): LayoutPercent | undefined => {
  const value = new Map(Object.entries(group?.getLayout() ?? {})).get(key);
  return value === undefined ? undefined : layoutPercent(value);
};

const clipErr: {
  readonly unavailable: ClipboardResult;
  readonly denied: ClipboardResult;
} = {
  unavailable: err({ kind: "clipboard-unavailable" }),
  denied: err({ kind: "clipboard-denied" }),
};

const preventComp = (
  kind: "input" | "chat",
  state: "idle" | "composing" | "ending",
): "yes" | "no" => (kind === "input" || state === "ending" ? "yes" : "no");

export const floatDrag = {
  tools: floatTools,
  shareText: panelShareText,
  clipErr,
  keys: {
    chat: "stock-copilot.chat-share",
    sheet: "stock-copilot.chat-sheet-share",
    rect: "stock-copilot.chat-float-layout",
    wide: "(min-width: 80rem)",
  },
  selectors: {
    focus:
      'input:not([type="hidden"]):not([disabled]),select:not([disabled]),textarea:not([disabled])',
    button: "button:not([disabled])",
    viewport: "[data-scroll-viewport]",
    win: "[data-assistant-shell] [data-assistant-window]",
    shell: "[data-assistant-shell]",
    skipDrag: "button, input, textarea, a, [role='button']",
    dragHandle: "[data-chat-drag-handle], header",
  },
  chartMove: (
    key: FreeText | undefined,
  ): "next" | "previous" | "first" | "last" | undefined =>
    key === undefined ? undefined : floatTools.chartMove(key),
  decideKey: (
    kind: "input" | "chat",
    state: "idle" | "composing" | "ending",
    flag: "other" | "comp" | "shift" | "enter",
  ): {
    readonly action: "commit" | "ignore";
    readonly prevent: "yes" | "no";
  } => {
    if (flag === "other" || (kind === "chat" && flag === "shift"))
      return { action: "ignore", prevent: "no" };
    if (flag === "comp" || state !== "idle")
      return { action: "ignore", prevent: preventComp(kind, state) };
    return {
      action: "commit",
      prevent: kind === "chat" ? "yes" : "no",
    };
  },
  decodeStored: (
    raw: FreeText | undefined,
    legacy: FreeText | undefined,
  ): FloatingChatRect =>
    floatTools.decode(
      raw,
      legacy === undefined
        ? undefined
        : clampPanelShare(legacy, floatTools.sheetBounds),
    ),
  sheetEntries: (
    next: FloatingChatRect,
  ): readonly (readonly [
    "stock-copilot.chat-float-layout" | "stock-copilot.chat-sheet-share",
    FreeText | PanelShare,
  ])[] => [
    ["stock-copilot.chat-float-layout", floatTools.encode(next)],
    ["stock-copilot.chat-sheet-share", panelShareText(next.width)],
  ],
  readRect: (
    host: FloatHostControl,
    fallback: FloatingChatRect,
  ): FloatingChatRect =>
    floatTools.merge(fallback, {
      left: readAxis(host.hGroup, "assistant-left"),
      width: readAxis(host.hGroup, "assistant-column"),
      top: readAxis(host.vGroup, "assistant-top"),
      height: readAxis(host.vGroup, "assistant-window"),
    }),
  nextAxes: (
    start: FloatingChatRect,
    dx: LayoutPercent,
    dy: LayoutPercent,
  ): ReturnType<typeof floatTools.toAxes> =>
    floatTools.toAxes(floatTools.shiftRatio(start, dx, dy)),
} as const;

export const idleContextPicker: ContextPickerSnapshot = {
  mode: "idle",
  preview: undefined,
};

export const nextPickerPreview = (
  current: ContextPickerSnapshot,
  preview: ContextPreview | undefined,
): ContextPickerSnapshot =>
  current.mode === "picking" &&
  current.preview?.path === preview?.path &&
  current.preview?.snippet === preview?.snippet
    ? current
    : { mode: "picking", preview };

export type ContextPickerControl = {
  readonly state: ContextPickerSnapshot;
  readonly toggle: () => void;
  readonly cancel: () => void;
};

export type QuoteTarget = {
  readonly over: (event: Readonly<ReactDragEvent<HTMLElement>>) => void;
  readonly drop: (event: Readonly<ReactDragEvent<HTMLElement>>) => void;
  readonly frameMenu: (event: Readonly<ReactMouseEvent<HTMLElement>>) => void;
  readonly picker?: ContextPickerControl;
};

const Context = createContext<QuoteTarget | undefined>(undefined);

export const quoteTargetScope = {
  Context,
  useTarget: (): QuoteTarget | undefined => use(Context),
} as const;
