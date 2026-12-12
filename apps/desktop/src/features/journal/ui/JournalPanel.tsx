import type { ReactElement } from "react";
import {
  Card,
  ChatInput,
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
  JournalView,
  ScreenState,
} from "../../../shared/ipc";
import type {
  EntityId,
  DockWidgetLoading,
  Timestamp,
  UiText,
} from "../../../shared/lib";
import { journalText, type JournalMessageKey } from "../messages";
import { JournalEntry } from "./JournalEntry";
import { JournalFolder } from "./JournalFolder";
import {
  useJournal,
  useJournalActivityPhase,
  entryOrder,
  neighbours,
  useJournalDraft,
  useJournalRemover,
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

type Remover = {
  readonly state: ReturnType<typeof useJournalRemover>["state"];
  readonly failedEntry: EntityId | undefined;
  readonly remove: (entryId: EntityId) => void;
};

type OpenInstrument = ((symbol: EntityId) => void) | undefined;

const Composer = (props: {
  readonly client: JournalClient;
  readonly clear: () => void;
}): ReactElement => {
  const [draft, setDraft] = useJournalDraft();
  const writer = useJournalWriter(props.client);
  const key = statusKeys[writer.state];
  const failed = key !== "journal.note";
  return (
    <Stack gap="space-1" position={{ topic: "journal-composer" }}>
      <ChatInput
        layout="compact"
        copy={composerCopy}
        draft={draft}
        onDraftChange={setDraft}
        status={writer.state === "pending" ? "sending" : "ready"}
        onSend={(text): void => {
          props.clear();
          writer.write(text);
        }}
      />
      <Text
        variant="caption"
        tone={failed ? "alert" : "ink-subtle"}
        live="polite"
      >
        {journalText(key, "ko")}
      </Text>
    </Stack>
  );
};

const Day = (props: {
  readonly day: JournalDayView;
  readonly remover: Remover;
  readonly open: OpenInstrument;
}): ReactElement => (
  <Stack gap="space-4">
    {props.day.entries.map((entry): ReactElement => (
      <JournalEntry
        key={entry.id}
        entry={entry}
        remover={props.remover}
        open={props.open}
      />
    ))}
  </Stack>
);

const Days = (props: {
  readonly days: readonly JournalDayView[];
  readonly remover: Remover;
  readonly open: OpenInstrument;
}): ReactElement => (
  <Stack gap="space-4">
    {props.days.map((day): ReactElement => (
      <Stack key={day.id} gap="space-4">
        {day.id === props.days[0]?.id ? [] : <Divider />}
        <Day day={day} remover={props.remover} open={props.open} />
      </Stack>
    ))}
  </Stack>
);

const Body = (props: {
  readonly view: ScreenState<JournalView>;
  readonly retry: () => void;
  readonly remover: Remover;
  readonly open: OpenInstrument;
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
      return (
        <Days
          days={props.view.data.days}
          remover={props.remover}
          open={props.open}
        />
      );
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
  readonly onOpenInstrument?: (symbol: EntityId) => void;
}): ReactElement => {
  const journal = useJournal(props.client);
  const removal = useJournalRemover(props.client);
  const order = entryOrder(journal.view);
  const remover: Remover = {
    state: removal.state,
    failedEntry: removal.failedEntry,
    remove: (entryId): void => {
      removal.remove({ entryId, focusAfter: neighbours(order, entryId) });
    },
  };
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
        <Composer client={props.client} clear={removal.clear} />
        <Body
          view={journal.view}
          retry={journal.retry}
          remover={remover}
          open={props.onOpenInstrument}
        />
        <JournalFolder client={props.client} />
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
  removing: "journal.removing",
  reviewing: "journal.reviewing",
} as const satisfies Readonly<
  Record<ReturnType<typeof useJournalActivityPhase>, JournalMessageKey>
>;

export const useJournalActivity = (): DockWidgetLoading => {
  const phase = useJournalActivityPhase();
  const label: UiText = journalText(activityLabels[phase], "ko");
  return { phase: phase === "idle" ? "idle" : "fetching", label };
};
