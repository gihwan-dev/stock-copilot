import { expect, test } from "vitest";
import {
  clampPanelShare,
  layoutDelta,
  layoutPercent,
  panelShareText,
  parseFreeText,
  screenPx,
  type FreeText,
} from "./brand";
import { floatDrag } from "./float-drag";
import { floatTools } from "./floating-chat";
import { gestureRect, keyResizeRect } from "./floating-resize";

const words = (raw = ""): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

test("clampFloatingRect keeps width, height, and offsets inside viewport bounds", () => {
  expect(
    floatTools.clamp({
      left: layoutPercent(80),
      width: layoutPercent(40),
      top: layoutPercent(-10),
      height: layoutPercent(20),
    }),
  ).toStrictEqual({
    left: 60,
    width: 40,
    top: 0,
    height: 35,
  });
});

test("shiftFloatingRect moves floating chat freely while preserving dimensions", () => {
  const moved = floatTools.shift(floatTools.defaultRect, {
    dxPercent: layoutDelta(-30),
    dyPercent: layoutDelta(20),
  });
  expect(moved).toStrictEqual({
    left: 20,
    width: 50,
    top: 8,
    height: 92,
  });
  expect(floatTools.horizontal(moved)).toStrictEqual({
    start: 20,
    middle: 50,
    end: 30,
  });
  expect(floatTools.vertical(moved)).toStrictEqual({
    start: 8,
    middle: 92,
    end: 0,
  });
});

test("encodeFloatingRect and decodeFloatingRect roundtrip and fall back to legacy width", () => {
  const custom = {
    left: layoutPercent(12.5),
    width: layoutPercent(44),
    top: layoutPercent(10),
    height: layoutPercent(70),
  };
  const encoded = floatTools.encode(custom);
  expect(floatTools.decode(encoded)).toStrictEqual(custom);
  const legacy = clampPanelShare(60, { min: 20, max: 85, initial: 50 });
  expect(floatTools.decode(undefined, legacy)).toStrictEqual({
    left: 40,
    width: 60,
    top: 3,
    height: 92,
  });
  expect(floatTools.decode(words("bad,data"))).toStrictEqual(
    floatTools.defaultRect,
  );
});

test("layoutPercent and panelShareText clamp NaN, negative, and out-of-range inputs to finite 0..100", () => {
  expect(layoutPercent(Number.NaN)).toBe(0);
  expect(layoutPercent(Number.POSITIVE_INFINITY)).toBe(0);
  expect(layoutPercent(-25)).toBe(0);
  expect(layoutPercent(140)).toBe(100);
  expect(panelShareText(layoutPercent(Number.NaN))).toBe("0");
  expect(panelShareText(layoutPercent(-5))).toBe("0");
  expect(panelShareText(layoutPercent(150))).toBe("100");
  expect(panelShareText(layoutPercent(42.5))).toBe("42.5");
});

test("gestureRect resizes all 4 edges with anchored opposite sides and consistent pixel minimums", () => {
  const bounds = { width: screenPx(1368), height: screenPx(844) };
  const narrowedLeft = gestureRect(floatTools.defaultRect, {
    edge: "left",
    dx: screenPx(1368),
    dy: screenPx(0),
    bounds,
  });
  expect((narrowedLeft.width / 100) * bounds.width).toBeCloseTo(448, 2);
  expect(narrowedLeft.left + narrowedLeft.width).toBeCloseTo(100, 2);

  const shrunkTop = gestureRect(floatTools.defaultRect, {
    edge: "top",
    dx: screenPx(0),
    dy: screenPx(844),
    bounds,
  });
  expect((shrunkTop.height / 100) * bounds.height).toBeCloseTo(
    floatTools.limits.minHeight,
    2,
  );
  expect(shrunkTop.top + shrunkTop.height).toBeCloseTo(95, 2);

  const fhdBounds = { width: screenPx(1848), height: screenPx(1024) };
  const fhdMin = gestureRect(floatTools.defaultRect, {
    edge: "bottom",
    dx: screenPx(0),
    dy: screenPx(-1024),
    bounds: fhdBounds,
  });
  expect(fhdMin.height).toBeGreaterThanOrEqual(35);
  expect((fhdMin.height / 100) * fhdBounds.height).toBeCloseTo(
    floatTools.limits.minHeight,
    2,
  );
});

test("keyResizeRect responds to Arrow, Home, and End keys per edge axis", () => {
  const bounds = { width: screenPx(1368), height: screenPx(844) };
  const widened = keyResizeRect(floatTools.defaultRect, {
    edge: "left",
    key: words("ArrowLeft"),
    bounds,
  });
  expect(widened?.width).toBe(55);
  expect(widened?.left).toBe(45);

  const widest = keyResizeRect(floatTools.defaultRect, {
    edge: "left",
    key: words("Home"),
    bounds,
  });
  expect(widest?.width).toBe(85);
  expect(widest?.left).toBe(15);

  const shorter = keyResizeRect(floatTools.defaultRect, {
    edge: "top",
    key: words("ArrowDown"),
    bounds,
  });
  expect(shorter?.height).toBe(87);
  expect(shorter?.top).toBe(8);

  expect(
    keyResizeRect(floatTools.defaultRect, {
      edge: "left",
      key: words("Tab"),
      bounds,
    }),
  ).toBeUndefined();
});

test("edgeValue maps floating rect coordinates to integer ARIA valuenow percentages", () => {
  const rect = {
    left: layoutPercent(12.4),
    width: layoutPercent(54.6),
    top: layoutPercent(8.5),
    height: layoutPercent(77.2),
  };
  expect(floatDrag.edgeValue(rect, "left")).toBe(12);
  expect(floatDrag.edgeValue(rect, "right")).toBe(55);
  expect(floatDrag.edgeValue(rect, "top")).toBe(9);
  expect(floatDrag.edgeValue(rect, "bottom")).toBe(77);
});
