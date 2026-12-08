import type { ReactElement } from "react";
import { DataText, Inline, Text, TimestampText } from "../../../shared/ds";
import type {
  ResearchProgressView,
  ResearchSection,
} from "../../../shared/ipc";
import type { Timestamp, UiText } from "../../../shared/lib";
import { researchText } from "../messages";

export const researchCardMeta = (
  asOf: Timestamp | null,
  progress: ResearchProgressView | undefined,
): ReactElement | undefined => {
  if (asOf === null && progress === undefined) return undefined;
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      {progress === undefined ? (
        []
      ) : (
        <Inline gap="space-1" align="center">
          <Text variant="caption" tone="ink-muted">
            {researchText.progressPrefix}
          </Text>
          <DataText value={progress.completed} variant="caption" />
          <Text variant="caption" tone="ink-muted">
            {researchText.progressSep}
          </Text>
          <DataText value={progress.total} variant="caption" />
        </Inline>
      )}
      {asOf === null ? (
        []
      ) : (
        <Inline gap="space-1" align="center">
          <Text variant="caption">{researchText.asOf}</Text>
          <TimestampText value={asOf} />
        </Inline>
      )}
    </Inline>
  );
};

export const researchCardActivity = (
  section: ResearchSection | undefined,
  refetching: "yes" | "no",
): { readonly phase: "idle" | "fetching"; readonly label: UiText } => {
  if (section?.progress !== undefined) {
    return { phase: "fetching", label: researchText.progressPrefix };
  }
  const active = section?.status === "refreshing" || refetching === "yes";
  return {
    phase: active ? "fetching" : "idle",
    label: researchText.updatingBadge,
  };
};
