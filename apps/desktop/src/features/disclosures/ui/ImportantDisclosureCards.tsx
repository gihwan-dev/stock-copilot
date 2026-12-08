import type { ReactElement } from "react";
import {
  Badge,
  Card,
  DataText,
  EmptyState,
  IconButton,
  Inline,
  Skeleton,
  Stack,
  TimestampText,
} from "../../../shared/ds";
import type {
  ImportantDisclosureLine,
  ScreenSources,
} from "../../../shared/ipc";
import type { EntityId } from "../../../shared/lib";
import { disclosuresText } from "../messages";
import {
  useImportantDisclosures,
  useOpenDisclosure,
} from "../model/disclosures";

const levelBadge = {
  urgent: { tone: "alert", key: "disclosures.urgent" },
  high: { tone: "primary", key: "disclosures.high" },
} as const;

const Line = (props: {
  readonly line: ImportantDisclosureLine;
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenDisclosure: ReturnType<typeof useOpenDisclosure>;
}): ReactElement => {
  const badge = levelBadge[props.line.level];
  const url = props.line.url;
  const headerItems: readonly ReactElement[] = [
    <Badge key="level" tone={badge.tone}>
      {disclosuresText(badge.key, "ko")}
    </Badge>,
    <DataText
      key="name"
      value={props.line.name}
      variant="emphasis"
      onPress={(): void => {
        props.onOpenInstrument(props.line.symbol);
      }}
    />,
    <TimestampText
      key="recorded"
      value={props.line.recordedAt}
      variant="caption"
    />,
    ...(url === undefined
      ? []
      : [
          <IconButton
            key="open"
            icon="external-link"
            label={disclosuresText("disclosures.open", "ko")}
            onClick={(): void => {
              props.onOpenDisclosure(url);
            }}
          />,
        ]),
  ];
  return (
    <Stack
      gap="space-1"
      context={{ label: props.line.name, scopeKind: "item" }}
    >
      <Inline gap="space-2" align="center" wrap="wrap">
        {headerItems}
      </Inline>
      <DataText value={props.line.title} variant="body-sm" />
    </Stack>
  );
};

export const ImportantDisclosureCards = (props: {
  readonly load: ScreenSources["importantDisclosures"];
  readonly onOpenInstrument: (symbol: EntityId) => void;
}): ReactElement => {
  const disclosures = useImportantDisclosures(props.load);
  const open = useOpenDisclosure();
  const view = disclosures.view;
  switch (view.status) {
    case "loading":
      return (
        <Card title={disclosuresText("disclosures.title", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <Card title={disclosuresText("disclosures.title", "ko")}>
          <EmptyState title={disclosuresText("disclosures.empty", "ko")} />
        </Card>
      );
    case "error":
      return (
        <Card title={disclosuresText("disclosures.title", "ko")}>
          <EmptyState
            title={disclosuresText("disclosures.error", "ko")}
            action={{
              label: disclosuresText("disclosures.retry", "ko"),
              onPress: disclosures.retry,
            }}
          />
        </Card>
      );
    case "ready":
      return (
        <Card title={disclosuresText("disclosures.title", "ko")}>
          <Stack gap="space-3">
            {view.data.cards.map((line): ReactElement => (
              <Line
                key={line.id}
                line={line}
                onOpenInstrument={props.onOpenInstrument}
                onOpenDisclosure={open}
              />
            ))}
          </Stack>
        </Card>
      );
  }
};
