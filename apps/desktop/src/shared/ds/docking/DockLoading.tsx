import { useId, type ReactElement } from "react";
import type { DockPanel, DockWidgetLoading } from "../../lib";
import { Icon } from "../Icon";
import { DataText } from "../Numbers";
import { dockTitle } from "./messages";

type Room = "label" | "compact";

type Motion = "spin" | "still";

const Spinner = (props: { readonly motion: Motion }): ReactElement => (
  <span
    className={
      props.motion === "spin"
        ? "inline-flex flex-none spin-indicator motion-reduce:animate-none"
        : "inline-flex flex-none"
    }
  >
    <Icon name="refresh-cw" size="icon-sm" />
  </span>
);

const Placeholder = (props: {
  readonly loading: DockWidgetLoading;
  readonly room: Room;
}): ReactElement => (
  <span className="invisible inline-flex flex-1 items-center justify-center gap-space-1 px-space-2 rounded-sm text-size-xs font-medium">
    <Spinner motion="still" />
    <span
      data-truncate=""
      title={props.loading.label}
      className={props.room === "label" ? "flex-1 truncate" : "hidden"}
    >
      {props.loading.label}
    </span>
  </span>
);

const Active = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
  readonly room: Room;
}): ReactElement => {
  const id = useId();
  const progress = props.loading.progress;
  const names = [`${id}-panel`, `${id}-label`];
  return (
    <span
      data-dock-loading={props.panel}
      role="img"
      title={props.room === "compact" ? props.loading.label : undefined}
      aria-labelledby={(progress === undefined
        ? names
        : [...names, `${id}-progress`]
      ).join(" ")}
      className="inline-flex flex-1 items-center justify-center gap-space-1 px-space-2 rounded-sm bg-primary-soft text-primary text-size-xs font-medium"
    >
      <span id={`${id}-panel`} className="hidden">
        {dockTitle[props.panel]}
      </span>
      <Spinner motion="spin" />
      <span
        id={`${id}-label`}
        data-truncate=""
        title={props.loading.label}
        className={props.room === "label" ? "flex-1 truncate" : "hidden"}
      >
        {props.loading.label}
      </span>
      {progress === undefined ? null : (
        <span
          id={`${id}-progress`}
          className={
            props.room === "label" ? "inline-flex flex-none" : "hidden"
          }
        >
          <DataText value={progress} variant="caption" />
        </span>
      )}
    </span>
  );
};

export const DockLoading = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
  readonly room: Room;
}): ReactElement => (
  <span
    data-dock-slot={props.panel}
    data-dock-slot-room={props.room}
    className={
      props.room === "label"
        ? "inline-flex flex-none w-popover-min-width"
        : "inline-flex flex-none w-control-height"
    }
  >
    {props.loading.phase === "fetching" ? (
      <Active panel={props.panel} loading={props.loading} room={props.room} />
    ) : (
      <Placeholder loading={props.loading} room={props.room} />
    )}
  </span>
);
