import type { ReactElement } from "react";
import type { DockPanel, DockWidgetLoading } from "../../lib";
import { Icon } from "../Icon";
import { CitationTooltip } from "../Tooltip";
import { dockText } from "./messages";

export const DockLoading = (props: {
  readonly panel: DockPanel;
  readonly loading: DockWidgetLoading;
}): ReactElement => {
  const active = props.loading.phase === "fetching";
  const badge = (
    <span className="inline-flex flex-none items-center gap-space-1 px-space-2 rounded-sm bg-primary-soft text-primary text-size-xs font-medium">
      <Icon name="refresh-cw" size="icon-sm" />
      <span>{dockText.refreshing}</span>
    </span>
  );
  return (
    <span
      className={
        active ? "inline-flex flex-none" : "invisible inline-flex flex-none"
      }
      role="status"
      aria-live="polite"
      data-dock-loading={active ? props.panel : undefined}
      aria-label={props.loading.label}
      title={props.loading.label}
    >
      {active && props.loading.detail !== undefined ? (
        <CitationTooltip detail={props.loading.detail} trigger={badge} />
      ) : (
        badge
      )}
    </span>
  );
};
