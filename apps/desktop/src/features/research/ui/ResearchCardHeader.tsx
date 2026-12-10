import type { ReactElement } from "react";
import { Inline, Text, TimestampText } from "../../../shared/ds";
import type {
  ResearchSection,
  ResearchProgressView,
} from "../../../shared/ipc";
import {
  parseFreeText,
  type Timestamp,
  type DockWidgetLoading,
} from "../../../shared/lib";
import { researchText } from "../messages";

export const researchCardMeta = (
  asOf: Timestamp | null,
): ReactElement | undefined =>
  asOf === null ? undefined : (
    <Inline gap="space-1" align="center">
      <Text variant="caption">{researchText.asOf}</Text>
      <TimestampText value={asOf} />
    </Inline>
  );

const progressActivity = (
  progress: ResearchProgressView,
): DockWidgetLoading => {
  const detail = parseFreeText(
    `${researchText.progressPrefix} ${progress.completed} ${researchText.progressSep} ${progress.total}`,
  );
  return {
    phase: "fetching",
    label: researchText.progressPrefix,
    ...(detail.kind === "ok" ? { detail: detail.value } : {}),
  };
};

export const researchCardActivity = (
  section: ResearchSection | undefined,
  refetching: "yes" | "no",
): DockWidgetLoading => {
  if (section?.progress !== undefined)
    return progressActivity(section.progress);
  const active = section?.status === "refreshing" || refetching === "yes";
  return {
    phase: active ? "fetching" : "idle",
    label: researchText.updatingBadge,
  };
};
