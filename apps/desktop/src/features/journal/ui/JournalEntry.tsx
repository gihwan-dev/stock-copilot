import { useState, type ReactElement } from "react";
import {
  Badge,
  Button,
  DataText,
  Dialog,
  Inline,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type { JournalEntryView } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  type EntityId,
  type FreeText,
} from "../../../shared/lib";
import { journalText } from "../messages";
import type { JournalRemoveState } from "../model";

type Line = { readonly id: EntityId; readonly text: FreeText };

type Remover = {
  readonly state: JournalRemoveState;
  readonly failedEntry: EntityId | undefined;
  readonly remove: (entryId: EntityId) => void;
};

type OpenInstrument = ((symbol: EntityId) => void) | undefined;

const lines = (
  source: { readonly id: EntityId; readonly text: FreeText },
  scope: "entry" | "review",
): readonly Line[] =>
  source.text.split("\n").flatMap((line, index) => {
    const text = parseFreeText(line);
    const id = parseEntityId(`${scope}:${source.id}:${index.toString()}`);
    return text.kind === "ok" && id.kind === "ok"
      ? [{ id: id.value, text: text.value }]
      : [];
  });

const timeId = (entryId: EntityId): EntityId | undefined => {
  const id = parseEntityId(`journal-time-${entryId}`);
  return id.kind === "ok" ? id.value : undefined;
};

const RemoveControl = (props: {
  readonly entryId: EntityId;
  readonly remover: Remover;
}): ReactElement => {
  const described = timeId(props.entryId);
  const [open, setOpen] = useState<"open" | "closed">("closed");
  const close = (): void => {
    setOpen("closed");
  };
  return (
    <>
      <Button
        variant="ghost"
        size="control-height-sm"
        disabled={props.remover.state === "pending" ? "disabled" : "enabled"}
        aria-label={journalText("journal.removeLabel", "ko")}
        aria-describedby={described}
        onClick={(): void => {
          setOpen("open");
        }}
      >
        {journalText("journal.remove", "ko")}
      </Button>
      <Dialog
        open={open}
        title={journalText("journal.removeTitle", "ko")}
        placement="sheet"
        onClose={close}
        actions={{
          confirm: {
            label: journalText("journal.remove", "ko"),
            onPress: (): void => {
              close();
              props.remover.remove(props.entryId);
            },
          },
          cancel: {
            label: journalText("journal.removeCancel", "ko"),
            onPress: close,
          },
        }}
      >
        <Text>{journalText("journal.removeConfirm", "ko")}</Text>
      </Dialog>
    </>
  );
};

const Symbols = (props: {
  readonly symbols: JournalEntryView["symbols"];
  readonly open: OpenInstrument;
}): ReactElement | readonly [] => {
  const open = props.open;
  if (props.symbols.length === 0) return [];
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      <Text variant="caption" tone="ink-subtle">
        {journalText("journal.symbols", "ko")}
      </Text>
      {props.symbols.map((symbol): ReactElement =>
        open === undefined ? (
          <DataText key={symbol.symbol} value={symbol.name} variant="caption" />
        ) : (
          <DataText
            key={symbol.symbol}
            value={symbol.name}
            variant="caption"
            onPress={(): void => {
              open(symbol.symbol);
            }}
          />
        ),
      )}
    </Inline>
  );
};

const Reviews = (props: {
  readonly reviews: JournalEntryView["reviews"];
}): readonly ReactElement[] =>
  props.reviews.map((review): ReactElement => (
    <Stack key={review.id} gap="space-1">
      <Inline gap="space-2" align="center">
        <Badge>{journalText("journal.review", "ko")}</Badge>
        <TimestampText value={review.writtenAt} freshness="record" />
      </Inline>
      {lines(review, "review").map((line): ReactElement => (
        <DataText key={line.id} value={line.text} variant="body-sm" />
      ))}
    </Stack>
  ));

const RemoveFailure = (props: {
  readonly shown: "shown" | "hidden";
}): ReactElement | readonly [] =>
  props.shown === "hidden" ? (
    []
  ) : (
    <Text variant="caption" tone="alert" live="polite">
      {journalText("journal.removeFailed", "ko")}
    </Text>
  );

const Header = (props: {
  readonly entry: JournalEntryView;
  readonly remover: Remover;
}): ReactElement => {
  const id = timeId(props.entry.id);
  return (
    <Inline justify="between" align="center" wrap="nowrap">
      <TimestampText value={props.entry.writtenAt} freshness="record" id={id} />
      <RemoveControl entryId={props.entry.id} remover={props.remover} />
    </Inline>
  );
};

export const JournalEntry = (props: {
  readonly entry: JournalEntryView;
  readonly remover: Remover;
  readonly open: OpenInstrument;
}): ReactElement => (
  <Stack gap="space-2" position={{ topic: "journal", source: props.entry.id }}>
    <Stack gap="space-1">
      <Header entry={props.entry} remover={props.remover} />
      <RemoveFailure
        shown={
          props.remover.failedEntry === props.entry.id ? "shown" : "hidden"
        }
      />
      {lines(props.entry, "entry").map((line): ReactElement => (
        <DataText key={line.id} value={line.text} />
      ))}
    </Stack>
    <Symbols symbols={props.entry.symbols} open={props.open} />
    <Reviews reviews={props.entry.reviews} />
  </Stack>
);
