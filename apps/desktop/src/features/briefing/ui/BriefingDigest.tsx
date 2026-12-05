import type { ReactElement } from "react";
import {
  DataText,
  Disclosure,
  Inline,
  Money,
  Stack,
  Text,
} from "../../../shared/ds";
import type { BriefingSourceView } from "../../../shared/ipc";
import type {
  BriefingDigest,
  BriefingEntryView,
  BriefingImportance,
} from "../model/digest";
import { briefingText } from "../messages";
import type { BriefingRun } from "../model/runs";
import { Details, type Open } from "./BriefingDetails";
import { Market } from "./BriefingMarket";
import { Figure, ImportanceBadge } from "./BriefingFigure";

const Evidence = (props: {
  readonly entry: BriefingEntryView;
}): ReactElement =>
  props.entry.coverage === "skipped" ? (
    <Text variant="caption" tone="ink-subtle">
      {briefingText("evidenceSkipped", "ko")}
    </Text>
  ) : (
    <Inline gap="space-1" align="center">
      <Text variant="caption" tone="ink-muted">
        {briefingText("evidenceCount", "ko")}
      </Text>
      <DataText value={props.entry.evidenceCount} variant="caption" />
    </Inline>
  );

const Headline = (props: {
  readonly entry: BriefingEntryView;
}): ReactElement => (
  <Stack gap="space-1">
    {[
      <Inline key="title" gap="space-2" align="center" wrap="wrap">
        {[
          <ImportanceBadge key="badge" importance={props.entry.importance} />,
          <DataText key="name" value={props.entry.name} variant="emphasis" />,
          <Text key="reason" variant="caption" tone="ink-muted">
            {briefingText(props.entry.reason, "ko")}
          </Text>,
          ...(props.entry.market === "us"
            ? [
                <Text key="session" variant="caption" tone="ink-subtle">
                  {briefingText("usSession", "ko")}
                </Text>,
              ]
            : []),
        ]}
      </Inline>,
      <Inline key="figures" gap="space-4" align="center" wrap="wrap">
        <Figure field="change" figure={props.entry.change} signed="signed" />
        <Figure
          field="contribution"
          figure={props.entry.contribution}
          signed="signed"
        />
        <Evidence entry={props.entry} />
      </Inline>,
      ...(props.entry.summary === ""
        ? []
        : [
            <DataText
              key="summary"
              value={props.entry.summary}
              variant="body-sm"
            />,
          ]),
    ]}
  </Stack>
);

const Tally = (props: {
  readonly importance: BriefingImportance;
  readonly count: BriefingDigest["warningCount"];
}): ReactElement => (
  <Inline gap="space-1" align="center">
    <ImportanceBadge importance={props.importance} />
    <DataText value={props.count} variant="body-sm" />
  </Inline>
);

export const DigestHeader = (props: {
  readonly digest: BriefingDigest;
}): ReactElement => {
  const total = props.digest.total;
  return (
    <Inline gap="space-4" align="center" wrap="wrap">
      <Tally importance="warning" count={props.digest.warningCount} />
      <Tally importance="caution" count={props.digest.cautionCount} />
      <Tally importance="reference" count={props.digest.referenceCount} />
      <Inline gap="space-2" align="center" wrap="wrap">
        {[
          <Text key="label" variant="caption" tone="ink-muted">
            {briefingText("totalProfit", "ko")}
          </Text>,
          ...(total.kind === "known"
            ? [
                <Money
                  key="amount"
                  value={total.amount}
                  direction={total.direction}
                />,
              ]
            : [
                <Text key="none" variant="caption" tone="ink-subtle">
                  {briefingText("noFigure", "ko")}
                </Text>,
                <Text key="gap" variant="caption" tone="ink-subtle">
                  {briefingText(total.gap, "ko")}
                </Text>,
              ]),
          ...(props.digest.totalScope === "partial"
            ? [
                <Text key="partial" variant="caption" tone="ink-subtle">
                  {briefingText("partialTotal", "ko")}
                </Text>,
              ]
            : []),
        ]}
      </Inline>
    </Inline>
  );
};

const accountNotice = (
  account: BriefingDigest["account"],
): readonly ReactElement[] =>
  account === "ready"
    ? []
    : [
        <Text key="account" variant="body-sm" tone="ink-muted">
          {briefingText(`account.${account}`, "ko")}
        </Text>,
      ];

export const DigestGlance = (props: {
  readonly digest: BriefingDigest;
}): ReactElement => (
  <Stack gap="space-3">
    {[
      <DigestHeader key="header" digest={props.digest} />,
      ...accountNotice(props.digest.account),
      ...props.digest.entries
        .filter((entry) => entry.importance !== "reference")
        .map((entry): ReactElement => (
          <Headline key={entry.symbol} entry={entry} />
        )),
    ]}
  </Stack>
);

export const Digest = (props: {
  readonly digest: BriefingDigest;
  readonly sources: readonly BriefingSourceView[];
  readonly open: Open;
  readonly run?: BriefingRun | undefined;
}): ReactElement => (
  <Stack gap="space-4">
    {[
      <DigestHeader key="header" digest={props.digest} />,
      ...accountNotice(props.digest.account),
      ...(props.digest.entries.length === 0
        ? [
            <Text key="empty" variant="body-sm" tone="ink-muted">
              {briefingText("noEntries", "ko")}
            </Text>,
          ]
        : props.digest.entries.map((entry): ReactElement => (
            <Stack key={entry.symbol} gap="space-1">
              <Headline entry={entry} />
              <Disclosure
                title={briefingText("details", "ko")}
                detail={entry.name}
              >
                <Details
                  entry={entry}
                  sources={props.sources}
                  open={props.open}
                  run={props.run}
                />
              </Disclosure>
            </Stack>
          ))),
      ...(props.digest.market.length === 0 &&
      props.digest.marketFigures.kind === "not-included"
        ? []
        : [
            <Market
              key="market"
              digest={props.digest}
              sources={props.sources}
              onOpenSource={props.open.source}
            />,
          ]),
      <Text key="notice" variant="caption" tone="ink-subtle">
        {briefingText("digestNotice", "ko")}
      </Text>,
    ]}
  </Stack>
);
