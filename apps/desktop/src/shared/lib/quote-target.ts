import {
  createContext,
  use,
  type DragEvent as ReactDragEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";

export type QuoteTarget = {
  readonly over: (event: Readonly<ReactDragEvent<HTMLElement>>) => void;
  readonly drop: (event: Readonly<ReactDragEvent<HTMLElement>>) => void;
  readonly frameMenu: (event: Readonly<ReactMouseEvent<HTMLElement>>) => void;
};

const Context = createContext<QuoteTarget | undefined>(undefined);

export const quoteTargetScope = {
  Context,
  useTarget: (): QuoteTarget | undefined => use(Context),
} as const;
