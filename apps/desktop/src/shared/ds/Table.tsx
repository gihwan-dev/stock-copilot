import { createContext, use, type ReactElement } from "react";
import type { ContextScopeData, UiText } from "../lib";
import { ScrollArea } from "./ScrollArea";
import { useWidgetTitle } from "./WidgetFrame";
import { useScrollOwner } from "./scroll-owner";
import {
  PositionRowHeader,
  PositionsColumnHeader,
  RowGroupCell,
  StandaloneHeader,
  StickyHeader,
  TableElement,
  TableRow,
  TableSurface,
} from "./TableCells";
type Children = { readonly children?: ReactElement | readonly ReactElement[] };

type Density = "normal" | "dense" | "compact";
const DensityContext = createContext<Density>("normal");
type Frame = "standalone" | "embedded" | "positions" | "currency";
const FrameContext = createContext<Frame>("standalone");
type RootProps = Children & {
  readonly caption?: UiText | undefined;
  readonly empty?: UiText;
  readonly dense?: Density;
  readonly frame?: Frame;
};
const Root = (props: RootProps): ReactElement => {
  const widget = useWidgetTitle();
  const frame = props.frame ?? "standalone";
  const surface = frame === "standalone" ? "standalone" : "embedded";
  const renderedTable = (
    <TableElement
      caption={props.caption}
      empty={props.empty}
      dense={props.dense}
      inWidget={widget === undefined ? "no" : "yes"}
    >
      {props.children}
    </TableElement>
  );
  return (
    <DensityContext value={props.dense ?? "normal"}>
      <FrameContext value={frame}>
        <TableSurface mode={widget === undefined ? surface : "widget"}>
          {useScrollOwner() === "card" && widget === undefined ? (
            renderedTable
          ) : (
            <ScrollArea direction="horizontal">{renderedTable}</ScrollArea>
          )}
        </TableSurface>
      </FrameContext>
    </DensityContext>
  );
};
const Head = (props: Children): ReactElement => {
  const owner = useScrollOwner();
  const widget = useWidgetTitle();
  if (owner === "card" && widget === undefined)
    return (
      <thead className="h-control-height-sm sticky top-border-hairline z-sticky bg-surface-sunken">
        {props.children}
      </thead>
    );
  return (
    <thead
      className={
        owner === "card"
          ? "h-control-height-sm bg-surface-sunken"
          : "h-control-height-sm"
      }
    >
      {props.children}
    </thead>
  );
};
const Body = (
  props: Children & { readonly group?: UiText | undefined },
): ReactElement => {
  const frame = use(FrameContext) === "positions" ? "positions" : "default";
  return (
    <tbody>
      {props.group === undefined ? null : (
        <tr className="h-control-height-sm">
          <RowGroupCell label={props.group} frame={frame} />
        </tr>
      )}
      {props.children}
    </tbody>
  );
};
const Row = (
  props: Children & { readonly context?: ContextScopeData | undefined },
): ReactElement => (
  <TableRow
    embedded={use(FrameContext) === "embedded" ? "yes" : "no"}
    context={props.context}
  >
    {props.children}
  </TableRow>
);
type CellProps = {
  readonly children?: UiText | ReactElement;
  readonly align?: "start" | "end";
  readonly wrap?: "wrap" | "nowrap";
};
const embeddedHeaderStyles = {
  start: "text-left px-space-3 py-space-2 text-ink-muted text-label",
  end: "whitespace-nowrap text-right px-space-3 py-space-2 text-ink-muted text-label",
} as const;
const ColumnHeader = (props: CellProps): ReactElement => {
  const owner = useScrollOwner();
  const frame = use(FrameContext);
  const align = props.align ?? "start";
  if (owner === "card")
    return (
      <StickyHeader
        alignment={frame === "positions" && align === "start" ? "name" : align}
      >
        <span className="whitespace-nowrap">{props.children}</span>
      </StickyHeader>
    );
  if (frame === "positions" && align === "start")
    return <PositionsColumnHeader>{props.children}</PositionsColumnHeader>;
  if (frame === "standalone")
    return <StandaloneHeader align={align}>{props.children}</StandaloneHeader>;
  return (
    <th scope="col" className={embeddedHeaderStyles[align]}>
      {props.children}
    </th>
  );
};
const normalCells = {
  start: "h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-left",
  end: "whitespace-nowrap h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-right",
} as const;
const denseCells = {
  start: "h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-left",
  end: "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-right",
} as const;
const normalHeaders = {
  start: "h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-left",
  end: "whitespace-nowrap h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-right",
} as const;
const denseHeaders = {
  start: "h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-left",
  end: "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-right",
} as const;
const compactCells = {
  start: "py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-left",
  end: "whitespace-nowrap py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-right",
} as const;
const compactHeaders = {
  start:
    "whitespace-nowrap py-gap-hairline px-space-2 font-regular border-t-hairline border-line text-body-sm text-left",
  end: "whitespace-nowrap py-gap-hairline px-space-2 font-regular border-t-hairline border-line text-body-sm text-right",
} as const;
const NowrapCell = (props: {
  readonly dense: Density;
  readonly children: CellProps["children"];
}): ReactElement =>
  props.dense === "compact" ? (
    <td className="whitespace-nowrap py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-left">
      {props.children}
    </td>
  ) : (
    <td
      className={
        props.dense === "dense"
          ? "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-left"
          : "whitespace-nowrap h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-left"
      }
    >
      {props.children}
    </td>
  );
const NowrapHeader = (props: {
  readonly dense: Density;
  readonly children: CellProps["children"];
}): ReactElement => (
  <th
    scope="row"
    className={
      props.dense === "dense"
        ? "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-left"
        : "whitespace-nowrap h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-left"
    }
  >
    {props.children}
  </th>
);
const Cell = (props: CellProps): ReactElement => {
  const dense = use(DensityContext);
  const align = props.align ?? "start";
  if (use(FrameContext) === "positions")
    return (
      <td className="whitespace-nowrap px-space-3 py-space-1 border-t-hairline border-line text-right text-body-sm text-ink-muted">
        <div className="h-full flex flex-col justify-center items-end">
          {props.children}
        </div>
      </td>
    );
  if (props.wrap === "nowrap" && align === "start")
    return <NowrapCell dense={dense}>{props.children}</NowrapCell>;
  if (dense === "compact")
    return <td className={compactCells[align]}>{props.children}</td>;
  return (
    <td className={dense === "dense" ? denseCells[align] : normalCells[align]}>
      {props.children}
    </td>
  );
};
const RowHeader = (props: CellProps): ReactElement => {
  const dense = use(DensityContext);
  const align = props.align ?? "start";
  const frame = use(FrameContext);
  if (dense === "compact")
    return <th scope="row" className={compactHeaders[align]}>{props.children}</th>;
  if (frame === "currency")
    return <NowrapHeader dense="dense">{props.children}</NowrapHeader>;
  if (frame === "positions")
    return <PositionRowHeader>{props.children}</PositionRowHeader>;
  if (props.wrap === "nowrap" && align === "start")
    return <NowrapHeader dense={dense}>{props.children}</NowrapHeader>;
  return (
    <th scope="row" className={dense === "dense" ? denseHeaders[align] : normalHeaders[align]}>
      {props.children}
    </th>
  );
};
export const Table = {
  Root,
  Head,
  Body,
  Row,
  Header: ColumnHeader,
  RowHeader,
  Cell,
} as const;
