import type { ReactElement } from "react";
import {
  Badge,
  Disclosure,
  Inline,
  Markdown,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import { briefingCitations } from "../model/citations";
import type { BriefingSummary } from "../../../shared/ipc";
import type { ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingActivity } from "../model/activity";
import { linkVerdict } from "../model/briefings";
import { Sources } from "./BriefingSources";

export const Body = (props: {
  readonly briefing: BriefingSummary;
  readonly onOpenSource: (url: ExternalUrl) => void;
  readonly presentation: "dashboard" | "full";
}): ReactElement => {
  const outcome = props.briefing.outcome;
  switch (outcome.kind) {
    case "completed": {
      const markdown = (
        <Markdown
          appearance="briefing"
          content={outcome.body}
          citations={briefingCitations(outcome.sources)}
          linkAllowed={(url) => linkVerdict(props.briefing, url)}
          onOpenLink={props.onOpenSource}
          scale={props.presentation === "dashboard" ? "body" : "reading"}
        />
      );
      if (props.presentation === "dashboard")
        return outcome.sources.length === 0 ? (
          markdown
        ) : (
          <Stack gap="space-3">
            {markdown}
            <Disclosure title={briefingText("sourceDetails", "ko")}>
              <Sources
                sources={outcome.sources}
                onOpenSource={props.onOpenSource}
              />
            </Disclosure>
          </Stack>
        );
      return (
        <Stack gap="space-3">
          {markdown}
          <Sources
            sources={outcome.sources}
            onOpenSource={props.onOpenSource}
          />
          <Text variant="caption" tone="ink-subtle">
            {briefingText("aiNotice", "ko")}
          </Text>
        </Stack>
      );
    }
    case "failed":
      return (
        <Stack gap="space-1">
          <Text variant="body-sm">{briefingText("failedTitle", "ko")}</Text>
          <Text variant="caption" tone="ink-muted">
            {briefingText(outcome.reason, "ko")}
          </Text>
        </Stack>
      );
  }
};

export const Updating = (): ReactElement => (
  <Badge tone="primary">{briefingText("updating", "ko")}</Badge>
);

export const Stamp = (props: {
  readonly briefing: BriefingSummary;
  readonly activity?: BriefingActivity;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    {[
      <Text key="label" variant="caption" tone="ink-muted">
        {briefingText("finishedAt", "ko")}
      </Text>,
      <TimestampText key="at" value={props.briefing.finishedAt} />,
      ...(props.activity === "updating" ? [<Updating key="updating" />] : []),
    ]}
  </Inline>
);
