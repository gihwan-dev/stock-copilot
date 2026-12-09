import type { ReactElement } from "react";
import {
  DataText,
  Disclosure,
  Divider,
  Inline,
  Stack,
} from "../../../shared/ds";
import type { ResearchEntryView, ResearchSource } from "../../../shared/ipc";
import {
  parseFreeText,
  type EntityId,
  type ExternalUrl,
  type FreeText,
} from "../../../shared/lib";
import { researchText } from "../messages";
import { ResearchInstrumentAction } from "./DeterministicPanels";
import { ReportBody } from "./ReportBody";

const formatEntryCount = (
  entries: readonly ResearchEntryView[],
): FreeText | undefined => {
  const parsed = parseFreeText(
    `${entries.length.toString()}${researchText.countUnit}`,
  );
  return parsed.kind === "ok" ? parsed.value : undefined;
};

const ExtraEntryBlock = (props: {
  readonly entry: ResearchEntryView;
  readonly citations: readonly ResearchSource[];
  readonly open: (symbol: EntityId) => void;
  readonly reveal: (number: EntityId) => void;
  readonly onOpenLink: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack
    gap="space-1"
    context={{
      label: props.entry.displayName ?? researchText.candidates,
      scopeKind: "item",
    }}
  >
    {props.entry.symbol === null ? (
      []
    ) : (
      <Inline gap="space-2" align="center" wrap="wrap">
        {props.entry.displayName === null ? (
          []
        ) : (
          <DataText value={props.entry.displayName} variant="emphasis" />
        )}
        <DataText value={props.entry.symbol} variant="code" />
        {props.entry.detail === "available" ? (
          <ResearchInstrumentAction
            symbol={props.entry.symbol}
            open={props.open}
          />
        ) : (
          []
        )}
      </Inline>
    )}
    <ReportBody
      body={props.entry.body}
      citations={props.citations}
      onLocalCitation={props.reveal}
      onOpenLink={props.onOpenLink}
    />
  </Stack>
);

export const CandidateExtraEntries = (props: {
  readonly entries: readonly ResearchEntryView[];
  readonly citations: readonly ResearchSource[];
  readonly open: (symbol: EntityId) => void;
  readonly reveal: (number: EntityId) => void;
  readonly onOpenLink: (url: ExternalUrl) => void;
}): ReactElement | null => {
  if (props.entries.length === 0) return null;
  return (
    <Disclosure
      title={researchText.additionalAnalysisToggle}
      detail={formatEntryCount(props.entries)}
    >
      <Stack gap="space-2">
        {props.entries.flatMap((entry, index) => [
          ...(index === 0
            ? []
            : [<Divider key={`sep-${entry.symbol ?? entry.body}`} />]),
          <ExtraEntryBlock
            key={entry.symbol ?? entry.body}
            entry={entry}
            citations={props.citations}
            open={props.open}
            reveal={props.reveal}
            onOpenLink={props.onOpenLink}
          />,
        ])}
      </Stack>
    </Disclosure>
  );
};
