import type { ReactElement } from "react";
import {
  Button,
  DataText,
  Divider,
  Inline,
  Stack,
  Text,
} from "../../../shared/ds";
import type { JournalClient } from "../../../shared/ipc";
import { journalText } from "../messages";
import {
  useJournalFolder,
  useJournalFolderOpener,
  type JournalFolderState,
} from "../model";

const FolderPath = (props: {
  readonly folder: JournalFolderState;
}): ReactElement => {
  switch (props.folder.status) {
    case "loading":
      return (
        <Text variant="caption" tone="ink-subtle" as="span">
          {journalText("journal.folderLoading", "ko")}
        </Text>
      );
    case "missing":
      return (
        <Text variant="caption" tone="ink-subtle" as="span">
          {journalText("journal.folderMissing", "ko")}
        </Text>
      );
    case "ready":
      return <DataText value={props.folder.folder.path} variant="caption" />;
  }
};

export const JournalFolder = (props: {
  readonly client: JournalClient;
}): ReactElement => {
  const folder = useJournalFolder(props.client);
  const opener = useJournalFolderOpener(props.client);
  return (
    <Stack gap="space-2">
      <Divider />
      <Inline gap="space-2" align="center" justify="between">
        <Text variant="label" tone="ink-muted">
          {journalText("journal.folderLabel", "ko")}
        </Text>
        <Button
          variant="secondary"
          size="control-height-sm"
          disabled={
            folder.status === "ready" && opener.state !== "pending"
              ? "enabled"
              : "disabled"
          }
          onClick={opener.open}
        >
          {journalText("journal.folderOpen", "ko")}
        </Button>
      </Inline>
      <Inline wrap="metadata">
        <FolderPath folder={folder} />
      </Inline>
      <Text
        variant="caption"
        tone={opener.state === "failed" ? "alert" : "ink-subtle"}
        live="polite"
      >
        {journalText(
          opener.state === "failed"
            ? "journal.folderOpenFailed"
            : "journal.folderNote",
          "ko",
        )}
      </Text>
    </Stack>
  );
};
