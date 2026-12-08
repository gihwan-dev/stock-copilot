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
export const PositionCell = (props: Content): ReactElement => (
  <td className="px-space-3 py-space-1 border-t-hairline border-line text-right text-body-sm text-ink-muted">
    <div className="h-full flex flex-col justify-center items-end">
      {props.children}
    </div>
  </td>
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
}): ReactElement => (
  <th
    scope="rowgroup"
    colSpan={4}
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
