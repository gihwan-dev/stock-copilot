import type { ReactElement } from "react";
import {
  Card,
  ChatInput,
  DataText,
  Divider,
  EmptyState,
  Inline,
  Skeleton,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type {
  JournalClient,
  JournalDayView,
  JournalEntryView,
  JournalView,
  ScreenState,
} from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
  type DockWidgetLoading,
  type FreeText,
  type Timestamp,
  type UiText,
} from "../../../shared/lib";
import { journalText, type JournalMessageKey } from "../messages";
import {
  useJournal,
  useJournalActivityPhase,
  useJournalDraft,
  useJournalWriter,
  type JournalWriteState,
} from "../model";

const composerCopy = {
  label: journalText("journal.composerLabel", "ko"),
  placeholder: journalText("journal.placeholder", "ko"),
  hint: journalText("journal.hint", "ko"),
  send: journalText("journal.save", "ko"),
  sending: journalText("journal.saving", "ko"),
};

const statusKeys = {
  idle: "journal.note",
  pending: "journal.note",
  "too-long": "journal.tooLong",
  failed: "journal.saveFailed",
} as const satisfies Readonly<Record<JournalWriteState, JournalMessageKey>>;

type Line = { readonly id: EntityId; readonly text: FreeText };

const lines = (entry: JournalEntryView): readonly Line[] =>
  entry.text.split("\n").flatMap((line, index) => {
    const text = parseFreeText(line);
    const id = parseEntityId(`${entry.id}:${index.toString()}`);
    return text.kind === "ok" && id.kind === "ok"
      ? [{ id: id.value, text: text.value }]
      : [];
  });

const Composer = (props: { readonly client: JournalClient }): ReactElement => {
  const [draft, setDraft] = useJournalDraft();
  const writer = useJournalWriter(props.client);
  const failed = writer.state === "failed" || writer.state === "too-long";
  return (
    <Stack gap="space-1">
      <ChatInput
        layout="compact"
        copy={composerCopy}
        draft={draft}
        onDraftChange={setDraft}
        status={writer.state === "pending" ? "sending" : "ready"}
        onSend={writer.write}
      />
      <Text
        variant="caption"
        tone={failed ? "alert" : "ink-subtle"}
        live="polite"
      >
        {journalText(statusKeys[writer.state], "ko")}
      </Text>
    </Stack>
  );
};

const Entry = (props: { readonly entry: JournalEntryView }): ReactElement => (
  <Stack gap="space-1">
    <TimestampText value={props.entry.writtenAt} />
    {lines(props.entry).map((line): ReactElement => (
      <DataText key={line.id} value={line.text} />
    ))}
  </Stack>
);

const Day = (props: { readonly day: JournalDayView }): ReactElement => (
  <Stack gap="space-3">
    {props.day.entries.map((entry): ReactElement => (
      <Entry key={entry.id} entry={entry} />
    ))}
  </Stack>
);

const Days = (props: {
  readonly days: readonly JournalDayView[];
}): ReactElement => (
  <Stack gap="space-3">
    {props.days.map((day): ReactElement => (
      <Stack key={day.id} gap="space-3">
        {day.id === props.days[0]?.id ? [] : <Divider />}
        <Day day={day} />
      </Stack>
    ))}
  </Stack>
);

const Body = (props: {
  readonly view: ScreenState<JournalView>;
  readonly retry: () => void;
}): ReactElement => {
  switch (props.view.status) {
    case "loading":
      return <Skeleton variant="text" lines={3} />;
    case "empty":
      return (
        <EmptyState title={journalText("journal.emptyTitle", "ko")}>
          {journalText("journal.emptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <EmptyState
          title={journalText("journal.errorTitle", "ko")}
          action={{
            label: journalText("journal.retry", "ko"),
            onPress: props.retry,
          }}
        />
      );
    case "ready":
      return <Days days={props.view.data.days} />;
  }
};

const AsOf = (props: {
  readonly asOf: Timestamp | undefined;
}): ReactElement | null =>
  props.asOf === undefined ? null : (
    <Inline gap="space-1" align="center">
      <Text variant="caption" tone="ink-subtle">
        {journalText("journal.asOf", "ko")}
      </Text>
      <TimestampText value={props.asOf} freshness="record" />
    </Inline>
  );

export const JournalPanel = (props: {
  readonly client: JournalClient;
}): ReactElement => {
  const journal = useJournal(props.client);
  return (
    <Card
      activity={{
        phase: journal.phase,
        label: journalText("journal.checking", "ko"),
      }}
      lead="frame"
      meta={<AsOf asOf={journal.asOf} />}
    >
      <Stack gap="space-4">
        <Composer client={props.client} />
        <Body view={journal.view} retry={journal.retry} />
      </Stack>
    </Card>
  );
};

export const JournalStamp = (props: {
  readonly client: JournalClient;
}): ReactElement | null => <AsOf asOf={useJournal(props.client).asOf} />;

const activityLabels = {
  idle: "journal.checking",
  reading: "journal.checking",
  writing: "journal.writing",
} as const satisfies Readonly<
  Record<ReturnType<typeof useJournalActivityPhase>, JournalMessageKey>
>;

export const useJournalActivity = (): DockWidgetLoading => {
  const phase = useJournalActivityPhase();
  const label: UiText = journalText(activityLabels[phase], "ko");
  return { phase: phase === "idle" ? "idle" : "fetching", label };
};
