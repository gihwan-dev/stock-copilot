import { screenPx, type ScreenPx } from "./brand";
import type { InspectorPoint, InspectorRect } from "./context-scope";

export type CanvasSegment = readonly [ScreenPx, ScreenPx, ScreenPx, ScreenPx];

export type InspectorPaintPlan = {
  readonly box: InspectorRect | undefined;
  readonly lines: readonly CanvasSegment[];
  readonly corners: readonly CanvasSegment[];
  readonly dot: InspectorPoint | undefined;
};

const rectEdges = (rect: InspectorRect): readonly CanvasSegment[] => {
  const { left: x, top: y, width: w, height: h } = rect;
  const r = screenPx(x + w);
  const b = screenPx(y + h);
  return [
    [x, y, r, y],
    [r, y, r, b],
    [r, b, x, b],
    [x, b, x, y],
  ];
};

const crosshairSegments = (
  x: ScreenPx,
  y: ScreenPx,
  density: ScreenPx,
): readonly CanvasSegment[] => {
  const gap = 4 * density;
  const arm = 14 * density;
  return [
    [screenPx(x - arm), y, screenPx(x - gap), y],
    [screenPx(x + gap), y, screenPx(x + arm), y],
    [x, screenPx(y - arm), x, screenPx(y - gap)],
    [x, screenPx(y + gap), x, screenPx(y + arm)],
  ];
};

const cornerSegments = (
  rect: InspectorRect,
  density: ScreenPx,
): readonly CanvasSegment[] => {
  const { left: x, top: y, width: w, height: h } = rect;
  const c = Math.min(10 * density, w / 3, h / 3);
  const right = screenPx(x + w);
  const bottom = screenPx(y + h);
  return [
    [x, screenPx(y + c), x, y],
    [x, y, screenPx(x + c), y],
    [screenPx(right - c), y, right, y],
    [right, y, right, screenPx(y + c)],
    [x, screenPx(bottom - c), x, bottom],
    [x, bottom, screenPx(x + c), bottom],
    [screenPx(right - c), bottom, right, bottom],
    [right, bottom, right, screenPx(bottom - c)],
  ];
};

export const buildInspectorPlan = (
  origin: InspectorPoint,
  density: ScreenPx,
  scene: {
    readonly pointer?: InspectorPoint | undefined;
    readonly box?: InspectorRect | undefined;
  },
): InspectorPaintPlan => {
  const box: InspectorRect | undefined =
    scene.box === undefined
      ? undefined
      : {
          left: screenPx((scene.box.left - origin.x) * density),
          top: screenPx((scene.box.top - origin.y) * density),
          width: screenPx(scene.box.width * density),
          height: screenPx(scene.box.height * density),
        };
  const dot: InspectorPoint | undefined =
    scene.pointer === undefined
      ? undefined
      : {
          x: screenPx((scene.pointer.x - origin.x) * density),
          y: screenPx((scene.pointer.y - origin.y) * density),
        };
  return {
    box,
    lines: [
      ...(box === undefined ? [] : rectEdges(box)),
      ...(dot === undefined ? [] : crosshairSegments(dot.x, dot.y, density)),
    ],
    corners: box === undefined ? [] : cornerSegments(box, density),
    dot,
  };
};

export const spotlightScrollDelta = (metrics: {
  readonly viewTop: ScreenPx;
  readonly viewBottom: ScreenPx;
  readonly cardTop: ScreenPx;
  readonly actionBottom?: ScreenPx | undefined;
}): ScreenPx => {
  const top = metrics.cardTop - metrics.viewTop - 16;
  const over =
    metrics.actionBottom === undefined
      ? Math.min(0, top)
      : metrics.actionBottom - metrics.viewBottom + 16;
  return screenPx(over > top ? over : Math.min(Math.max(0, over), top));
};
