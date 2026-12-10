import { useLayoutEffect } from "react";

export const useTabRoom = (): "label" => {
  useLayoutEffect((): void => undefined, []);
  return "label";
};

export const tabRoomProbe = (): "ok" => "ok";
