import { useId, useRef, useState, type ReactElement } from "react";
import {
  parseFreeText,
  type DockPanel,
  type DockTabRoom,
  type DockWidgetLoading,
  type FreeText,
} from "../../lib";
import {
  useFocusHandoff,
  useLoadingReveal,
  useTabRoom,
} from "../../platform/tab-room";
import { Icon } from "../Icon";
import { DataText } from "../Numbers";
import { CitationTooltip } from "../Tooltip";
import { dockText, dockTitle } from "./messages";

type Room = DockTabRoom | "icon";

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

const Stamp = (props: {
  readonly panel: DockPanel;
  readonly stamp: ReactElement;
}): ReactElement => {
  const id = useId();
  return (
    <span
      data-dock-idle=""
      role="group"
      aria-labelledby={`${id}-panel ${id}-stamp`}
      className="inline-flex flex-none items-center px-space-2"
    >
      <span id={`${id}-panel`} className="hidden">
        {dockTitle[props.panel]}
      </span>
      <span id={`${id}-stamp`} className="hidden">
        {dockText.stamp}
      </span>
      <span className="text-size-xs">{props.stamp}</span>
    </span>
  );
};

const Placeholder = (props: {
  readonly loading: DockWidgetLoading;
  readonly room: Room;
}): ReactElement => (
  <span
    className={
      props.room === "label"
        ? "invisible inline-flex flex-1 items-center justify-start gap-space-1 px-space-2 text-size-xs font-medium"
        : "invisible inline-flex flex-1 items-center justify-center text-size-xs font-medium"
    }
  >
    <Spinner motion="still" />
    <span
      data-truncate=""
      title={props.loading.label}
      className={props.room === "label" ? "truncate" : "hidden"}
    >
      {props.loading.label}
    </span>
  </span>
);

const narrowTip = (loading: DockWidgetLoading): FreeText | undefined => {
  const joined = parseFreeText(
    loading.progress === undefined
      ? loading.label
      : `${loading.label} ${loading.progress}`,
  );
  return joined.kind === "ok" ? joined.value : undefined;
};

type FocusState = "in" | "out";

const reach = (room: Room, focus: FocusState): 0 | undefined =>
  room !== "label" || focus === "in" ? 0 : undefined;

const Tipped = (props: {
  readonly tip: FreeText | undefined;
  readonly room: Room;
  readonly badge: ReactElement;
}): ReactElement =>
  props.tip === undefined ? (
    props.badge
  ) : (
    <CitationTooltip
      detail={props.tip}
      trigger={props.badge}
      availability={props.room === "label" ? "disabled" : "enabled"}
    />
  );

const Active = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
  readonly room: Room;
}): ReactElement => {
  const id = useId();
  const badgeRef = useRef<HTMLSpanElement>(null);
  useFocusHandoff(badgeRef);
  const progress = props.loading.progress;
  const [focus, setFocus] = useState<FocusState>("out");
  const tip = narrowTip(props.loading);
  const badge = (
    <span
      ref={badgeRef}
      data-dock-loading={props.panel}
      role="img"
      tabIndex={reach(props.room, focus)}
      onFocus={(): void => {
        setFocus("in");
      }}
      onBlur={(): void => {
        setFocus("out");
      }}
      aria-labelledby={(progress === undefined
        ? [`${id}-panel`, `${id}-label`]
        : [`${id}-panel`, `${id}-label`, `${id}-progress`]
      ).join(" ")}
      className={
        props.room === "label"
          ? "inline-flex flex-1 items-center justify-start gap-space-1 px-space-2 rounded-sm bg-primary-soft text-primary text-size-xs font-medium fade-in-indicator motion-reduce:animate-none focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring focus-visible:outline-offset-focus"
          : "inline-flex flex-1 items-center justify-center rounded-sm bg-primary-soft text-primary text-size-xs font-medium fade-in-indicator motion-reduce:animate-none focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring focus-visible:outline-offset-focus"
      }
    >
      <span id={`${id}-panel`} className="hidden">
        {dockTitle[props.panel]}
      </span>
      <Spinner motion="spin" />
      <span
        id={`${id}-label`}
        data-truncate=""
        title={props.loading.label}
        className={props.room === "label" ? "truncate" : "hidden"}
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
  return <Tipped tip={tip} room={props.room} badge={badge} />;
};

export type DockLoadingPlace = "tabset" | "border";

export const DockLoading = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
  readonly place?: DockLoadingPlace;
  readonly stamp?: ReactElement | undefined;
  readonly report?: ((room: DockTabRoom | undefined) => void) | undefined;
}): ReactElement => {
  const slotRef = useRef<HTMLSpanElement>(null);
  const measured = useTabRoom(slotRef, props.report);
  const room = props.place === "border" ? "icon" : measured;
  const phase = useLoadingReveal(props.loading.phase, props.panel);
  if (room === "label" && props.stamp !== undefined)
    return (
      <span
        ref={slotRef}
        data-dock-slot={props.panel}
        data-dock-slot-room={room}
        className="inline-flex flex-none items-center justify-end w-popover-min-width"
      >
        {phase === "fetching" ? (
          <Active panel={props.panel} loading={props.loading} room="label" />
        ) : null}
        <Stamp panel={props.panel} stamp={props.stamp} />
      </span>
    );
  const content =
    phase === "fetching" ? (
      <Active panel={props.panel} loading={props.loading} room={room} />
    ) : (
      <Placeholder loading={props.loading} room={room} />
    );
  if (room === "icon")
    return (
      <span
        data-dock-slot={props.panel}
        data-dock-slot-room={room}
        className="inline-flex flex-none w-icon-sm"
      >
        {content}
      </span>
    );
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
      {content}
    </span>
  );
};
