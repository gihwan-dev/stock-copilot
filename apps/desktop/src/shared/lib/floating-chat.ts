import {
  clampPanelShare,
  emptyFreeText,
  layoutPercent,
  panelShareText,
  parseFreeText,
  screenPx,
  type FreeText,
  type LayoutDelta,
  type LayoutPercent,
  type PanelShare,
} from "./brand";
export type FloatingChatRect = {
  readonly left: LayoutPercent;
  readonly width: LayoutPercent;
  readonly top: LayoutPercent;
  readonly height: LayoutPercent;
};
type FloatingAxisLayout = {
  readonly start: LayoutPercent;
  readonly middle: LayoutPercent;
  readonly end: LayoutPercent;
};
const sheetLimits = {
  id: "assistant-column",
  minSize: 448,
  maxSize: "85",
  minHeight: 480,
} as const;
const sheetMinPx = {
  width: screenPx(sheetLimits.minSize),
  height: screenPx(sheetLimits.minHeight),
} as const;
const chatShareBounds = { min: 25, max: 50, initial: 33 } as const;
const sheetShareBounds = { min: 20, max: 85, initial: 50 } as const;
const heightShareBounds = {
  min: layoutPercent(35),
  max: layoutPercent(100),
} as const;
const widthShareBounds = {
  min: layoutPercent(20),
  max: layoutPercent(85),
} as const;
const chatLimits = {
  min: clampPanelShare(25, chatShareBounds),
  max: clampPanelShare(50, chatShareBounds),
} as const;
const chartMoveFor = (
  key: FreeText,
): "next" | "previous" | "first" | "last" | undefined => {
  if (key === "ArrowRight" || key === "ArrowDown") return "next";
  if (key === "ArrowLeft" || key === "ArrowUp") return "previous";
  if (key === "Home") return "first";
  if (key === "End") return "last";
  return undefined;
};
const defaultFloatingRect: FloatingChatRect = {
  left: layoutPercent(50),
  width: layoutPercent(50),
  top: layoutPercent(3),
  height: layoutPercent(92),
};
const limits = {
  minWidth: 20,
  maxWidth: 85,
  minHeight: 35,
  maxHeight: 100,
} as const;
const roundTenth = (value: LayoutPercent): LayoutPercent =>
  layoutPercent(Math.round(value * 10) / 10);
const bound = (
  value: LayoutPercent,
  range: { readonly min: LayoutPercent; readonly max: LayoutPercent },
): LayoutPercent => {
  if (!Number.isFinite(value)) return range.min;
  if (value < range.min) return range.min;
  if (value > range.max) return range.max;
  return roundTenth(value);
};
const clampFloatingRect = (rect: FloatingChatRect): FloatingChatRect => {
  const width = bound(rect.width, widthShareBounds);
  const height = bound(rect.height, heightShareBounds);
  return {
    left: bound(rect.left, {
      min: layoutPercent(0),
      max: layoutPercent(100 - width),
    }),
    width,
    top: bound(rect.top, {
      min: layoutPercent(0),
      max: layoutPercent(100 - height),
    }),
    height,
  };
};
const axisLayout = (
  start: LayoutPercent,
  middle: LayoutPercent,
): FloatingAxisLayout => ({
  start,
  middle,
  end: roundTenth(layoutPercent(Math.max(0, 100 - start - middle))),
});
const horizontalAxis = (rect: FloatingChatRect): FloatingAxisLayout => {
  const safe = clampFloatingRect(rect);
  return axisLayout(safe.left, safe.width);
};
const verticalAxis = (rect: FloatingChatRect): FloatingAxisLayout => {
  const safe = clampFloatingRect(rect);
  return axisLayout(safe.top, safe.height);
};
const toFloatLayouts = (
  rect: FloatingChatRect,
): {
  readonly h: {
    readonly "assistant-left": LayoutPercent;
    readonly "assistant-column": LayoutPercent;
    readonly "assistant-right": LayoutPercent;
  };
  readonly v: {
    readonly "assistant-top": LayoutPercent;
    readonly "assistant-window": LayoutPercent;
    readonly "assistant-bottom": LayoutPercent;
  };
} => {
  const h = horizontalAxis(rect);
  const v = verticalAxis(rect);
  return {
    h: {
      "assistant-left": h.start,
      "assistant-column": h.middle,
      "assistant-right": h.end,
    },
    v: {
      "assistant-top": v.start,
      "assistant-window": v.middle,
      "assistant-bottom": v.end,
    },
  };
};
const shiftFloatingRect = (
  rect: FloatingChatRect,
  delta: {
    readonly dxPercent: LayoutDelta;
    readonly dyPercent: LayoutDelta;
  },
): FloatingChatRect =>
  clampFloatingRect({
    left: layoutPercent(rect.left + delta.dxPercent),
    width: rect.width,
    top: layoutPercent(rect.top + delta.dyPercent),
    height: rect.height,
  });
const parseNumberPart = (
  raw: FreeText | undefined,
): LayoutPercent | undefined => {
  if (raw === undefined || raw.trim() === "") return undefined;
  const parsed = Number(raw);
  return Number.isFinite(parsed) ? layoutPercent(parsed) : undefined;
};
const encodeFloatingRect = (rect: FloatingChatRect): FreeText => {
  const s = clampFloatingRect(rect);
  const raw = [s.left, s.width, s.top, s.height].map(panelShareText).join(",");
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : emptyFreeText;
};
const parseTuple = (
  raw: FreeText | undefined,
): FloatingChatRect | undefined => {
  if (raw === undefined || raw.trim() === "") return undefined;
  const segments = raw.split(",");
  if (segments.length !== 4) return undefined;
  const [left, width, top, height] = segments.flatMap((part) => {
    const p = parseFreeText(part);
    const n = p.kind === "ok" ? parseNumberPart(p.value) : undefined;
    return n === undefined ? [] : [n];
  });
  return left === undefined ||
    width === undefined ||
    top === undefined ||
    height === undefined
    ? undefined
    : clampFloatingRect({ left, width, top, height });
};
const fromLegacyWidth = (
  legacyWidth: PanelShare | undefined,
): FloatingChatRect => {
  const numeric = legacyWidth === undefined ? undefined : Number(legacyWidth);
  if (numeric === undefined || !Number.isFinite(numeric))
    return defaultFloatingRect;
  const safeWidth = bound(layoutPercent(numeric), {
    min: layoutPercent(limits.minWidth),
    max: layoutPercent(limits.maxWidth),
  });
  return clampFloatingRect({
    ...defaultFloatingRect,
    left: layoutPercent(100 - safeWidth),
    width: safeWidth,
  });
};
const decodeFloatingRect = (
  raw: FreeText | undefined,
  legacyWidth?: PanelShare,
): FloatingChatRect => parseTuple(raw) ?? fromLegacyWidth(legacyWidth);
const mergeFloatingRect = (
  base: FloatingChatRect,
  patch: {
    readonly left?: LayoutPercent | undefined;
    readonly width?: LayoutPercent | undefined;
    readonly top?: LayoutPercent | undefined;
    readonly height?: LayoutPercent | undefined;
  },
): FloatingChatRect =>
  clampFloatingRect({
    left: patch.left ?? base.left,
    width: patch.width ?? base.width,
    top: patch.top ?? base.top,
    height: patch.height ?? base.height,
  });
const nextSheetRect = (
  base: FloatingChatRect,
  width: PanelShare,
): FloatingChatRect =>
  clampFloatingRect({ ...base, width: layoutPercent(Number(width)) });
export const floatTools = {
  limits: sheetLimits,
  minPx: sheetMinPx,
  chatLimits,
  chatBounds: chatShareBounds,
  sheetBounds: sheetShareBounds,
  widthBounds: widthShareBounds,
  heightBounds: heightShareBounds,
  chartMove: chartMoveFor,
  defaultRect: defaultFloatingRect,
  clamp: clampFloatingRect,
  horizontal: horizontalAxis,
  vertical: verticalAxis,
  toAxes: toFloatLayouts,
  shift: shiftFloatingRect,
  encode: encodeFloatingRect,
  decode: decodeFloatingRect,
  merge: mergeFloatingRect,
  nextWidth: nextSheetRect,
} as const;
