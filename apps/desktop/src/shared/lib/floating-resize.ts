import {
  layoutDelta,
  layoutPercent,
  type FreeText,
  type LayoutDelta,
  type LayoutPercent,
  type ScreenPx,
} from "./brand";
import { floatTools, type FloatingChatRect } from "./floating-chat";

export type ResizeEdge = "left" | "right" | "top" | "bottom";
export type ContainerBounds = {
  readonly width: ScreenPx;
  readonly height: ScreenPx;
};
export type ResizeGesture = {
  readonly edge: ResizeEdge | "move";
  readonly dx: ScreenPx;
  readonly dy: ScreenPx;
  readonly bounds: ContainerBounds;
};

const keyStep = 5;

const clampPercent = (
  value: LayoutPercent,
  range: { readonly min: LayoutPercent; readonly max: LayoutPercent },
): LayoutPercent => {
  if (value < range.min) return range.min;
  if (value > range.max) return range.max;
  return value;
};

const minSpan = (
  bounds: { readonly min: LayoutPercent; readonly max: LayoutPercent },
  px: { readonly minPx: ScreenPx; readonly sizePx: ScreenPx },
): LayoutPercent => {
  const fromPx =
    px.sizePx > 0 ? layoutPercent((px.minPx / px.sizePx) * 100) : bounds.min;
  return clampPercent(fromPx, bounds);
};

const resizeHorizontal = (
  start: FloatingChatRect,
  cfg: {
    readonly edge: "left" | "right";
    readonly dx: LayoutDelta;
    readonly widthPx: ScreenPx;
  },
): FloatingChatRect => {
  const minW = minSpan(floatTools.widthBounds, {
    minPx: floatTools.minPx.width,
    sizePx: cfg.widthPx,
  });
  const maxAllowed = floatTools.widthBounds.max;
  if (cfg.edge === "left") {
    const right = layoutPercent(start.left + start.width);
    const maxW = layoutPercent(Math.max(minW, Math.min(maxAllowed, right)));
    const width = clampPercent(layoutPercent(start.width - cfg.dx), {
      min: minW,
      max: maxW,
    });
    const left = clampPercent(layoutPercent(right - width), {
      min: layoutPercent(0),
      max: layoutPercent(100 - width),
    });
    return { ...start, left, width };
  }
  const maxW = layoutPercent(
    Math.max(minW, Math.min(maxAllowed, 100 - start.left)),
  );
  const width = clampPercent(layoutPercent(start.width + cfg.dx), {
    min: minW,
    max: maxW,
  });
  return { ...start, width };
};

const resizeVertical = (
  start: FloatingChatRect,
  cfg: {
    readonly edge: "top" | "bottom";
    readonly dy: LayoutDelta;
    readonly heightPx: ScreenPx;
  },
): FloatingChatRect => {
  const minH = minSpan(floatTools.heightBounds, {
    minPx: floatTools.minPx.height,
    sizePx: cfg.heightPx,
  });
  const maxAllowed = floatTools.heightBounds.max;
  if (cfg.edge === "top") {
    const bottom = layoutPercent(start.top + start.height);
    const maxH = layoutPercent(Math.max(minH, Math.min(maxAllowed, bottom)));
    const height = clampPercent(layoutPercent(start.height - cfg.dy), {
      min: minH,
      max: maxH,
    });
    const top = clampPercent(layoutPercent(bottom - height), {
      min: layoutPercent(0),
      max: layoutPercent(100 - height),
    });
    return { ...start, top, height };
  }
  const maxH = layoutPercent(
    Math.max(minH, Math.min(maxAllowed, 100 - start.top)),
  );
  const height = clampPercent(layoutPercent(start.height + cfg.dy), {
    min: minH,
    max: maxH,
  });
  return { ...start, height };
};

const resizeFloatingRect = (
  start: FloatingChatRect,
  args: {
    readonly edge: ResizeEdge;
    readonly dxPercent: LayoutDelta;
    readonly dyPercent: LayoutDelta;
    readonly bounds: ContainerBounds;
  },
): FloatingChatRect =>
  args.edge === "left" || args.edge === "right"
    ? resizeHorizontal(start, {
        edge: args.edge,
        dx: args.dxPercent,
        widthPx: args.bounds.width,
      })
    : resizeVertical(start, {
        edge: args.edge,
        dy: args.dyPercent,
        heightPx: args.bounds.height,
      });

const keyDelta = (
  axis: "horizontal" | "vertical",
  key: FreeText,
): LayoutDelta | undefined => {
  if (key === "Home") return layoutDelta(-100);
  if (key === "End") return layoutDelta(100);
  if (axis === "horizontal") {
    if (key === "ArrowLeft") return layoutDelta(-keyStep);
    if (key === "ArrowRight") return layoutDelta(keyStep);
    return undefined;
  }
  if (key === "ArrowUp") return layoutDelta(-keyStep);
  if (key === "ArrowDown") return layoutDelta(keyStep);
  return undefined;
};

export const keyResizeRect = (
  start: FloatingChatRect,
  args: {
    readonly edge: ResizeEdge;
    readonly key: FreeText | undefined;
    readonly bounds: ContainerBounds;
  },
): FloatingChatRect | undefined => {
  if (args.key === undefined) return undefined;
  const axis =
    args.edge === "left" || args.edge === "right" ? "horizontal" : "vertical";
  const step = keyDelta(axis, args.key);
  if (step === undefined) return undefined;
  return resizeFloatingRect(start, {
    edge: args.edge,
    dxPercent: axis === "horizontal" ? step : layoutDelta(0),
    dyPercent: axis === "vertical" ? step : layoutDelta(0),
    bounds: args.bounds,
  });
};

export const parseResizeEdge = (
  raw: FreeText | undefined,
): ResizeEdge | undefined => {
  if (raw === "left") return "left";
  if (raw === "right") return "right";
  if (raw === "top") return "top";
  if (raw === "bottom") return "bottom";
  return undefined;
};

export const gestureRect = (
  start: FloatingChatRect,
  gesture: ResizeGesture,
): FloatingChatRect => {
  const dxPercent = layoutDelta(
    gesture.bounds.width > 0 ? (gesture.dx / gesture.bounds.width) * 100 : 0,
  );
  const dyPercent = layoutDelta(
    gesture.bounds.height > 0 ? (gesture.dy / gesture.bounds.height) * 100 : 0,
  );
  if (gesture.edge === "move")
    return floatTools.shift(start, { dxPercent, dyPercent });
  return resizeFloatingRect(start, {
    edge: gesture.edge,
    dxPercent,
    dyPercent,
    bounds: gesture.bounds,
  });
};
