import { useId, useState, type ReactElement } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { text } from "../lib";
import {
  readSheetShare,
  saveSheetShare,
  sheetLimits,
  useFollowEnd,
} from "../platform/input";
import { Icon } from "./Icon";
import { ScrollArea } from "./ScrollArea";
import {
  ChatFooter,
  ShellChatBar,
  usePanelState,
  type AppShellProps,
  type PanelState,
} from "./ShellParts";

export const AssistantLauncher = (props: {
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

const sheetClasses = {
  open: "flex flex-col flex-1 bg-surface shadow-popover rounded-md border-hairline border-solid border-line scroll-flex pointer-catch",
  closed: "hidden",
} as const;

export const AssistantSheet = (props: {
  readonly state: PanelState;
  readonly children: AppShellProps["assistant"];
}): ReactElement => (
  <div className={sheetClasses[props.state]}>{props.children}</div>
);

const handleHidden = { open: undefined, closed: "true" } as const;

const sheetHandleClasses = {
  open: "flex-none pl-gap-hairline pointer-catch hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring",
  closed: "flex-none pl-gap-hairline",
} as const;

export const ResizableSheet = (props: {
  readonly state: PanelState;
  readonly children: ReactElement;
}): ReactElement => {
  const [share] = useState(readSheetShare);
  return (
    <Group
      orientation="horizontal"
      onLayoutChanged={(layout, meta): void => {
        if (meta.isUserInteraction)
          saveSheetShare({
            asPercentage:
              new Map(Object.entries(meta.requestedLayout ?? layout)).get(
                sheetLimits.id,
              ) ?? 0,
          });
      }}
      className="flex flex-1 scroll-flex"
    >
      <Panel id="assistant-gap" className="flex" />
      <Separator
        aria-label={text("shell.resizeChat", "ko")}
        disabled={props.state === "closed"}
        aria-hidden={handleHidden[props.state]}
        onDoubleClick={(): void => {
          saveSheetShare({ asPercentage: share });
        }}
        className={sheetHandleClasses[props.state]}
      />
      <Panel
        id={sheetLimits.id}
        defaultSize={share}
        minSize={sheetLimits.minSize}
        maxSize={sheetLimits.maxSize}
        className="flex flex-col scroll-flex"
      >
        {props.children}
      </Panel>
    </Group>
  );
};

const ChatScroll = (props: { readonly chat: ReactElement }): ReactElement => (
  <ScrollArea direction="vertical">
    <div className="p-space-4 flex flex-col gap-space-3">{props.chat}</div>
  </ScrollArea>
);

export const ChatBody = (props: {
  readonly chat: ReactElement;
  readonly composer: ReactElement | null;
}): ReactElement => {
  const followId = useId();
  useFollowEnd(followId, props.composer === null ? "none" : "end");
  return (
    <>
      <div id={followId} className="flex flex-col flex-1 scroll-flex">
        <ChatScroll chat={props.chat} />
      </div>
      <ChatFooter composer={props.composer} />
    </>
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
