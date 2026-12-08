import {
  parseCanvasColor,
  parseFreeText,
  screenPx,
  type CanvasColor,
  type ChartCoordinate,
  type EntityId,
  type FreeText,
  type ScreenPx,
} from "./brand";
import { buildInspectorPlan, type CanvasSegment } from "./inspector-geometry";

const candleTokenNames = [
  "--color-surface",
  "--color-line",
  "--color-ink-muted",
  "--color-up",
  "--color-down",
  "--color-focus-ring",
] as const;

export type CandleThemePalette = {
  readonly surface: CanvasColor;
  readonly grid: CanvasColor;
  readonly axisText: CanvasColor;
  readonly rising: CanvasColor;
  readonly falling: CanvasColor;
  readonly flat: CanvasColor;
  readonly focus: CanvasColor;
};

export type CanvasCandleMark = {
  readonly id: EntityId;
  readonly x: ChartCoordinate;
  readonly span: ChartCoordinate;
  readonly wickTop: ChartCoordinate;
  readonly wickBottom: ChartCoordinate;
  readonly bodyTop: ChartCoordinate;
  readonly bodyBottom: ChartCoordinate;
  readonly direction: "up" | "down" | "flat";
};

export type CandleCanvasScene = {
  readonly theme: "light" | "dark";
  readonly bars: readonly CanvasCandleMark[];
  readonly activeId: EntityId | undefined;
  readonly palette: CandleThemePalette | undefined;
};

type CandleBarPaint = {
  readonly tone: CanvasColor;
  readonly wickWidth: ScreenPx;
  readonly wick: CanvasSegment;
  readonly body: readonly [ScreenPx, ScreenPx, ScreenPx, ScreenPx];
  readonly focus: CanvasSegment | undefined;
};

const assembleCandlePalette = (
  tokens: readonly FreeText[],
): CandleThemePalette | undefined => {
  const [surface, grid, axisText, rising, falling, focus] = tokens.map(
    (token) => {
      const parsed = parseCanvasColor(token);
      return parsed.kind === "ok" ? parsed.value : undefined;
    },
  );
  if (
    surface === undefined ||
    grid === undefined ||
    axisText === undefined ||
    rising === undefined ||
    falling === undefined ||
    focus === undefined
  )
    return undefined;
  return { surface, grid, axisText, rising, falling, flat: axisText, focus };
};

const paletteFromJoined = (
  raw: FreeText | "empty",
): CandleThemePalette | undefined =>
  raw === "empty"
    ? undefined
    : assembleCandlePalette(
        raw
          .split("\u001f")
          .slice(1)
          .flatMap((part) => {
            const parsed = parseFreeText(part);
            return parsed.kind === "ok" ? [parsed.value] : [];
          }),
      );

const barTone = (
  palette: CandleThemePalette,
  direction: CanvasCandleMark["direction"],
): CanvasColor => {
  switch (direction) {
    case "up":
      return palette.rising;
    case "down":
      return palette.falling;
    case "flat":
      return palette.flat;
  }
};

const candleGridSegments = (
  width: ScreenPx,
  height: ScreenPx,
  hairline: ScreenPx,
): readonly CanvasSegment[] =>
  [0.2, 0.5, 0.8].map((ratio) => {
    const y = screenPx(Math.floor(height * ratio) + (hairline % 2) / 2);
    return [screenPx(0), y, width, y] as const;
  });

const candleBarPaints = (
  scene: CandleCanvasScene,
  palette: CandleThemePalette,
  metrics: {
    readonly width: ScreenPx;
    readonly height: ScreenPx;
    readonly density: ScreenPx;
  },
): readonly CandleBarPaint[] => {
  const { width, height, density } = metrics;
  const hairline = Math.max(1, Math.round(density));
  return scene.bars.map((bar) => {
    const cx = Math.round((bar.x / 100) * width);
    const slotWidth = (bar.span / 100) * width;
    const barWidth = Math.max(
      1,
      Math.round(
        Math.min(16 * density, Math.floor(slotWidth) - 1, slotWidth * 0.6),
      ),
    );
    const left = cx - Math.floor(barWidth / 2);
    const wickWidth = Math.min(hairline, barWidth);
    const wickX = screenPx(
      left + Math.floor((barWidth - wickWidth) / 2) + wickWidth / 2,
    );
    return {
      tone: barTone(palette, bar.direction),
      wickWidth: screenPx(wickWidth),
      wick: [
        wickX,
        screenPx((bar.wickTop / 60) * height),
        wickX,
        screenPx((bar.wickBottom / 60) * height),
      ],
      body: [
        screenPx(left),
        screenPx((bar.bodyTop / 60) * height),
        screenPx(barWidth),
        screenPx(
          Math.max(hairline, ((bar.bodyBottom - bar.bodyTop) / 60) * height),
        ),
      ],
      focus:
        scene.activeId === bar.id
          ? [wickX, screenPx(0), wickX, height]
          : undefined,
    };
  });
};

export const candleTools = {
  tokenNames: candleTokenNames,
  paletteFromJoined,
  gridSegments: candleGridSegments,
  barPaints: candleBarPaints,
  inspectorPlan: buildInspectorPlan,
} as const;
