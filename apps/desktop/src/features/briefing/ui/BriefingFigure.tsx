import type { ReactElement } from "react";
import { Badge, Inline, Percent, Text } from "../../../shared/ds";
import type { BriefingFigure, BriefingImportance } from "../model/digest";
import { briefingText, type BriefingMessageKey } from "../messages";

export const ImportanceBadge = (props: {
  readonly importance: BriefingImportance;
}): ReactElement => {
  const label = briefingText(props.importance, "ko");
  switch (props.importance) {
    case "warning":
      return (
        <Badge tone="alert" outline="visible">
          {label}
        </Badge>
      );
    case "caution":
      return <Badge tone="primary">{label}</Badge>;
    case "reference":
      return <Badge>{label}</Badge>;
  }
};

export const Figure = (props: {
  readonly field: BriefingMessageKey;
  readonly figure: BriefingFigure;
  readonly signed: "signed" | "plain";
}): ReactElement => (
  <Inline gap="space-1" align="center" wrap="wrap">
    {[
      <Text key="label" variant="caption" tone="ink-muted">
        {briefingText(props.field, "ko")}
      </Text>,
      ...(props.figure.kind === "known"
        ? [
            props.signed === "signed" ? (
              <Percent
                key="value"
                value={props.figure.percent}
                direction={props.figure.direction}
              />
            ) : (
              <Percent key="value" value={props.figure.percent} />
            ),
          ]
        : [
            <Text key="none" variant="caption" tone="ink-subtle">
              {briefingText("noFigure", "ko")}
            </Text>,
            <Text key="gap" variant="caption" tone="ink-subtle">
              {briefingText(props.figure.gap, "ko")}
            </Text>,
          ]),
    ]}
  </Inline>
);
