import type { ReactElement } from "react";
import {
  emptyFreeText,
  parseFreeText,
  text,
  type ContextPickerControl,
  type FreeText,
  type UiText,
} from "../lib";
import { Icon } from "./Icon";
import { DataText } from "./Numbers";
import { ScrollArea } from "./ScrollArea";
import {
  ShellChatBar,
  usePanelState,
  type AppShellProps,
  type PanelState,
} from "./ShellParts";

const AssistantLauncher = (props: {
  readonly onChange: AppShellProps["onAssistantOpenChange"];
}): ReactElement => (
  <button
    type="button"
    data-chat-launcher=""
    title={text("shell.chatDropHint", "ko")}
    onClick={(): void => {
      if (props.onChange !== undefined) props.onChange("open");
    }}
    className="inline-flex items-center gap-space-2 px-space-4 py-space-3 rounded-md cursor-pointer bg-primary text-on-primary text-body-sm font-semibold hover:bg-primary-hover focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring focus-visible:outline-offset-focus"
  >
    <Icon name="message-square" size="icon-md" />
    {text("nav.chat", "ko")}
  </button>
);

const pickerTriggerClasses = {
  idle: "inline-flex items-center justify-center px-space-3 py-space-3 rounded-md cursor-pointer bg-surface-raised border-hairline border-solid border-line-strong text-ink shadow-popover hover:bg-surface-sunken focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring focus-visible:outline-offset-focus",
  picking:
    "inline-flex items-center justify-center px-space-3 py-space-3 rounded-md cursor-pointer bg-primary border-hairline border-solid border-primary text-on-primary shadow-popover hover:bg-primary-hover focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring focus-visible:outline-offset-focus",
} as const;

const PickerTriggerButton = (props: {
  readonly mode: "idle" | "picking";
  readonly onToggle: () => void;
}): ReactElement => (
  <button
    type="button"
    data-context-picker-trigger=""
    aria-label={text("shell.pickContext", "ko")}
    title={text("shell.pickContext", "ko")}
    aria-pressed={props.mode === "picking"}
    onClick={props.onToggle}
    className={pickerTriggerClasses[props.mode]}
  >
    <Icon name="target" size="icon-md" />
  </button>
);

const ContextPickerTrigger = (props: {
  readonly picker: ContextPickerControl;
}): ReactElement => (
  <PickerTriggerButton
    mode={props.picker.state.mode}
    onToggle={props.picker.toggle}
  />
);

const asDataText = (value: FreeText | UiText): FreeText => {
  const parsed = parseFreeText(value);
  return parsed.kind === "ok" ? parsed.value : emptyFreeText;
};

export const ContextPickerHud = (props: {
  readonly picker: ContextPickerControl;
}): ReactElement => {
  const preview = props.picker.state.preview;
  return (
    <div className="pointer-catch flex items-center gap-space-2 max-w-full scroll-flex px-space-3 py-space-2 rounded-md bg-surface-raised border-hairline border-solid border-line-strong shadow-popover text-body-sm text-ink">
      <span className="inline-flex flex-none">
        <Icon name="target" size="icon-sm" />
      </span>
      <div
        role="status"
        aria-live="polite"
        className="flex flex-wrap items-center gap-x-space-2 gap-y-gap-hairline flex-1 scroll-flex status-sentence"
      >
        <span className="font-semibold text-ink status-sentence">
          {preview === undefined ? (
            text("shell.pickContextHint", "ko")
          ) : (
            <DataText value={asDataText(preview.path)} variant="emphasis" />
          )}
        </span>
        {preview?.snippet === undefined ? null : (
          <DataText value={preview.snippet} variant="caption" />
        )}
      </div>
      <button
        type="button"
        data-context-picker-cancel=""
        onClick={props.picker.cancel}
        className="inline-flex flex-none items-center px-space-2 py-space-1 rounded-sm cursor-pointer bg-surface-sunken text-body-sm font-semibold text-ink hover:bg-surface focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring"
      >
        {text("shell.pickContextCancel", "ko")}
      </button>
    </div>
  );
};

export const ShellMain = (props: {
  readonly shell: AppShellProps;
  readonly state: PanelState;
  readonly onChange: (next: PanelState) => void;
}): ReactElement => (
  <main className="relative flex-1 flex flex-col scroll-flex">
    <ShellChatBar
      chat={props.shell.chat ?? null}
      state={props.state}
      onChange={props.onChange}
    />
    {props.shell.main === "fill" ? (
      <div className="flex-1 flex flex-col scroll-flex">
        {props.shell.children}
      </div>
    ) : (
      <ScrollArea direction="vertical">{props.shell.children}</ScrollArea>
    )}
  </main>
);

type PanelPair = readonly [PanelState, (next: PanelState) => void];

export const AssistantLauncherBar = (props: {
  readonly picker: ContextPickerControl | undefined;
  readonly onChange: AppShellProps["onAssistantOpenChange"];
}): ReactElement => (
  <>
    {props.picker === undefined ? null : (
      <ContextPickerTrigger picker={props.picker} />
    )}
    <AssistantLauncher onChange={props.onChange} />
  </>
);

export const ChatDragHandle = (props: {
  readonly onReset?: (() => void) | undefined;
}): ReactElement => (
  <div
    role="region"
    data-chat-drag-handle=""
    aria-label={text("shell.dragChat", "ko")}
    title={text("shell.dragChatHint", "ko")}
    onDoubleClick={props.onReset}
    className="flex flex-none items-center justify-center py-gap-hairline border-b-hairline border-solid border-line bg-surface-sunken rounded-t-md cursor-pointer select-none text-ink-muted hover:text-ink"
  >
    <Icon name="ellipsis" size="icon-sm" />
  </div>
);

export const ChatScroll = (props: {
  readonly chat: ReactElement;
}): ReactElement => (
  <ScrollArea direction="vertical">
    <div className="p-space-4 flex flex-col gap-space-3">{props.chat}</div>
  </ScrollArea>
);

export const useShellPanels = (
  shell: AppShellProps,
): { readonly chat: PanelPair; readonly list: PanelPair } => ({
  chat: usePanelState(
    shell.chatOpen,
    shell.defaultChatOpen,
    shell.onChatOpenChange,
  ),
  list: usePanelState(
    shell.listOpen,
    shell.defaultListOpen,
    shell.onListOpenChange,
  ),
});
