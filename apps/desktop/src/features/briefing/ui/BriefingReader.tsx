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
import type { EntityId, ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingActivity } from "../model/activity";
import type { BriefingRun } from "../model/runs";
import { linkVerdict } from "../model/briefings";
import { Digest, DigestGlance } from "./BriefingDigest";
import { Sources } from "./BriefingSources";

type BodyProps = {
  readonly briefing: BriefingSummary;
  readonly onOpenSource: (url: ExternalUrl) => void;
  readonly onOpenInstrument?: ((symbol: EntityId) => void) | undefined;
  readonly presentation: "dashboard" | "full";
  readonly run?: BriefingRun | undefined;
};

const Narrative = (props: {
  readonly config: BodyProps;
  readonly outcome: Extract<BriefingSummary["outcome"], { kind: "completed" }>;
}): ReactElement => {
  const { config, outcome } = props;
  const markdown = (
    <Markdown
      appearance="briefing"
      content={outcome.body}
      citations={briefingCitations(outcome.sources)}
      linkAllowed={(url) => linkVerdict(config.briefing, url)}
      onOpenLink={config.onOpenSource}
      scale={config.presentation === "dashboard" ? "body" : "reading"}
    />
  );
  if (config.presentation === "dashboard")
    return outcome.sources.length === 0 ? (
      markdown
    ) : (
      <Stack gap="space-3">
        {markdown}
        <Disclosure title={briefingText("sourceDetails", "ko")}>
          <Sources
            sources={outcome.sources}
            onOpenSource={config.onOpenSource}
          />
        </Disclosure>
      </Stack>
    );
  return (
    <Stack gap="space-3">
      {markdown}
      <Sources sources={outcome.sources} onOpenSource={config.onOpenSource} />
      <Text variant="caption" tone="ink-subtle">
        {briefingText("aiNotice", "ko")}
      </Text>
    </Stack>
  );
};

export const Body = (props: BodyProps): ReactElement => {
  const outcome = props.briefing.outcome;
  switch (outcome.kind) {
    case "completed":
      return Narrative({ config: props, outcome });
    case "digest":
      return props.presentation === "dashboard" ? (
        <DigestGlance digest={outcome.digest} />
      ) : (
        <Digest
          digest={outcome.digest}
          sources={outcome.sources}
          open={{
            source: props.onOpenSource,
            instrument: props.onOpenInstrument,
          }}
          run={props.run}
        />
      );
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
  readonly freshness?: "market" | "record" | undefined;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    {[
      <Text key="label" variant="caption" tone="ink-muted">
        {briefingText("finishedAt", "ko")}
      </Text>,
      <TimestampText
        key="at"
        value={props.briefing.finishedAt}
        freshness={props.freshness ?? "market"}
      />,
      ...(props.activity === "updating" ? [<Updating key="updating" />] : []),
    ]}
  </Inline>
);
