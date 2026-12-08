import type { ReactElement } from "react";
import { text, type ContextScopeData, type UiText } from "../lib";
import { ScrollArea } from "./ScrollArea";
export type Density = "normal" | "dense" | "compact";
export type Align = "start" | "end";
export type Wrap = "wrap" | "nowrap";
export type Frame = "standalone" | "embedded" | "positions" | "currency";
export type CellProps = {
  readonly children?: UiText | ReactElement;
  readonly align?: Align;
  readonly wrap?: Wrap;
};
export type CellSlot =
  | "normal-start-wrap"
  | "normal-start-nowrap"
  | "normal-end-wrap"
  | "normal-end-nowrap"
  | "dense-start-wrap"
  | "dense-start-nowrap"
  | "dense-end-wrap"
  | "dense-end-nowrap"
  | "compact-start-wrap"
  | "compact-start-nowrap"
  | "compact-end-wrap"
  | "compact-end-nowrap";
type Content = { readonly children?: UiText | ReactElement | undefined };
type RowChildren = {
  readonly children?: ReactElement | readonly ReactElement[] | undefined;
};
const stickyHeaderStyles = {
  start: "text-left bg-surface-sunken text-ink-muted text-label",
  end: "text-right bg-surface-sunken text-ink-muted text-label",
  name: "w-full text-left bg-surface-sunken text-ink-muted text-label",
} as const;
export const StickyHeader = (props: {
  readonly alignment: "start" | "end" | "name";
  readonly children: UiText | ReactElement | undefined;
}): ReactElement => (
  <th scope="col" className={stickyHeaderStyles[props.alignment]}>
    <span className="block px-space-3 py-space-2 border-b-hairline border-solid border-line">
      {props.children}
    </span>
  </th>
);
const surfaceClasses = {
  standalone:
    "bg-surface border-hairline border-solid border-line rounded-lg max-w-full scroll-flex",
  embedded: "bg-surface max-w-full scroll-flex",
  widget: "flex flex-col flex-1 bg-surface w-full max-w-full",
} as const;
export const TableFrame = (props: {
  readonly caption?: UiText | undefined;
  readonly empty?: UiText | undefined;
  readonly dense?: "normal" | "dense" | "compact" | undefined;
  readonly surface: "embedded" | "standalone";
  readonly inWidget: "yes" | "no";
  readonly cardScroll: "yes" | "no";
  readonly children?: ReactElement | readonly ReactElement[] | undefined;
}): ReactElement => {
  const renderedTable = (
    <TableElement
      caption={props.caption}
      empty={props.empty}
      dense={props.dense}
      inWidget={props.inWidget}
    >
      {props.children}
    </TableElement>
  );
  return (
    <TableSurface mode={props.inWidget === "no" ? props.surface : "widget"}>
      {props.cardScroll === "yes" && props.inWidget === "no" ? (
        renderedTable
      ) : (
        <ScrollArea direction="horizontal">{renderedTable}</ScrollArea>
      )}
    </TableSurface>
  );
};
export const PositionRowHeader = (props: Content): ReactElement => (
  <th
    scope="row"
    className="px-space-3 py-space-1 border-t-hairline border-line text-left font-regular"
  >
    <div className="h-full flex flex-col justify-center items-start">
      {props.children}
    </div>
  </th>
);
const EmptyTableBody = (props: {
  readonly empty?: UiText | undefined;
}): ReactElement => (
  <tbody>
    <tr>
      <td className="py-space-8 px-space-3 text-center text-ink-muted">
        {props.empty ?? text("ds.tableEmpty", "ko")}
      </td>
    </tr>
  </tbody>
);
export const RowGroupCell = (props: {
  readonly label: UiText;
  readonly frame: "positions" | "default";
}): ReactElement => (
  <th
    scope="rowgroup"
    colSpan={props.frame === "positions" ? 5 : 4}
    className="text-left px-space-3 py-space-2 border-t-hairline border-b-hairline border-line-strong text-label text-ink-muted bg-surface-sunken"
  >
    {props.label}
  </th>
);
const standaloneHeaderStyles = {
  start:
    "text-left px-space-3 py-space-2 bg-surface-sunken text-ink-muted text-label",
  end: "text-right px-space-3 py-space-2 bg-surface-sunken text-ink-muted text-label",
} as const;
export const StandaloneHeader = (props: {
  readonly align: "start" | "end";
  readonly children: UiText | ReactElement | undefined;
}): ReactElement => (
  <th scope="col" className={standaloneHeaderStyles[props.align]}>
    {props.children}
  </th>
);
export const PositionsColumnHeader = (props: Content): ReactElement => (
  <th
    scope="col"
    className="w-full text-left px-space-3 py-space-2 text-ink-muted text-label"
  >
    {props.children}
  </th>
);
const TableSurface = (props: {
  readonly mode: "embedded" | "standalone" | "widget";
  readonly children: ReactElement;
}): ReactElement => (
  <div data-widget-table="" className={surfaceClasses[props.mode]}>
    {props.children}
  </div>
);
const TableElement = (props: {
  readonly children?: ReactElement | readonly ReactElement[] | undefined;
  readonly caption?: UiText | undefined;
  readonly empty?: UiText | undefined;
  readonly dense?: "normal" | "dense" | "compact" | undefined;
  readonly inWidget: "yes" | "no";
}): ReactElement => (
  <table
    className={
      props.inWidget === "no"
        ? "w-full h-full border-collapse tabular-nums"
        : "w-full flex-1 border-collapse tabular-nums"
    }
  >
    {props.caption === undefined ? null : (
      <caption
        className={
          props.dense === "compact"
            ? "text-left px-space-2 py-space-1 text-body-sm text-ink-muted"
            : "text-left p-space-3 text-body-sm text-ink-muted"
        }
      >
        {props.caption}
      </caption>
    )}
    {props.children ?? <EmptyTableBody empty={props.empty} />}
  </table>
);
export const TableRow = (
  props: RowChildren & {
    readonly embedded: "yes" | "no";
    readonly context?: ContextScopeData | undefined;
  },
): ReactElement => {
  const scope =
    props.context === undefined
      ? undefined
      : (props.context.scopeKind ?? "item");
  return props.embedded === "yes" ? (
    <tr
      data-context-scope={scope}
      data-context-label={props.context?.label}
      data-context-summary={props.context?.summary}
    >
      {props.children}
    </tr>
  ) : (
    <tr
      data-context-scope={scope}
      data-context-label={props.context?.label}
      data-context-summary={props.context?.summary}
      className="hover:bg-surface-sunken"
    >
      {props.children}
    </tr>
  );
};
