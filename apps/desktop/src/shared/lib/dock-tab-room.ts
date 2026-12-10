import { screenPx, type ScreenPx } from "./brand";

export type DockTabRoom = "label" | "compact";
export type DockTabMeasure = {
  readonly room: DockTabRoom;
  readonly wide: ScreenPx;
};
export const dockTabMeasure = (): DockTabMeasure => ({
  room: "label",
  wide: screenPx(0),
});
export const nextDockTabRoom = (
  prev: DockTabMeasure,
  slot: ScreenPx,
  free: ScreenPx,
): DockTabMeasure => {
  const wide = prev.room === "label" ? slot : prev.wide;
  const room = free >= wide ? "label" : "compact";
  return room === prev.room && wide === prev.wide ? prev : { room, wide };
};
