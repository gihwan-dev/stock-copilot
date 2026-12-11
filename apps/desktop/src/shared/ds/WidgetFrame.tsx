import { createContext, use, useMemo, type ReactElement } from "react";
import type { DockPanel, DockWidgetLoading, UiText } from "../lib";
import { useWidgetAppearance } from "./AppFrame";

const frameClasses = {
  "0": "flex flex-col w-full bg-surface",
  "4": "flex flex-col w-full bg-surface p-space-1",
  "8": "flex flex-col w-full bg-surface p-space-2",
  "16": "flex flex-col w-full bg-surface p-space-4",
} as const;

export type WidgetMetaPlace = "frame" | "card";
export type CardActivity = {
  readonly phase: "idle" | "fetching";
  readonly label: UiText;
};
type Widget = {
  readonly title: UiText;
  readonly presentation: "static" | "tab";
  readonly meta: WidgetMetaPlace;
};
const WidgetContext = createContext<Widget | undefined>(undefined);
export const useWidgetContext = (): Widget | undefined => use(WidgetContext);
export const useCardMetaPlace = (title: UiText | undefined): WidgetMetaPlace =>
  use(WidgetContext)?.meta === "frame" && title === undefined
    ? "frame"
    : "card";
export const useWidgetTitle = (): UiText | undefined => {
  const widget = useWidgetContext();
  return widget?.presentation === "tab" ? widget.title : undefined;
};

type Props = {
  readonly presentation?: "static" | "tab";
  readonly loading: DockWidgetLoading;
  readonly panel: DockPanel;
  readonly title: UiText;
  readonly meta?: WidgetMetaPlace;
  readonly children: ReactElement;
};
const FrameBody = (props: {
  readonly loading: DockWidgetLoading;
  readonly panel: DockPanel;
  readonly title: UiText;
  readonly inset: "0" | "4" | "8" | "16";
  readonly children: ReactElement;
}): ReactElement => (
  <div
    data-widget-frame={props.panel}
    data-widget-loading={props.loading.phase}
    data-context-scope="frame"
    data-context-label={props.title}
    className={frameClasses[props.inset]}
    id={props.panel === "briefing" ? "daily-briefing" : props.panel}
    tabIndex={-1}
  >
    {props.children}
  </div>
);
export const WidgetFrame = (props: Props): ReactElement => {
  const appearance = useWidgetAppearance();
  const widget = useMemo<Widget>(
    () => ({
      title: props.title,
      presentation: props.presentation ?? "tab",
      meta: props.meta ?? "card",
    }),
    [props.title, props.presentation, props.meta],
  );
  return (
    <WidgetContext value={widget}>
      <FrameBody
        loading={props.loading}
        panel={props.panel}
        title={props.title}
        inset={appearance.padding}
      >
        {props.children}
      </FrameBody>
    </WidgetContext>
  );
};
