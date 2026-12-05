import type { ReactElement } from "react";
import { DataText, Inline, Stack, Text } from "../../../shared/ds";
import type { BriefingSourceView } from "../../../shared/ipc";
import type { ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingDigest } from "../model/digest";
import { Cited } from "./BriefingDetails";

export const MarketFigures = (props: {
  readonly figures: BriefingDigest["marketFigures"];
}): ReactElement | null => {
  const figures = props.figures;
  switch (figures.kind) {
    case "listed":
      return (
        <Stack gap="space-1">
          {figures.lines.flatMap((line, index): readonly ReactElement[] => [
            <DataText
              key={`line-${index.toString()}`}
              value={line}
              variant="body-sm"
            />,
          ])}
        </Stack>
      );
    case "unavailable":
      return (
        <Inline gap="space-2" align="center" wrap="wrap">
          <Text variant="caption" tone="ink-subtle">
            {briefingText("noFigure", "ko")}
          </Text>
          <Text variant="caption" tone="ink-subtle">
            {briefingText("marketFiguresMissing", "ko")}
          </Text>
        </Inline>
      );
    case "not-included":
      return null;
  }
};

export const Market = (props: {
  readonly digest: BriefingDigest;
  readonly sources: readonly BriefingSourceView[];
  readonly onOpenSource: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack gap="space-2">
    {[
      <Text key="title" variant="label">
        {briefingText("marketTitle", "ko")}
      </Text>,
      ...(props.digest.marketFigures.kind === "not-included"
        ? []
        : [
            <MarketFigures
              key="figures"
              figures={props.digest.marketFigures}
            />,
          ]),
      ...props.digest.market.flatMap((note, index): readonly ReactElement[] => [
        <Stack key={`note-${index.toString()}`} gap="space-1">
          <DataText value={note.text} variant="body-sm" />
          <Cited
            cites={note.cites}
            sources={props.sources}
            onOpenSource={props.onOpenSource}
          />
        </Stack>,
      ]),
    ]}
  </Stack>
);
