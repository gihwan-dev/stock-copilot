import type { ReactElement } from "react";
import {
  Badge,
  Button,
  DataText,
  Inline,
  Stack,
  Text,
} from "../../../shared/ds";
import type { BriefingSourceView } from "../../../shared/ipc";
import type {
  BriefingCauseKind,
  BriefingCauseView,
  BriefingEntryView,
} from "../model/digest";
import type { EntityId, ExternalUrl } from "../../../shared/lib";
import { briefingText, type BriefingMessageKey } from "../messages";
import type { BriefingRun } from "../model/runs";
import { Figure } from "./BriefingFigure";
import { RunControl, runVisibility } from "./BriefingRun";
import { SourceRow } from "./BriefingSources";

export type Open = {
  readonly source: (url: ExternalUrl) => void;
  readonly instrument: ((symbol: EntityId) => void) | undefined;
};

const causeKeys = {
  disclosure: "causeDisclosure",
  inquiry: "causeInquiry",
  "ex-dividend": "causeExDividend",
  news: "causeNews",
  supply: "causeSupply",
  market: "causeMarket",
} as const satisfies Record<BriefingCauseKind, BriefingMessageKey>;

export const Cited = (props: {
  readonly cites: readonly EntityId[];
  readonly sources: readonly BriefingSourceView[];
  readonly onOpenSource: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack gap="space-1">
    {props.sources
      .filter(
        (source) =>
          source.cite !== undefined && props.cites.includes(source.cite),
      )
      .map((source): ReactElement => (
        <SourceRow
          key={source.id}
          source={source}
          onOpenSource={props.onOpenSource}
        />
      ))}
  </Stack>
);

const Cause = (props: {
  readonly cause: BriefingCauseView;
  readonly sources: readonly BriefingSourceView[];
  readonly onOpenSource: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack gap="space-1">
    <Inline gap="space-2" align="center" wrap="wrap">
      <Badge>{briefingText(causeKeys[props.cause.kind], "ko")}</Badge>
      <DataText value={props.cause.text} variant="body-sm" />
    </Inline>
    <Cited
      cites={props.cause.cites}
      sources={props.sources}
      onOpenSource={props.onOpenSource}
    />
  </Stack>
);

const CauseGroup = (props: {
  readonly group: BriefingMessageKey;
  readonly causes: readonly BriefingCauseView[];
  readonly sources: readonly BriefingSourceView[];
  readonly onOpenSource: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack gap="space-2">
    {[
      <Text key="title" variant="label">
        {briefingText(props.group, "ko")}
      </Text>,
      ...props.causes.flatMap((cause, index): readonly ReactElement[] => [
        <Cause
          key={`${props.group}-${index.toString()}`}
          cause={cause}
          sources={props.sources}
          onOpenSource={props.onOpenSource}
        />,
      ]),
    ]}
  </Stack>
);

const Conflicts = (props: {
  readonly entry: BriefingEntryView;
  readonly sources: readonly BriefingSourceView[];
  readonly onOpenSource: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack gap="space-2">
    {[
      <Inline key="title" gap="space-2" align="center" wrap="wrap">
        <Badge tone="alert" outline="visible">
          {briefingText("conflictTitle", "ko")}
        </Badge>
        <Text variant="caption" tone="ink-muted">
          {briefingText("conflictBody", "ko")}
        </Text>
      </Inline>,
      ...props.entry.conflicts.flatMap(
        (conflict, index): readonly ReactElement[] => [
          <Cited
            key={`conflict-${index.toString()}`}
            cites={[conflict.first, conflict.second]}
            sources={props.sources}
            onOpenSource={props.onOpenSource}
          />,
        ],
      ),
    ]}
  </Stack>
);

const groups = (props: {
  readonly entry: BriefingEntryView;
  readonly sources: readonly BriefingSourceView[];
  readonly open: Open;
}): readonly ReactElement[] =>
  (
    [
      ["confirmed", "confirmedCauses"],
      ["candidate", "candidateCauses"],
    ] as const
  ).flatMap(([certainty, group]): readonly ReactElement[] => {
    const causes = props.entry.causes.filter(
      (cause) => cause.certainty === certainty,
    );
    return causes.length === 0
      ? []
      : [
          <CauseGroup
            key={certainty}
            group={group}
            causes={causes}
            sources={props.sources}
            onOpenSource={props.open.source}
          />,
        ];
  });

const actionsOf = (props: {
  readonly entry: BriefingEntryView;
  readonly open: Open;
  readonly run?: BriefingRun | undefined;
}): readonly ReactElement[] => {
  const instrument = props.open.instrument;
  return [
    ...(instrument === undefined
      ? []
      : [
          <Button
            key="instrument"
            variant="secondary"
            size="control-height-sm"
            onClick={(): void => {
              instrument(props.entry.symbol);
            }}
          >
            {briefingText("openInstrument", "ko")}
          </Button>,
        ]),
    ...(runVisibility(props.run) === "shown"
      ? [<RunControl key="run" run={props.run} />]
      : []),
  ];
};

export const Details = (props: {
  readonly entry: BriefingEntryView;
  readonly sources: readonly BriefingSourceView[];
  readonly open: Open;
  readonly run?: BriefingRun | undefined;
}): ReactElement => {
  const actions = actionsOf(props);
  return (
    <Stack gap="space-3">
      {[
        <Figure
          key="weight"
          field="weight"
          figure={props.entry.weight}
          signed="plain"
        />,
        ...(props.entry.causes.length === 0
          ? [
              <Text key="none" variant="body-sm" tone="ink-muted">
                {briefingText(
                  props.entry.coverage === "skipped"
                    ? "evidenceSkipped"
                    : "noCauses",
                  "ko",
                )}
              </Text>,
            ]
          : groups(props)),
        ...(props.entry.conflicts.length === 0
          ? []
          : [
              <Conflicts
                key="conflicts"
                entry={props.entry}
                sources={props.sources}
                onOpenSource={props.open.source}
              />,
            ]),
        ...(actions.length === 0
          ? []
          : [
              <Inline key="actions" gap="space-2" align="center" wrap="wrap">
                {actions}
              </Inline>,
            ]),
      ]}
    </Stack>
  );
};
