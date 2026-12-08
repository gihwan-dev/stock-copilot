import type { RefObject } from "react";
import {
  candleTools,
  floatTools,
  layoutPercent,
  parseCanvasColor,
  parseFreeText,
  screenPx,
  type CandleCanvasScene,
  type CandleThemePalette,
  type CanvasSegment,
  type FloatDragHost,
  type FloatingChatRect,
  type FreeText,
  type InspectorScene,
  type LayoutPercent,
} from "../lib";
import { useCanvasEffect } from "./useCoreEvent";
const tokensKey = (el: Readonly<Element>, pre: string): FreeText | "empty" => {
  if (typeof getComputedStyle !== "function") return "empty";
  const c = getComputedStyle(el);
  const vals = candleTools.tokenNames.map((t) => c.getPropertyValue(t).trim());
  const p = parseFreeText(`${pre}\u001f${vals.join("\u001f")}`);
  return p.kind === "ok" ? p.value : "empty";
};
export const readCanvasTheme = (): CandleThemePalette | undefined =>
  candleTools.paletteFromJoined(tokensKey(document.documentElement, "p"));
export const readPaletteKey = (theme: "light" | "dark"): FreeText | "empty" =>
  tokensKey(document.documentElement, theme);
const themeAttrs = ["data-theme", "data-chart-theme"];
const subscribeTheme = (
  el: Readonly<Element>,
  fn: () => void,
): (() => void) => {
  const root = document.documentElement;
  const opt = { attributes: true, attributeFilter: themeAttrs };
  const mo =
    typeof MutationObserver === "function"
      ? new MutationObserver(fn)
      : undefined;
  mo?.observe(root, opt);
  if (el !== root) mo?.observe(el, opt);
  const mq =
    typeof matchMedia === "function"
      ? matchMedia("(prefers-color-scheme: dark)")
      : undefined;
  mq?.addEventListener("change", fn);
  return (): void => {
    mo?.disconnect();
    mq?.removeEventListener("change", fn);
  };
};
export const subscribeRootTheme = (fn: () => void): (() => void) =>
  subscribeTheme(document.documentElement, fn);
const segs = (
  ctx: Readonly<CanvasRenderingContext2D>,
  lines: readonly CanvasSegment[],
): void => {
  lines.forEach(([x1, y1, x2, y2]): void => {
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.lineTo(x2, y2);
    ctx.stroke();
  });
};
const paintScene = (
  canvas: Readonly<HTMLCanvasElement>,
  scene: CandleCanvasScene,
  pal: CandleThemePalette,
): void => {
  const { width: w, height: h } = canvas;
  const ctx = w === 0 || h === 0 ? null : canvas.getContext("2d");
  if (ctx === null) return;
  const d = devicePixelRatio;
  const lw = Math.max(1, Math.round(d));
  ctx.clearRect(0, 0, w, h);
  ctx.fillStyle = pal.surface;
  ctx.fillRect(0, 0, w, h);
  ctx.strokeStyle = pal.grid;
  ctx.lineWidth = lw;
  segs(ctx, candleTools.gridSegments(screenPx(w), screenPx(h), screenPx(lw)));
  const m = { width: screenPx(w), height: screenPx(h), density: screenPx(d) };
  candleTools.barPaints(scene, pal, m).forEach((b): void => {
    ctx.fillStyle = b.tone;
    ctx.strokeStyle = b.tone;
    ctx.lineWidth = b.wickWidth;
    segs(ctx, [b.wick]);
    ctx.fillRect(...b.body);
    if (b.focus !== undefined) {
      ctx.strokeStyle = pal.focus;
      segs(ctx, [b.focus]);
    }
  });
};
const themeHost = (c: Readonly<HTMLCanvasElement>): Element =>
  c.closest("[data-chart-theme]") ?? c;
export const useCandleCanvas = (
  ref: Readonly<RefObject<HTMLCanvasElement | null>>,
  scene: CandleCanvasScene,
): void => {
  const draw = (): void => {
    const canvas = ref.current;
    if (canvas === null) return;
    const b = canvas.getBoundingClientRect();
    canvas.width = Math.round(b.width * devicePixelRatio);
    canvas.height = Math.round(b.height * devicePixelRatio);
    const pal =
      scene.palette ??
      candleTools.paletteFromJoined(tokensKey(themeHost(canvas), "p"));
    if (pal !== undefined) paintScene(canvas, scene, pal);
  };
  useCanvasEffect(scene, draw, (fn): (() => void) | undefined => {
    const canvas = ref.current;
    if (canvas === null) return undefined;
    const ac = new AbortController();
    const watch = (): void => {
      if (typeof matchMedia !== "function") return;
      const mq = matchMedia(`(resolution: ${devicePixelRatio.toString()}dppx)`);
      const on = (): void => {
        fn();
        watch();
      };
      mq.addEventListener("change", on, { once: true, signal: ac.signal });
    };
    watch();
    const unsub = subscribeTheme(themeHost(canvas), fn);
    const ro =
      typeof ResizeObserver === "function" ? new ResizeObserver(fn) : undefined;
    ro?.observe(canvas);
    return (): void => {
      ac.abort();
      unsub();
      ro?.disconnect();
    };
  });
};
const drawInspector = (
  canvas: Readonly<HTMLCanvasElement>,
  plan: ReturnType<typeof candleTools.inspectorPlan>,
  d: number,
): void => {
  const ctx = canvas.getContext("2d");
  if (ctx === null) return;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  const css = getComputedStyle(document.documentElement);
  const p = parseCanvasColor(css.getPropertyValue("--color-primary"));
  const h = parseCanvasColor(css.getPropertyValue("--color-surface-raised"));
  const pri = p.kind === "ok" ? p.value : "";
  const halo = h.kind === "ok" ? h.value : "";
  const st = (c: string, lw: number, ls: readonly CanvasSegment[]): void => {
    ctx.strokeStyle = c;
    ctx.lineWidth = lw;
    segs(ctx, ls);
  };
  if (plan.box !== undefined) {
    ctx.fillStyle = pri.length === 7 ? [pri, "24"].join("") : pri;
    ctx.fillRect(plan.box.left, plan.box.top, plan.box.width, plan.box.height);
  }
  st(halo, 4 * d, plan.lines);
  st(pri, 2 * d, plan.lines);
  if (plan.corners.length > 0) st(pri, 3 * d, plan.corners);
  if (plan.dot !== undefined) {
    ctx.fillStyle = pri;
    ctx.beginPath();
    ctx.arc(plan.dot.x, plan.dot.y, 2 * d, 0, Math.PI * 2);
    ctx.fill();
  }
};
export const paintInspectorCanvas = (scene: InspectorScene): void => {
  if (typeof document === "undefined" || typeof getComputedStyle !== "function")
    return;
  const sel = "[data-context-picker-canvas]";
  const canvas = document.querySelector<HTMLCanvasElement>(sel);
  if (canvas === null) return;
  const d = devicePixelRatio;
  const b = canvas.getBoundingClientRect();
  canvas.width = Math.round(b.width * d);
  canvas.height = Math.round(b.height * d);
  const plan = candleTools.inspectorPlan(
    { x: screenPx(b.left), y: screenPx(b.top) },
    screenPx(d),
    scene,
  );
  if (canvas.width > 0 && canvas.height > 0) drawInspector(canvas, plan, d);
};
const readAxis = (
  g: FloatDragHost["hGroup"],
  k: string,
): LayoutPercent | undefined => {
  const v = new Map(Object.entries(g?.getLayout() ?? {})).get(k);
  return v === undefined ? undefined : layoutPercent(v);
};
const liveRect = (h: FloatDragHost): FloatingChatRect =>
  floatTools.merge(h.fallback(), {
    left: readAxis(h.hGroup, "assistant-left"),
    width: readAxis(h.hGroup, "assistant-column"),
    top: readAxis(h.vGroup, "assistant-top"),
    height: readAxis(h.vGroup, "assistant-window"),
  });
const runDrag = (
  e: Readonly<PointerEvent>,
  b: Readonly<DOMRect>,
  host: FloatDragHost,
): void => {
  e.preventDefault();
  const start = liveRect(host);
  const ac = new AbortController();
  const sig = { signal: ac.signal };
  const onMove = (m: Readonly<PointerEvent>): void => {
    const dx = layoutPercent((m.clientX - e.clientX) / b.width);
    const dy = layoutPercent((m.clientY - e.clientY) / b.height);
    const l = floatTools.toAxes(floatTools.shiftRatio(start, dx, dy));
    host.hGroup?.setLayout(l.h);
    host.vGroup?.setLayout(l.v);
  };
  const end = (): void => {
    ac.abort();
    host.commit(liveRect(host));
  };
  document.addEventListener("pointermove", onMove, sig);
  document.addEventListener("pointerup", end, sig);
  document.addEventListener("pointercancel", end, sig);
};
const canDrag = (e: Readonly<PointerEvent>): "yes" | "no" => {
  const el = e.target instanceof Element ? e.target : null;
  return e.button === 0 &&
    el?.closest("button, input, textarea, a, [role='button']") === null &&
    el.closest("[data-chat-drag-handle], header") !== null
    ? "yes"
    : "no";
};
export const attachFloatWindowDrag = (
  host: FloatDragHost,
): (() => void) | undefined => {
  if (typeof document === "undefined") return undefined;
  const sel = "[data-assistant-shell] [data-assistant-window]";
  const win = document.querySelector<HTMLElement>(sel);
  const frame = win?.closest<HTMLElement>("[data-assistant-shell]") ?? null;
  if (frame === null || win === null) return undefined;
  const ac = new AbortController();
  const onDown = (e: Readonly<PointerEvent>): void => {
    const b = frame.getBoundingClientRect();
    if (b.width > 0 && b.height > 0 && canDrag(e) === "yes")
      runDrag(e, b, host);
  };
  win.addEventListener("pointerdown", onDown, { signal: ac.signal });
  return (): void => {
    ac.abort();
  };
};
