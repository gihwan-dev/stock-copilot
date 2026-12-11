import { useState, type ReactElement } from "react";
import { chatCommit, chatEventValue } from "../platform/input";
import {
  emptyFreeText,
  parseFreeText,
  text,
  type FreeText,
  type UiText,
} from "../lib";
import { Button } from "./Button";
import { ScrollArea } from "./ScrollArea";
export type ChatInputCopy = {
  readonly label: UiText;
  readonly placeholder: UiText;
  readonly hint: UiText;
  readonly send: UiText;
  readonly sending: UiText;
};
const chatCopy: ChatInputCopy = {
  label: text("chat.label", "ko"),
  placeholder: text("chat.placeholder", "ko"),
  hint: text("chat.hint", "ko"),
  send: text("chat.send", "ko"),
  sending: text("chat.sending", "ko"),
};
type Props = {
  readonly onSend: (value: FreeText) => void;
  readonly copy?: ChatInputCopy;
  readonly status?: "ready" | "sending";
  readonly draft?: FreeText;
  readonly onDraftChange?: (value: FreeText) => void;
  readonly secondaryAction?: ReactElement | undefined;
  readonly attachments?: ReactElement | undefined;
  readonly layout?: "stacked" | "compact";
};
type EditorProps = {
  readonly onSend: (value: FreeText) => void;
  readonly copy: ChatInputCopy;
  readonly status?: "ready" | "sending";
  readonly initialDraft: FreeText;
  readonly draft?: FreeText | undefined;
  readonly onDraftChange?: ((value: FreeText) => void) | undefined;
  readonly secondaryAction?: ReactElement | undefined;
  readonly attachments?: ReactElement | undefined;
  readonly layout?: "stacked" | "compact" | undefined;
};
const useDraft = (
  props: EditorProps,
): readonly [FreeText, (next: FreeText) => void] => {
  const [inner, setInner] = useState(props.initialDraft);
  const update = (next: FreeText): void => {
    setInner(next);
    if (props.onDraftChange !== undefined) props.onDraftChange(next);
  };
  return [props.draft ?? inner, update];
};
type Composition = "idle" | "composing" | "ending";
const ChatField = (props: {
  readonly value: FreeText;
  readonly copy: ChatInputCopy;
  readonly status: "ready" | "sending";
  readonly compact: "compact" | "stacked";
  readonly composition: Composition;
  readonly onComposition: (next: Composition) => void;
  readonly onValue: (next: FreeText) => void;
  readonly onCommit: () => void;
}): ReactElement => {
  const composition = props.composition;
  const setComposition = props.onComposition;
  const resetComposition = (): void => {
    setComposition("idle");
  };
  return (
    <textarea
      value={props.value}
      aria-label={props.compact === "compact" ? props.copy.label : undefined}
      placeholder={
        props.compact === "compact" ? props.copy.placeholder : undefined
      }
      readOnly={props.status === "sending"}
      onChange={(event): void => {
        const next = chatEventValue(event);
        if (props.status !== "sending" && next.kind === "ok")
          props.onValue(next.value);
      }}
      onCompositionStart={(): void => {
        setComposition("composing");
      }}
      onCompositionEnd={(): void => {
        setComposition("ending");
      }}
      onBlur={resetComposition}
      onFocus={resetComposition}
      onKeyDown={(event): void => {
        if (chatCommit(event, composition) === "commit") props.onCommit();
        if (composition === "ending") setComposition("idle");
      }}
      className="status-sentence w-full chat-content chat-input rounded-md border-hairline border-solid border-line-strong bg-surface-sunken px-space-3 py-space-2 text-body focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring focus-visible:outline-offset-focus disabled:opacity-disabled"
    />
  );
};
const CompactActions = (props: {
  readonly hint: UiText;
  readonly status: "ready" | "sending";
  readonly secondaryAction: ReactElement | undefined;
  readonly send: ReactElement;
}): ReactElement => (
  <div className="flex items-center gap-space-3">
    <p className="flex-1 status-sentence text-caption text-ink-subtle">
      {props.hint}
    </p>
    <div className="flex flex-none">
      {props.status === "sending" && props.secondaryAction !== undefined
        ? props.secondaryAction
        : props.send}
    </div>
  </div>
);
const AttachmentTray = (props: {
  readonly attachments: ReactElement | undefined;
}): ReactElement | null =>
  props.attachments === undefined ? null : (
    <div className="flex flex-col h-toolbar-height scroll-flex">
      <ScrollArea direction="vertical">{props.attachments}</ScrollArea>
    </div>
  );
export const ChatScrollSlot = (props: {
  readonly children: ReactElement;
}): ReactElement => (
  <div className="flex flex-col flex-1 min-h-chat-input-min status-sentence">
    {props.children}
  </div>
);
const StackedBody = (props: {
  readonly label: UiText;
  readonly field: ReactElement;
  readonly button: ReactElement;
}): ReactElement => (
  <>
    <label className="flex flex-none status-sentence flex-col gap-space-1 text-label">
      {props.label}
      {props.field}
    </label>
    <div className="flex flex-none flex-col">{props.button}</div>
  </>
);
const ChatEditor = (props: EditorProps): ReactElement => {
  const [value, setValue] = useDraft(props);
  const status = props.status ?? "ready";
  const compact = props.layout === "compact" ? "compact" : "stacked";
  const copy = props.copy;
  const [composition, setComposition] = useState<Composition>("idle");
  const send = (): void => {
    if (
      status === "sending" ||
      value.trim() === "" ||
      composition === "composing"
    )
      return;
    setComposition("idle");
    setValue(emptyFreeText);
    props.onSend(value);
  };
  const field = (
    <ChatField
      value={value}
      copy={copy}
      status={status}
      compact={compact}
      composition={composition}
      onComposition={setComposition}
      onValue={setValue}
      onCommit={send}
    />
  );
  const button = (
    <Button
      size={compact === "compact" ? "control-height-sm" : "control-height"}
      disabled={
        status === "sending" || value.trim() === "" ? "disabled" : "enabled"
      }
      onClick={send}
    >
      {status === "sending" ? copy.sending : copy.send}
    </Button>
  );
  return (
    <div className="flex status-sentence flex-col gap-space-2 text-ink scroll-flex">
      <AttachmentTray attachments={props.attachments} />
      {compact === "compact" ? (
        <div className="flex flex-none flex-col gap-space-2">
          {field}
          <CompactActions
            hint={copy.hint}
            status={status}
            secondaryAction={props.secondaryAction}
            send={button}
          />
        </div>
      ) : (
        <StackedBody label={copy.label} field={field} button={button} />
      )}
    </div>
  );
};

export const ChatInput = (props: Props): ReactElement => (
  <ChatEditor
    onSend={props.onSend}
    copy={props.copy ?? chatCopy}
    status={props.status ?? "ready"}
    initialDraft={emptyFreeText}
    draft={props.draft}
    onDraftChange={props.onDraftChange}
    secondaryAction={props.secondaryAction}
    attachments={props.attachments}
    layout={props.layout}
  />
);
const longDraft = parseFreeText((text("chat.label", "ko") + "\n").repeat(1000));
type DraftStory = {
  readonly component: "ChatInput";
  readonly state: "stress";
  readonly themes: readonly ["light", "dark"];
  readonly render: () => ReactElement;
};
export const chatInputStressWithDraft = (
  draft: FreeText,
): readonly DraftStory[] => [
  {
    component: "ChatInput",
    state: "stress",
    themes: ["light", "dark"],
    render: (): ReactElement => (
      <ChatEditor
        initialDraft={draft}
        copy={chatCopy}
        onSend={(): void => {
          return;
        }}
      />
    ),
  },
];
export const chatInputStressStories: readonly DraftStory[] =
  chatInputStressWithDraft(
    longDraft.kind === "ok" ? longDraft.value : emptyFreeText,
  );
