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

const checking = {
  holdings: researchText.holdingsChecking,
  candidates: researchText.candidatesChecking,
  economy: researchText.economyChecking,
} as const;

const progressActivity = (
  progress: ResearchProgressView,
): DockWidgetLoading => {
  const count = parseFreeText(
    `${progress.completed}${researchText.progressSep}${progress.total}`,
  );
  return {
    phase: "fetching",
    label: researchText.progressPrefix,
    ...(count.kind === "ok" ? { progress: count.value } : {}),
  };
};

export const researchCardActivity = (
  topic: keyof typeof checking,
  section: ResearchSection | undefined,
  refetching: "yes" | "no",
): DockWidgetLoading => {
  if (section?.progress !== undefined)
    return progressActivity(section.progress);
  const active = section?.status === "refreshing" || refetching === "yes";
  return {
    phase: active ? "fetching" : "idle",
    label: checking[topic],
  };
};
