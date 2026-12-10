import { useId, useRef, type ReactElement } from "react";
import {
  parseFreeText,
  type DockPanel,
  type DockTabRoom,
  type DockWidgetLoading,
  type FreeText,
} from "../../lib";
import { useTabRoom } from "../../platform/tab-room";
import { Icon } from "../Icon";
import { DataText } from "../Numbers";
import { CitationTooltip } from "../Tooltip";
import { dockTitle } from "./messages";

type Room = DockTabRoom;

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

const compactTip = (
  loading: DockWidgetLoading,
  room: Room,
): FreeText | undefined => {
  if (room === "label" || loading.progress === undefined) return undefined;
  const joined = parseFreeText(`${loading.label} ${loading.progress}`);
  return joined.kind === "ok" ? joined.value : undefined;
};

const Active = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
  readonly room: Room;
}): ReactElement => {
  const id = useId();
  const progress = props.loading.progress;
  const names = [`${id}-panel`, `${id}-label`];
  const tip = compactTip(props.loading, props.room);
  const badge = (
    <span
      data-dock-loading={props.panel}
      role="img"
      title={
        props.room === "compact" && tip === undefined
          ? props.loading.label
          : undefined
      }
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
  return tip === undefined ? (
    badge
  ) : (
    <CitationTooltip detail={tip} trigger={badge} />
  );
};

export const DockLoading = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
}): ReactElement => {
  const slotRef = useRef<HTMLSpanElement>(null);
  const room = useTabRoom(slotRef);
  return (
    <span
      ref={slotRef}
      data-dock-slot={props.panel}
      data-dock-slot-room={room}
      className={
        room === "label"
          ? "inline-flex flex-none w-popover-min-width"
          : "inline-flex flex-none w-control-height"
      }
    >
      {props.loading.phase === "fetching" ? (
        <Active panel={props.panel} loading={props.loading} room={room} />
      ) : (
        <Placeholder loading={props.loading} room={room} />
      )}
    </span>
  );
};
