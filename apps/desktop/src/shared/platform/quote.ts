import {
  ContextMenuBuilder,
  showPopupMenu,
  type ILayoutProps,
} from "flexlayout-react";
import {
  useEffect,
  type DragEvent as ReactDragEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import {
  makeQuote,
  parseDockPanel,
  parseFreeText,
  text,
  type BrandError,
  type DockPanel,
  type FreeText,
  type Quote,
  type Result,
  type UiText,
} from "../lib";

const quoteEvent = "stock-copilot:quote";
const frameEvent = "stock-copilot:ask-frame";
const separator = " › ";
const quotePayloads = new WeakMap<Event, Quote>();
const framePayloads = new WeakMap<Event, DockPanel>();

const elementOf = (
  node: Readonly<Node> | null | undefined,
): Element | undefined => {
  if (node instanceof Element) return node;
  return node?.parentElement ?? undefined;
};

const selected = (): Selection | undefined => {
  const selection = document.getSelection();
  return selection === null ||
    selection.isCollapsed ||
    selection.toString().trim() === ""
    ? undefined
    : selection;
};

const labelOf = (label: Result<FreeText, BrandError>): readonly FreeText[] =>
  label.kind === "ok" && label.value.trim() !== "" ? [label.value] : [];

const pageOf = (start: Readonly<Element> | undefined): readonly FreeText[] => {
  const panel = start?.closest("aside[aria-label]") ?? undefined;
  return labelOf(
    parseFreeText(
      panel === undefined
        ? document.querySelector("main h1")?.textContent.trim()
        : panel.getAttribute("aria-label")?.trim(),
    ),
  );
};

const frameOf = (start: Readonly<Element> | undefined): readonly FreeText[] =>
  labelOf(
    parseFreeText(
      start?.closest("[data-dock-content]")?.getAttribute("aria-label")?.trim(),
    ),
  );

const cardOf = (start: Readonly<Element> | undefined): readonly FreeText[] =>
  labelOf(
    parseFreeText(
      start
        ?.closest("[data-ui-card], [data-widget-card], section, [role=dialog]")
        ?.querySelector("h1, h2, h3, h4")
        ?.textContent.trim(),
    ),
  );

const originOf = (start: Readonly<Element> | undefined): FreeText | UiText => {
  const parts = [...pageOf(start), ...frameOf(start), ...cardOf(start)].filter(
    (part, index, all) => all.indexOf(part) === index,
  );
  const joined = parseFreeText(parts.join(separator));
  return joined.kind === "ok" && joined.value !== ""
    ? joined.value
    : text("quote.originScreen", "ko");
};

const announceQuote = (quote: Quote): void => {
  const event = new Event(quoteEvent);
  quotePayloads.set(event, quote);
  document.dispatchEvent(event);
};

const announceFrame = (panel: DockPanel): void => {
  const event = new Event(frameEvent);
  framePayloads.set(event, panel);
  document.dispatchEvent(event);
};

export const allowQuoteDrop = (
  event: Readonly<ReactDragEvent<HTMLElement>>,
): void => {
  if (selected() === undefined) return;
  event.preventDefault();
};

export const receiveQuoteDrop = (
  event: Readonly<ReactDragEvent<HTMLElement>>,
): void => {
  const selection = selected();
  if (selection === undefined) return;
  event.preventDefault();
  const body = parseFreeText(selection.toString());
  if (body.kind !== "ok") return;
  const quote = makeQuote(
    originOf(elementOf(selection.anchorNode)),
    body.value,
  );
  if (quote !== undefined) announceQuote(quote);
};

const askItem = (
  panel: DockPanel,
): Parameters<ContextMenuBuilder["addCustom"]>[0] => ({
  key: "ask-about-frame",
  label: text("quote.askFrame", "ko"),
  onSelect: (): void => {
    announceFrame(panel);
  },
});

export const showDockMenu: NonNullable<ILayoutProps["onContextMenu"]> = (
  node,
  event,
) => {
  event.preventDefault();
  event.stopPropagation();
  const container = node.getLayoutRef();
  if (container === null) return;
  const panel = parseDockPanel(node.getId());
  const standard = new ContextMenuBuilder(node).addStandard();
  showPopupMenu({
    container,
    anchor: { x: event.clientX, y: event.clientY },
    items: (panel === undefined
      ? standard
      : standard.addDivider().addCustom(askItem(panel))
    ).build(),
    onClose: (): void => undefined,
  });
};

export const showFrameMenu = (
  event: Readonly<ReactMouseEvent<HTMLElement>>,
): void => {
  const target = event.target instanceof Element ? event.target : undefined;
  const panel = parseDockPanel(
    target?.closest("[data-dock-content]")?.getAttribute("data-dock-content"),
  );
  if (panel === undefined || selected() !== undefined) return;
  event.preventDefault();
  showPopupMenu({
    container: event.currentTarget,
    anchor: { x: event.clientX, y: event.clientY },
    items: [askItem(panel)],
    onClose: (): void => undefined,
  });
};

type QuoteRequests = {
  readonly onQuote: (quote: Quote) => void;
  readonly onFrame: (panel: DockPanel) => void;
};

export const useQuoteRequests = (requests: QuoteRequests): void => {
  const { onQuote, onFrame } = requests;
  useEffect(() => {
    const quoted = (event: Readonly<Event>): void => {
      const quote = quotePayloads.get(event);
      if (quote !== undefined) onQuote(quote);
    };
    const asked = (event: Readonly<Event>): void => {
      const panel = framePayloads.get(event);
      if (panel !== undefined) onFrame(panel);
    };
    document.addEventListener(quoteEvent, quoted);
    document.addEventListener(frameEvent, asked);
    return (): void => {
      document.removeEventListener(quoteEvent, quoted);
      document.removeEventListener(frameEvent, asked);
    };
  }, [onQuote, onFrame]);
};
