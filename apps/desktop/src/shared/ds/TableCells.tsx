import type { ReactElement } from "react";
import type { UiText } from "../lib";
type Content = { readonly children?: UiText | ReactElement | undefined };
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
  widget: "flex flex-col flex-1 bg-surface w-full max-w-full scroll-flex",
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
