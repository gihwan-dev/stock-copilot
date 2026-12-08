import type { ReactElement } from "react";
import { Inline, Stack, Text, TimestampText } from "../../../shared/ds";
import { newsText } from "../messages";
import type { ConnectionLine, RequestNotice } from "../model";

export const ConnectionStatus = (props: {
  readonly line: ConnectionLine;
}): ReactElement | null => {
  switch (props.line.kind) {
    case "hidden":
      return null;
    case "checking":
      return (
        <Text variant="body-sm" tone="ink-muted" live="polite">
          {newsText("news.check.checking", "ko")}
        </Text>
      );
    case "unchecked":
      return (
        <Text variant="body-sm" tone="ink-muted" live="polite">
          {newsText("news.check.unchecked", "ko")}
        </Text>
      );
    case "result":
      return (
        <Stack gap="space-1" live="polite">
          <Text
            variant="body-sm"
            tone={props.line.result === "confirmed" ? "primary" : "alert"}
          >
            {newsText(`news.check.${props.line.result}`, "ko")}
          </Text>
          <Inline gap="space-1">
            <Text variant="caption" as="span">
              {newsText("news.check.lastChecked", "ko")}
            </Text>
            <TimestampText value={props.line.checkedAt} freshness="record" />
          </Inline>
        </Stack>
      );
  }
};

export const RequestFailure = (props: {
  readonly notice: RequestNotice;
}): ReactElement | null => {
  switch (props.notice) {
    case "none":
      return null;
    case "save-failed":
      return <Text tone="alert">{newsText("news.saveFailed", "ko")}</Text>;
    case "check-failed":
      return <Text tone="alert">{newsText("news.checkFailed", "ko")}</Text>;
  }
};
