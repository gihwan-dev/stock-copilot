import { expect, test } from "vitest";
import {
  clampPanelShare,
  layoutPercent,
  parseFreeText,
  type FreeText,
} from "./brand";
import { floatTools } from "./floating-chat";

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
    dxPercent: layoutPercent(-30),
    dyPercent: layoutPercent(20),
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
