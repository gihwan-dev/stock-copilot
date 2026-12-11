import type { ReactElement } from "react";
import type { UiText } from "../lib";
import { useLoadingReveal } from "../platform/tab-room";
import { Icon } from "./Icon";

export type CardActivity = {
  readonly phase: "idle" | "fetching";
  readonly label: UiText;
};
export const ActivityBadge = (props: {
  readonly activity: CardActivity | undefined;
}): ReactElement | null => {
  const phase = useLoadingReveal(props.activity?.phase ?? "idle");
  return props.activity !== undefined && phase === "fetching" ? (
    <span
      role="status"
      aria-live="polite"
      className="inline-flex flex-none items-center gap-space-1 px-space-2 rounded-sm bg-primary-soft text-primary text-size-xs font-medium fade-in-indicator motion-reduce:animate-none"
    >
      <Icon name="refresh-cw" size="icon-sm" />
      <span>{props.activity.label}</span>
    </span>
  ) : null;
};
