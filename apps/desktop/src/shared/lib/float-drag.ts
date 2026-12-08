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
  type ScreenPx,
} from "./brand";
import { floatTools, type FloatingChatRect } from "./floating-chat";
import {
  gestureRect,
  keyResizeRect,
  parseResizeEdge,
  type ResizeEdge,
  type ResizeGesture,
} from "./floating-resize";
import { err, type Result } from "./result";

export type ClipboardResult = Result<
  InputValue,
  BrandError | { readonly kind: "clipboard-unavailable" | "clipboard-denied" }
>;

export type FloatHostControl = {
  readonly state: "open" | "closed";
  readonly hGroup: Readonly<GroupImperativeHandle> | null;
  readonly vGroup: Readonly<GroupImperativeHandle> | null;
};

type StorageKey =
  | "stock-copilot.chat-share"
  | "stock-copilot.chat-sheet-share"
  | "stock-copilot.chat-float-layout";

type StoreIo = {
  readonly get: (k: StorageKey) => FreeText | undefined;
  readonly write: (
    entries: readonly (readonly [
      StorageKey,
      FreeText | PanelShare | undefined,
    ])[],
  ) => void;
  readonly initialChat: () => PanelShare;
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

const syncHost = (
  host: FloatHostControl,
  cur: FloatingChatRect,
): FloatingChatRect => {
  const next = readRectFromHost(host, cur);
  return next.left === cur.left &&
    next.width === cur.width &&
    next.top === cur.top &&
    next.height === cur.height
    ? cur
    : next;
};

const edgeValue = (rect: FloatingChatRect, edge: ResizeEdge): LayoutPercent => {
  if (edge === "left") return layoutPercent(Math.round(rect.left));
  if (edge === "right") return layoutPercent(Math.round(rect.width));
  if (edge === "top") return layoutPercent(Math.round(rect.top));
  return layoutPercent(Math.round(rect.height));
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

const readRectFromHost = (
  host: FloatHostControl,
  fallback: FloatingChatRect,
): FloatingChatRect =>
  floatTools.merge(fallback, {
    left: readAxis(host.hGroup, "assistant-left"),
    width: readAxis(host.hGroup, "assistant-column"),
    top: readAxis(host.vGroup, "assistant-top"),
    height: readAxis(host.vGroup, "assistant-window"),
  });

const sheetEntries = (
  next: FloatingChatRect,
): readonly (readonly [
  "stock-copilot.chat-float-layout" | "stock-copilot.chat-sheet-share",
  FreeText | PanelShare,
])[] => [
  ["stock-copilot.chat-float-layout", floatTools.encode(next)],
  ["stock-copilot.chat-sheet-share", panelShareText(next.width)],
];

const makeStore = (
  io: StoreIo,
): {
  readonly readChat: () => PanelShare;
  readonly readRect: () => FloatingChatRect;
  readonly readSheet: () => PanelShare;
  readonly saveRect: (rect: FloatingChatRect) => void;
  readonly saveWidth: (share: PanelShare) => void;
  readonly clearChat: () => void;
} => {
  const readRect = (): FloatingChatRect => {
    const legacy = io.get("stock-copilot.chat-sheet-share");
    return floatTools.decode(
      io.get("stock-copilot.chat-float-layout"),
      legacy === undefined
        ? undefined
        : clampPanelShare(legacy, floatTools.sheetBounds),
    );
  };
  return {
    readChat: (): PanelShare =>
      clampPanelShare(
        io.get("stock-copilot.chat-share") ?? io.initialChat(),
        floatTools.chatBounds,
      ),
    readRect,
    readSheet: (): PanelShare => panelShareText(readRect().width),
    saveRect: (rect): void => {
      io.write(sheetEntries(floatTools.clamp(rect)));
    },
    saveWidth: (share): void => {
      io.write(sheetEntries(floatTools.nextWidth(readRect(), share)));
    },
    clearChat: (): void => {
      io.write([["stock-copilot.chat-share", undefined]]);
    },
  };
};

export const floatDrag = {
  tools: floatTools,
  makeStore,
  clipErr,
  keys: {
    chat: "stock-copilot.chat-share",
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
    resizeHandle: "[data-assistant-resize]",
    resizeAttr: "data-assistant-resize",
  },
  endEvents: ["pointerup", "pointercancel", "lostpointercapture"] as const,
  chartMove: (
    key: FreeText | undefined,
  ): "next" | "previous" | "first" | "last" | undefined =>
    key === undefined ? undefined : floatTools.chartMove(key),
  keyDecision: (
    kind: "input" | "chat",
    state: "idle" | "composing" | "ending",
    evt: readonly ["yes" | "no", "yes" | "no", "yes" | "no"],
  ): {
    readonly action: "commit" | "ignore";
    readonly prevent: "yes" | "no";
  } => {
    if (evt[0] === "no" || (kind === "chat" && evt[2] === "yes"))
      return { action: "ignore", prevent: "no" };
    if (evt[1] === "yes" || state !== "idle")
      return { action: "ignore", prevent: preventComp(kind, state) };
    return { action: "commit", prevent: kind === "chat" ? "yes" : "no" };
  },
  initialShare: (clientWidth: ScreenPx): PanelShare => {
    const w = clientWidth - 232;
    return clampPanelShare(w > 0 ? (384 / w) * 100 : 33, floatTools.chatBounds);
  },
  followState: (gap: ScreenPx): "pinned" | "free" =>
    gap <= 48 ? "pinned" : "free",
  readRect: readRectFromHost,
  syncHost,
  edgeValue,
  parseEdge: parseResizeEdge,
  stepMove: (
    start: FloatingChatRect,
    edge: ResizeGesture["edge"],
    m: readonly [ScreenPx, ScreenPx, ScreenPx, ScreenPx],
  ): ReturnType<typeof floatTools.toAxes> =>
    floatTools.toAxes(
      gestureRect(start, {
        edge,
        dx: m[0],
        dy: m[1],
        bounds: { width: m[2], height: m[3] },
      }),
    ),
  keyStep: (
    host: FloatHostControl,
    fb: FloatingChatRect,
    arg: readonly [
      ResizeGesture["edge"] | undefined,
      FreeText | undefined,
      ScreenPx,
      ScreenPx,
    ],
  ): FloatingChatRect | undefined =>
    arg[0] === undefined || arg[0] === "move" || arg[2] <= 0 || arg[3] <= 0
      ? undefined
      : keyResizeRect(readRectFromHost(host, fb), {
          edge: arg[0],
          key: arg[1],
          bounds: { width: arg[2], height: arg[3] },
        }),
} as const;
