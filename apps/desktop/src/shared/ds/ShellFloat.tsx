import type { ReactElement } from "react";
import { text } from "../lib";
import { Icon } from "./Icon";
import { ScrollArea } from "./ScrollArea";
import {
  ShellChatBar,
  usePanelState,
  type AppShellProps,
  type AssistantExtent,
  type PanelState,
} from "./ShellParts";

export const assistantFrame = (
  shell: AppShellProps,
): "closed" | AssistantExtent =>
  shell.assistantOpen === "open" ? (shell.assistantExtent ?? "wide") : "closed";

const contentClasses = {
  open: "flex flex-col flex-1 scroll-flex",
  closed: "hidden",
} as const;

const Launcher = (props: {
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

export const AssistantSlot = (props: {
  readonly shell: AppShellProps;
}): ReactElement => {
  const state = props.shell.assistantOpen ?? "closed";
  return (
    <>
      {state === "open" ? null : (
        <Launcher onChange={props.shell.onAssistantOpenChange} />
      )}
      {(props.shell.assistant ?? null) === null ? null : (
        <AssistantContent state={state}>
          {props.shell.assistant}
        </AssistantContent>
      )}
    </>
  );
};

const AssistantContent = (props: {
  readonly state: PanelState;
  readonly children: AppShellProps["assistant"];
}): ReactElement => (
  <div className={contentClasses[props.state]}>{props.children}</div>
);

export const ChatScroll = (props: {
  readonly chat: ReactElement;
}): ReactElement => (
  <ScrollArea direction="vertical">
    <div className="p-space-4 flex flex-col gap-space-3">{props.chat}</div>
  </ScrollArea>
);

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

type Panel = readonly [PanelState, (next: PanelState) => void];

export const useShellPanels = (
  shell: AppShellProps,
): { readonly chat: Panel; readonly list: Panel } => ({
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
