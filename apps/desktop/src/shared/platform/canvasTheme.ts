import type { RefObject } from "react";
import {
  candleTools,
  parseCanvasColor,
  parseFreeText,
  screenPx,
  type CandleCanvasScene,
  type CandleThemePalette,
  type CanvasSegment,
  type EntityId,
  type FreeText,
  type InspectorScene,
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
    const w = Math.round(b.width * devicePixelRatio);
    const h = Math.round(b.height * devicePixelRatio);
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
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
const drawInspectorFill = (
  fill: Readonly<HTMLCanvasElement> | null,
  plan: ReturnType<typeof candleTools.inspectorPlan>,
  pri: string,
): void => {
  const ctx = fill?.getContext("2d") ?? null;
  if (fill === null || ctx === null) return;
  ctx.clearRect(0, 0, fill.width, fill.height);
  if (plan.box === undefined || pri === "") return;
  ctx.fillStyle = pri;
  ctx.fillRect(plan.box.left, plan.box.top, plan.box.width, plan.box.height);
};
const drawInspector = (
  canvas: Readonly<HTMLCanvasElement>,
  plan: ReturnType<typeof candleTools.inspectorPlan>,
  cfg: {
    readonly d: number;
    readonly pri: string;
    readonly halo: string;
  },
): void => {
  const ctx = canvas.getContext("2d");
  if (ctx === null) return;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  const st = (c: string, lw: number, ls: readonly CanvasSegment[]): void => {
    ctx.strokeStyle = c;
    ctx.lineWidth = lw;
    segs(ctx, ls);
  };
  st(cfg.halo, 4 * cfg.d, plan.lines);
  st(cfg.pri, 2 * cfg.d, plan.lines);
  if (plan.corners.length > 0) st(cfg.pri, 3 * cfg.d, plan.corners);
  if (plan.dot !== undefined) {
    ctx.fillStyle = cfg.pri;
    ctx.beginPath();
    ctx.arc(plan.dot.x, plan.dot.y, 2 * cfg.d, 0, Math.PI * 2);
    ctx.fill();
  }
};
const sizedCanvas = (
  sel: string,
  w: number,
  h: number,
): HTMLCanvasElement | null => {
  const canvas = document.querySelector<HTMLCanvasElement>(sel);
  if (canvas === null) return null;
  if (canvas.width !== w) canvas.width = w;
  if (canvas.height !== h) canvas.height = h;
  return canvas;
};
const readTokenColor = (name: string): string => {
  const p = parseCanvasColor(
    getComputedStyle(document.documentElement).getPropertyValue(name),
  );
  return p.kind === "ok" ? p.value : "";
};
export const paintInspectorCanvas = (scene: InspectorScene): void => {
  if (typeof document === "undefined" || typeof getComputedStyle !== "function")
    return;
  const host = document.querySelector<HTMLCanvasElement>(
    "[data-context-picker-canvas]",
  );
  if (host === null) return;
  const d = devicePixelRatio;
  const b = host.getBoundingClientRect();
  const w = Math.round(b.width * d);
  const h = Math.round(b.height * d);
  const canvas = sizedCanvas("[data-context-picker-canvas]", w, h);
  const fill = sizedCanvas("[data-context-picker-fill]", w, h);
  if (canvas === null || w <= 0 || h <= 0) return;
  const plan = candleTools.inspectorPlan(
    { x: screenPx(b.left), y: screenPx(b.top) },
    screenPx(d),
    scene,
  );
  const pri = readTokenColor("--color-primary");
  const halo = readTokenColor("--color-surface-raised");
  drawInspectorFill(fill, plan, pri);
  drawInspector(canvas, plan, { d, pri, halo });
};
export const focusFirstTarget = (ids: readonly EntityId[]): void => {
  requestAnimationFrame((): void => {
    const found = ids
      .map((id) => document.getElementById(id))
      .find((node) => node !== null);
    (found?.querySelector<HTMLElement>("textarea") ?? found)?.focus();
  });
};
