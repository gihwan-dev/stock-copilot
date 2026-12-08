import { useState, type ReactElement } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { quoteTargetScope, text } from "../lib";
import {
  chatPanelLimits,
  clearChatShare,
  initialChatShare,
  readChatShare,
  saveChatShare,
  shellDismiss,
  useShellResize,
} from "../platform/input";
import { Divider } from "./Divider";
import { AssistantHost, ChatContent } from "./ShellFloat";
import {
  AssistantLauncherBar,
  ContextPickerHud,
  ShellMain,
  useShellPanels,
} from "./ShellPicker";
import {
  ChatDivider,
  ShellNavigation,
  ListBody,
  RailContent,
  type AppShellProps,
  type ChatProps,
  type PanelState,
} from "./ShellParts";
export { PanelLayout } from "./ShellFloat";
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
  const close = (): void => {
    props.onChange("closed");
  };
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
          <ListBody list={props.list} state={props.state} onClose={close} />
        </aside>
      </div>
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
  const inner = (
    <ChatContent
      chat={props.chat}
      composer={props.composer}
      notice={props.notice}
      state={props.state}
      onChange={props.onChange}
    />
  );
  if (useShellResize() === "resizable")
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
const ShellAssistant = (props: {
  readonly shell: AppShellProps;
  readonly state: PanelState;
}): ReactElement => {
  const target = quoteTargetScope.useTarget();
  return (
    <aside
      data-assistant-shell=""
      aria-label={text("shell.chat", "ko")}
      className="absolute top-below-header mt-space-1 bottom-space-1 left-space-1 right-space-2 z-panel flex pointer-pass"
      onDragOver={target?.over}
      onDrop={target?.drop}
    >
      <AssistantHost state={props.state}>{props.shell.assistant}</AssistantHost>
      {props.state === "open" ? null : (
        <div
          data-chat-launcher-bar=""
          className="absolute bottom-space-6 right-space-6 flex items-center gap-space-2 pointer-catch"
        >
          <AssistantLauncherBar
            picker={target?.picker}
            onChange={props.shell.onAssistantOpenChange}
          />
        </div>
      )}
    </aside>
  );
};
const PickerOverlay = (): ReactElement | null => {
  const picker = quoteTargetScope.useTarget()?.picker;
  if (picker?.state.mode !== "picking") return null;
  return (
    <>
      <canvas
        data-context-picker-fill=""
        className="dialog-overlay z-modal block w-full h-full opacity-area pointer-pass"
      />
      <canvas
        data-context-picker-canvas=""
        className="dialog-overlay z-modal block w-full h-full pointer-pass"
      />
      <div
        data-context-picker-hud=""
        className="dialog-overlay z-modal flex items-start justify-center p-space-3 pointer-pass"
      >
        <ContextPickerHud picker={picker} />
      </div>
    </>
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
          {props.assistantOpen === undefined ? null : (
            <ShellAssistant shell={props} state={props.assistantOpen} />
          )}
        </div>
        <ShellSidebar
          list={props.list}
          rail={props.rail}
          state={listState}
          onChange={updateList}
        />
      </div>
      <PickerOverlay />
    </div>
  );
};
