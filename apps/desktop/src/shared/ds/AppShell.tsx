import { useId, useState, type ReactElement } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { quoteTargetScope, text } from "../lib";
import {
  chatPanelLimits,
  clearChatShare,
  initialChatShare,
  panelSupport,
  readChatShare,
  saveChatShare,
  shellDismiss,
  useFollowEnd,
  useShellResize,
} from "../platform/input";
import { Divider } from "./Divider";
import {
  AssistantSlot,
  assistantFrame,
  ChatScroll,
  ShellMain,
  useShellPanels,
} from "./ShellFloat";
import {
  ChatDivider,
  ChatFooter,
  ShellNavigation,
  ChatHead,
  ListBody,
  RailContent,
  type AppShellProps,
  type ChatProps,
  type PanelState,
} from "./ShellParts";
export type { PanelState } from "./ShellParts";
const listSlotClasses = {
  closed: "hidden window-md:flex relative flex-none w-sidebar-width",
  open: "relative flex flex-none w-sidebar-width",
} as const;
const chatPanelClasses = {
  closed:
    "hidden window-lg:flex flex-none w-chat-width min-w-chat-width-min max-w-chat-width-max flex-col bg-surface scroll-flex",
  open: "flex flex-col bg-surface scroll-flex absolute top-space-1 bottom-space-1 right-space-2 z-panel shadow-popover rounded-md w-chat-width max-w-full window-lg:static window-lg:z-auto window-lg:shadow-none window-lg:min-w-chat-width-min window-lg:max-w-chat-width-max",
} as const;
const ShellSidebar = (props: {
  readonly list: ReactElement | null | undefined;
  readonly rail: ReactElement | null | undefined;
  readonly state: PanelState;
  readonly onChange: (next: PanelState) => void;
}): ReactElement | null => {
  if (props.list === undefined || props.list === null) return null;
  return (
    <>
      <Divider direction="vertical" />
      <aside
        aria-label={text("shell.stockList", "ko")}
        className="flex flex-col items-center gap-space-2 py-space-2 px-space-1 flex-none w-sidebar-collapsed bg-surface scroll-flex window-md:hidden"
      >
        <RailContent
          rail={props.rail ?? null}
          state={props.state}
          onChange={props.onChange}
        />
      </aside>
      <div className={listSlotClasses[props.state]}>
        <aside
          aria-label={text("shell.stockList", "ko")}
          className="absolute w-full top-space-1 bottom-space-1 z-panel flex flex-col bg-surface scroll-flex shadow-popover rounded-md window-md:static window-md:z-auto window-md:shadow-none"
        >
          <ListBody
            list={props.list}
            state={props.state}
            onClose={(): void => {
              props.onChange("closed");
            }}
          />
        </aside>
      </div>
    </>
  );
};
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

const ResizableArea = (props: {
  readonly main: ReactElement;
  readonly chat: ReactElement;
}): ReactElement => {
  const [share, setShare] = useState(readChatShare);
  const [key, setKey] = useState<"a" | "b">("a");
  return (
    <Group orientation="horizontal" className="flex flex-1 scroll-flex">
      <Panel id="shell-main" minSize="40" className="flex flex-col scroll-flex">
        {props.main}
      </Panel>
      <Separator
        aria-label={text("shell.resizeChat", "ko")}
        disableDoubleClick
        onDoubleClick={(): void => {
          clearChatShare();
          setShare(initialChatShare());
          setKey(key === "a" ? "b" : "a");
        }}
        className="flex-none w-border-hairline bg-line hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring"
      />
      <Panel
        key={key}
        id="shell-chat"
        defaultSize={share}
        minSize={chatPanelLimits.min}
        maxSize={chatPanelLimits.max}
        onResize={saveChatShare}
        className="flex flex-col scroll-flex"
      >
        {props.chat}
      </Panel>
    </Group>
  );
};
const ShellChat = (
  props: ChatProps & { readonly main: ReactElement },
): ReactElement => {
  const layout = useShellResize();
  const inner = (
    <>
      <ChatHead
        notice={props.notice ?? null}
        state={props.state}
        onChange={props.onChange}
      />
      <ChatBody chat={props.chat} composer={props.composer ?? null} />
    </>
  );
  if (layout === "resizable")
    return (
      <ResizableArea
        main={props.main}
        chat={
          <aside
            aria-label={text("shell.chat", "ko")}
            className="flex flex-col flex-1 bg-surface scroll-flex"
          >
            {inner}
          </aside>
        }
      />
    );
  return (
    <>
      {props.main}
      <ChatDivider />
      <aside
        aria-label={text("shell.chat", "ko")}
        className={chatPanelClasses[props.state]}
      >
        {inner}
      </aside>
    </>
  );
};
const assistantClasses = {
  closed: "absolute bottom-space-6 right-space-6 z-panel flex",
  regular:
    "absolute top-below-header mt-space-1 bottom-space-1 right-space-2 z-panel flex flex-col w-chat-width max-w-full bg-surface shadow-popover rounded-md border-hairline border-solid border-line scroll-flex",
  wide: "absolute top-below-header mt-space-1 bottom-space-1 right-space-2 z-panel flex flex-col w-full max-w-chat-width-max bg-surface shadow-popover rounded-md border-hairline border-solid border-line scroll-flex",
} as const;
const ShellAssistant = (props: {
  readonly shell: AppShellProps;
  readonly frame: "closed" | "regular" | "wide";
}): ReactElement | null => {
  const target = quoteTargetScope.useTarget();
  return props.shell.assistantOpen === undefined ? null : (
    <aside
      aria-label={text("shell.chat", "ko")}
      className={assistantClasses[props.frame]}
      onDragOver={target?.over}
      onDrop={target?.drop}
    >
      <AssistantSlot shell={props.shell} />
    </aside>
  );
};
export const AppShell = (props: AppShellProps): ReactElement => {
  const panels = useShellPanels(props);
  const [chatState, updateChat] = panels.chat;
  const [listState, updateList] = panels.list;
  const chatSlot = props.chat ?? null;
  const main = (
    <ShellMain shell={props} state={chatState} onChange={updateChat} />
  );
  return (
    <div
      onKeyDown={(event): void => {
        if (shellDismiss(event) !== "dismiss") return;
        if (chatState === "open") updateChat("closed");
        if (listState === "open") updateList("closed");
      }}
      className="relative flex flex-col flex-1 w-full scroll-flex"
    >
      {(props.status ?? null) === null ? null : (
        <div className="flex-none w-full">{props.status}</div>
      )}
      <div className="relative flex flex-1 w-full scroll-flex">
        <ShellNavigation navigation={props.navigation} />
        <div className="relative flex flex-1 scroll-flex">
          {chatSlot === null ? (
            main
          ) : (
            <ShellChat
              main={main}
              chat={chatSlot}
              composer={props.chatComposer}
              notice={props.chatNotice}
              state={chatState}
              onChange={updateChat}
            />
          )}
          <ShellAssistant shell={props} frame={assistantFrame(props)} />
        </div>
        <ShellSidebar
          list={props.list}
          rail={props.rail}
          state={listState}
          onChange={updateList}
        />
      </div>
    </div>
  );
};

export const PanelLayout = (props: {
  readonly fallback: ReactElement;
  readonly children: ReactElement;
}): ReactElement =>
  panelSupport() === "resizable" ? props.children : props.fallback;
