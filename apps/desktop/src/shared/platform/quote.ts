import {
  ContextMenuBuilder,
  showPopupMenu,
  type ILayoutProps,
} from "flexlayout-react";
import {
  useEffect,
  useEffectEvent,
  type DragEvent as ReactDragEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import {
  contextTools,
  parseDockPanel,
  parseFreeText,
  screenPx,
  text,
  type ContextAttrName,
  type ContextScopeHit,
  type DockPanel,
  type FreeText,
  type InspectorPoint,
  type Quote,
  type QuoteBusMessage,
  type QuoteRequestHooks,
} from "../lib";
import { attachActivePicker, attachGlobalPicker } from "./signal-guide";
import { usePickerHost } from "./useCoreEvent";
const quoteEvent = "stock-copilot:quote";
const payloads = new WeakMap<Event, QuoteBusMessage>();
const sendMsg = (msg: QuoteBusMessage): void => {
  const e = new Event(quoteEvent);
  payloads.set(e, msg);
  document.dispatchEvent(e);
};
const selected = (): Selection | undefined => {
  const s = document.getSelection();
  return s === null || s.isCollapsed || s.toString().trim() === ""
    ? undefined
    : s;
};
const readText = (
  el: Readonly<Element> | null | undefined,
  name?: ContextAttrName,
): FreeText | undefined => {
  const p = parseFreeText(
    (name === undefined ? el?.textContent : el?.getAttribute(name))?.trim(),
  );
  return p.kind === "ok" && p.value !== "" ? p.value : undefined;
};
const pageLabel = (el: Readonly<Element> | undefined): FreeText | undefined =>
  readText(el?.closest("aside[aria-label]"), "aria-label") ??
  readText(el?.closest("[data-context-page]"), "data-context-page") ??
  readText(document.querySelector("main h1"));
const scopeAncestors = (
  node: Readonly<Element> | null | undefined,
): readonly FreeText[] => {
  const scope = node?.closest("[data-context-scope]");
  if (scope === null || scope === undefined) return [];
  const label = readText(scope, "data-context-label");
  return [
    ...scopeAncestors(scope.parentElement),
    ...(label === undefined ? [] : [label]),
  ];
};
const scopeLabels = (
  el: Readonly<Element> | undefined,
): readonly FreeText[] => {
  const page = pageLabel(el);
  const scopes = scopeAncestors(el);
  const fb =
    scopes.length > 0
      ? undefined
      : readText(el?.closest("[data-dock-content]"), "aria-label");
  const rest = fb === undefined ? scopes : [fb];
  return page === undefined ? rest : [page, ...rest];
};
const inField = (e: Readonly<ReactDragEvent<HTMLElement>>): Element | null =>
  e.target instanceof Element ? e.target.closest("textarea, input") : null;
const dropText = (
  e: Readonly<ReactDragEvent<HTMLElement>>,
): FreeText | undefined => {
  if (inField(e) !== null) return undefined;
  const p = parseFreeText(e.dataTransfer.getData("text/plain"));
  return p.kind === "ok" &&
    p.value.trim() !== "" &&
    p.value !== "--flexlayout--"
    ? p.value
    : undefined;
};
export const allowQuoteDrop = (
  e: Readonly<ReactDragEvent<HTMLElement>>,
): void => {
  if (e.dataTransfer.types.includes("text/plain") && inField(e) === null)
    e.preventDefault();
};
export const receiveQuoteDrop = (
  e: Readonly<ReactDragEvent<HTMLElement>>,
): void => {
  const value = dropText(e);
  if (value === undefined) return;
  e.preventDefault();
  const s = selected();
  const a = s?.toString().trim() === value.trim() ? s.anchorNode : undefined;
  const el = a instanceof Element ? a : (a?.parentElement ?? undefined);
  const q = contextTools.makeQuote(
    contextTools.composePath(scopeLabels(el)),
    value,
  );
  if (q !== undefined) sendMsg({ kind: "quote", quote: q });
};
const askItem = (
  panel: DockPanel,
): Parameters<ContextMenuBuilder["addCustom"]>[0] => ({
  key: "ask-about-frame",
  label: text("quote.askFrame", "ko"),
  onSelect: (): void => {
    sendMsg({ kind: "frame", panel });
  },
});
const noop = (): void => undefined;
export const showDockMenu: NonNullable<ILayoutProps["onContextMenu"]> = (
  node,
  e,
) => {
  e.preventDefault();
  e.stopPropagation();
  const container = node.getLayoutRef();
  if (container === null) return;
  const panel = parseDockPanel(node.getId());
  const std = new ContextMenuBuilder(node).addStandard();
  const items = (
    panel === undefined ? std : std.addDivider().addCustom(askItem(panel))
  ).build();
  showPopupMenu({
    container,
    anchor: { x: e.clientX, y: e.clientY },
    items,
    onClose: noop,
  });
};
export const showFrameMenu = (
  e: Readonly<ReactMouseEvent<HTMLElement>>,
): void => {
  if (e.ctrlKey || selected() !== undefined) return;
  const el = e.target instanceof Element ? e.target : undefined;
  const panel = parseDockPanel(
    el?.closest("[data-dock-content]")?.getAttribute("data-dock-content"),
  );
  if (panel === undefined) return;
  e.preventDefault();
  showPopupMenu({
    container: e.currentTarget,
    anchor: { x: e.clientX, y: e.clientY },
    items: [askItem(panel)],
    onClose: noop,
  });
};
const elementTag = (node: Readonly<Node>): FreeText | undefined => {
  if (
    !(node instanceof Element) ||
    node.getAttribute("aria-hidden") === "true" ||
    node.hasAttribute("hidden")
  )
    return undefined;
  const tag = parseFreeText(node.tagName);
  return tag.kind === "ok" && contextTools.isSkippedTag(tag.value) === "keep"
    ? tag.value
    : undefined;
};
const nodeText = (node: Readonly<Node>): FreeText | undefined => {
  if (node.nodeType === Node.TEXT_NODE) {
    const p = parseFreeText(node.textContent ?? "");
    return p.kind === "ok" ? p.value : undefined;
  }
  const tag = elementTag(node);
  if (tag === undefined) return undefined;
  const kids = Array.from(node.childNodes).flatMap((c) => {
    const t = nodeText(c);
    return t === undefined ? [] : [t];
  });
  return contextTools.joinText(tag, kids);
};
const scopeAt = (pt: InspectorPoint): Element | undefined => {
  const hit = document.elementFromPoint(pt.x, pt.y);
  if (hit === null) return undefined;
  return hit.closest("[data-assistant-shell], [data-context-picker-hud]") !==
    null
    ? undefined
    : (hit.closest("[data-context-scope]") ?? undefined);
};
const scopeBody = (scope: Readonly<Element>): FreeText | undefined =>
  readText(scope, "data-context-summary") ?? nodeText(scope);
const inspectScopeAt = (pt: InspectorPoint): ContextScopeHit | undefined => {
  const scope = scopeAt(pt);
  if (scope === undefined) return undefined;
  const r = scope.getBoundingClientRect();
  return contextTools.makeHit(scopeLabels(scope), scopeBody(scope), [
    screenPx(r.left),
    screenPx(r.top),
    screenPx(r.width),
    screenPx(r.height),
  ]);
};
const quoteScopeAt = (pt: InspectorPoint): Quote | undefined => {
  const scope = scopeAt(pt);
  const body = scope === undefined ? undefined : scopeBody(scope);
  return body === undefined
    ? undefined
    : contextTools.buildQuote(scopeLabels(scope), body);
};
export const useQuoteRequests = (r: QuoteRequestHooks): void => {
  const set = r.onPickerChange;
  const onQuote = useEffectEvent((e: Readonly<Event>): void => {
    const m = payloads.get(e);
    if (m?.kind === "quote") r.onQuote(m.quote);
    else if (m?.kind === "frame") r.onFrame(m.panel);
  });
  const global = (): (() => void) | undefined =>
    set === undefined
      ? undefined
      : attachGlobalPicker(r.pickerMode ?? "idle", set);
  const active = (): (() => void) | undefined =>
    set === undefined
      ? undefined
      : attachActivePicker({
          inspect: inspectScopeAt,
          quote: quoteScopeAt,
          announce: (quote): void => {
            sendMsg({ kind: "quote", quote });
          },
          onPickerChange: set,
        });
  usePickerHost(r.pickerMode, global, active);
  useEffect(() => {
    const c = new AbortController();
    document.addEventListener(
      quoteEvent,
      (e): void => {
        onQuote(e);
      },
      { signal: c.signal },
    );
    return (): void => {
      c.abort();
    };
  }, []);
};
