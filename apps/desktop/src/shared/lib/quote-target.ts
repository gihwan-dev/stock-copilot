import {
  createContext,
  use,
  type DragEvent as ReactDragEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import type { GroupImperativeHandle } from "react-resizable-panels";
import type { BrandError, InputValue } from "./brand";
import type {
  ContextPreview,
  InspectorPoint,
  InspectorRect,
} from "./context-scope";
import type { DockPanel } from "./dock-panels";
import type { FloatingChatRect } from "./floating-chat";
import type { Quote } from "./quote";
import type { Result } from "./result";

export type QuoteBusMessage =
  | { readonly kind: "quote"; readonly quote: Quote }
  | { readonly kind: "frame"; readonly panel: DockPanel };

export type ContextAttrName =
  | "aria-label"
  | "data-context-page"
  | "data-context-label"
  | "data-context-summary";

export type ClipboardResult = Result<
  InputValue,
  BrandError | { readonly kind: "clipboard-unavailable" | "clipboard-denied" }
>;

export type ContextPickerSnapshot = {
  readonly mode: "idle" | "picking";
  readonly preview: ContextPreview | undefined;
};

export type ContextPickerSetter = (
  update:
    | ContextPickerSnapshot
    | ((current: ContextPickerSnapshot) => ContextPickerSnapshot),
) => void;

export type ContextScopeHit = {
  readonly box: InspectorRect;
  readonly preview: ContextPreview;
};

export type InspectorScene = {
  readonly pointer?: InspectorPoint | undefined;
  readonly box?: InspectorRect | undefined;
};

export type ContextPickerHandlers = {
  readonly inspect: (point: InspectorPoint) => ContextScopeHit | undefined;
  readonly quote: (point: InspectorPoint) => Quote | undefined;
  readonly announce: (quote: Quote) => void;
  readonly onPickerChange: ContextPickerSetter;
};

export type QuoteRequestHooks = {
  readonly onQuote: (quote: Quote) => void;
  readonly onFrame: (panel: DockPanel) => void;
  readonly pickerMode?: "idle" | "picking";
  readonly onPickerChange?: ContextPickerSetter;
};

export type FloatDragHost = {
  readonly hGroup: Readonly<GroupImperativeHandle> | null;
  readonly vGroup: Readonly<GroupImperativeHandle> | null;
  readonly fallback: () => FloatingChatRect;
  readonly commit: (next: FloatingChatRect) => void;
};

export type FloatHostControl = {
  readonly state: "open" | "closed";
  readonly hGroup: Readonly<GroupImperativeHandle> | null;
  readonly vGroup: Readonly<GroupImperativeHandle> | null;
};

export const idleContextPicker: ContextPickerSnapshot = {
  mode: "idle",
  preview: undefined,
};

export const nextPickerPreview = (
  current: ContextPickerSnapshot,
  preview: ContextPreview | undefined,
): ContextPickerSnapshot =>
  current.mode === "picking" &&
  current.preview?.path === preview?.path &&
  current.preview?.snippet === preview?.snippet
    ? current
    : { mode: "picking", preview };

export type ContextPickerControl = {
  readonly state: ContextPickerSnapshot;
  readonly toggle: () => void;
  readonly cancel: () => void;
};

export type QuoteTarget = {
  readonly over: (event: Readonly<ReactDragEvent<HTMLElement>>) => void;
  readonly drop: (event: Readonly<ReactDragEvent<HTMLElement>>) => void;
  readonly frameMenu: (event: Readonly<ReactMouseEvent<HTMLElement>>) => void;
  readonly picker?: ContextPickerControl;
};

const Context = createContext<QuoteTarget | undefined>(undefined);

export const quoteTargetScope = {
  Context,
  useTarget: (): QuoteTarget | undefined => use(Context),
} as const;
