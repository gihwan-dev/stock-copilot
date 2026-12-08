import type { ReactElement } from "react";
import { text, type ContextScopeData, type UiText } from "../lib";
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
export const TableSurface = (props: {
  readonly mode: "embedded" | "standalone" | "widget";
  readonly children: ReactElement;
}): ReactElement => (
  <div data-widget-table="" className={surfaceClasses[props.mode]}>
    {props.children}
  </div>
);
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
export const EmptyTableBody = (props: {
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
