import { createContext, use, type ReactElement } from "react";
import type { ContextScopeData, UiText } from "../lib";
import { useWidgetTitle } from "./WidgetFrame";
import { useScrollOwner } from "./scroll-owner";
import {
  PositionRowHeader,
  PositionsColumnHeader,
  RowGroupCell,
  StandaloneHeader,
  StickyHeader,
  TableFrame,
  TableRow,
  type Align,
  type CellProps,
  type CellSlot,
  type Density,
  type Frame,
  type Wrap,
} from "./TableCells";
type Children = { readonly children?: ReactElement | readonly ReactElement[] };
const DensityContext = createContext<Density>("normal");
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
  return (
    <DensityContext value={props.dense ?? "normal"}>
      <FrameContext value={frame}>
        <TableFrame
          caption={props.caption}
          empty={props.empty}
          dense={props.dense}
          surface={frame === "standalone" ? "standalone" : "embedded"}
          inWidget={widget === undefined ? "no" : "yes"}
          cardScroll={useScrollOwner() === "card" ? "yes" : "no"}
        >
          {props.children}
        </TableFrame>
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
): ReactElement => (
  <tbody>
    {props.group === undefined ? null : (
      <tr className="h-control-height-sm">
        <RowGroupCell
          label={props.group}
          frame={use(FrameContext) === "positions" ? "positions" : "default"}
        />
      </tr>
    )}
    {props.children}
  </tbody>
);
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
const embeddedHeaderStyles = {
  start: "text-left px-space-3 py-space-2 text-ink-muted text-label",
  end: "whitespace-nowrap text-right px-space-3 py-space-2 text-ink-muted text-label",
} as const;
const StandaloneColumnHeader = (props: {
  readonly align: Align;
  readonly children: CellProps["children"];
}): ReactElement => (
  <StandaloneHeader align={props.align}>
    {props.align === "end" ? (
      <span className="whitespace-nowrap">{props.children}</span>
    ) : (
      props.children
    )}
  </StandaloneHeader>
);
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
    return (
      <StandaloneColumnHeader align={align}>
        {props.children}
      </StandaloneColumnHeader>
    );
  return (
    <th scope="col" className={embeddedHeaderStyles[align]}>
      {props.children}
    </th>
  );
};
const cellClasses = {
  "normal-start-wrap":
    "h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-left",
  "normal-start-nowrap":
    "whitespace-nowrap h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-left",
  "normal-end-wrap":
    "h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-right",
  "normal-end-nowrap":
    "whitespace-nowrap h-row-height px-space-3 py-space-1 border-t-hairline border-line text-body text-right",
  "dense-start-wrap":
    "h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-left",
  "dense-start-nowrap":
    "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-left",
  "dense-end-wrap":
    "h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-right",
  "dense-end-nowrap":
    "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 border-t-hairline border-line text-body-sm text-right",
  "compact-start-wrap":
    "py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-left",
  "compact-start-nowrap":
    "whitespace-nowrap py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-left",
  "compact-end-wrap":
    "py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-right",
  "compact-end-nowrap":
    "whitespace-nowrap py-gap-hairline px-space-2 border-t-hairline border-line text-body-sm text-right",
} as const;
const headerClasses = {
  "normal-start-wrap":
    "h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-left",
  "normal-start-nowrap":
    "whitespace-nowrap h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-left",
  "normal-end-wrap":
    "h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-right",
  "normal-end-nowrap":
    "whitespace-nowrap h-row-height px-space-3 py-space-1 font-regular border-t-hairline border-line text-body text-right",
  "dense-start-wrap":
    "h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-left",
  "dense-start-nowrap":
    "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-left",
  "dense-end-wrap":
    "h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-right",
  "dense-end-nowrap":
    "whitespace-nowrap h-row-height-dense px-space-3 py-space-1 font-regular border-t-hairline border-line text-body-sm text-right",
  "compact-start-wrap":
    "py-gap-hairline px-space-2 font-regular border-t-hairline border-line text-body-sm text-left",
  "compact-start-nowrap":
    "whitespace-nowrap py-gap-hairline px-space-2 font-regular border-t-hairline border-line text-body-sm text-left",
  "compact-end-wrap":
    "py-gap-hairline px-space-2 font-regular border-t-hairline border-line text-body-sm text-right",
  "compact-end-nowrap":
    "whitespace-nowrap py-gap-hairline px-space-2 font-regular border-t-hairline border-line text-body-sm text-right",
} as const;
const StyledCell = (props: {
  readonly slot: CellSlot;
  readonly children: CellProps["children"];
}): ReactElement => (
  <td className={cellClasses[props.slot]}>{props.children}</td>
);
const StyledRowHeader = (props: {
  readonly slot: CellSlot;
  readonly children: CellProps["children"];
}): ReactElement => (
  <th scope="row" className={headerClasses[props.slot]}>
    {props.children}
  </th>
);
const Cell = (props: CellProps): ReactElement => {
  const dense = use(DensityContext);
  const align = props.align ?? "start";
  const wrap = props.wrap ?? (align === "end" ? "nowrap" : "wrap");
  if (use(FrameContext) === "positions")
    return (
      <td className="whitespace-nowrap px-space-3 py-space-1 border-t-hairline border-line text-right text-body-sm text-ink-muted">
        <div className="h-full flex flex-col justify-center items-end">
          {props.children}
        </div>
      </td>
    );
  return (
    <StyledCell slot={`${dense}-${align}-${wrap}`}>{props.children}</StyledCell>
  );
};
const defaultHeaderWrap = (align: Align, dense: Density): Wrap =>
  align === "end" || dense === "compact" ? "nowrap" : "wrap";
const RowHeader = (props: CellProps): ReactElement => {
  const dense = use(DensityContext);
  const align = props.align ?? "start";
  const frame = use(FrameContext);
  if (frame === "positions" && dense !== "compact")
    return <PositionRowHeader>{props.children}</PositionRowHeader>;
  if (frame === "currency" && dense !== "compact")
    return (
      <StyledRowHeader slot={`dense-start-${props.wrap ?? "nowrap"}`}>
        {props.children}
      </StyledRowHeader>
    );
  const wrap = props.wrap ?? defaultHeaderWrap(align, dense);
  return (
    <StyledRowHeader slot={`${dense}-${align}-${wrap}`}>
      {props.children}
    </StyledRowHeader>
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
