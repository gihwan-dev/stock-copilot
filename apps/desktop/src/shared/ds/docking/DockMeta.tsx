import { useCallback, useRef, type ReactElement } from "react";
import type { DockPanel, DockTabRoom } from "../../lib";
import { useTabRoom } from "../../platform/tab-room";

export type DockMetaMark = (
  panel: DockPanel,
  room: DockTabRoom | undefined,
) => void;

export const DockMeta = (props: {
  readonly panel: DockPanel;
  readonly meta: ReactElement;
  readonly mark: DockMetaMark;
}): ReactElement => {
  const slotRef = useRef<HTMLSpanElement>(null);
  const { panel, mark } = props;
  const report = useCallback(
    (room: DockTabRoom | undefined): void => {
      mark(panel, room);
    },
    [mark, panel],
  );
  const room = useTabRoom(slotRef, report);
  return (
    <span
      ref={slotRef}
      data-dock-meta={panel}
      data-dock-meta-room={room}
      className={
        room === "label"
          ? "inline-flex flex-none items-center justify-end w-popover-min-width px-space-2"
          : "hidden"
      }
    >
      {room === "label" ? props.meta : null}
    </span>
  );
};
