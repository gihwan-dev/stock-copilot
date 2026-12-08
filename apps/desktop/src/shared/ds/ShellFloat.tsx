import { useId, useState, type ReactElement } from "react";
import {
  Group,
  Panel,
  useGroupCallbackRef,
  type GroupImperativeHandle,
} from "react-resizable-panels";
import {
  floatDrag,
  floatTools,
  layoutPercent,
  panelShareText,
  text,
  type PanelShare,
  type ResizeEdge,
} from "../lib";
import {
  panelSupport,
  readSheetShare,
  saveSheetShare,
  sheetLimits,
  useFollowEnd,
} from "../platform/input";
import { ChatScrollSlot } from "./ChatInput";
import {
  ChatFooter,
  ChatHead,
  type AppShellProps,
  type ChatProps,
  type PanelState,
} from "./ShellParts";
import { ChatDragHandle, ChatScroll } from "./ShellPicker";
const sheetClasses = {
  open: "flex flex-1 bg-surface shadow-popover rounded-md border-hairline border-solid border-line scroll-flex pointer-catch",
  closed: "hidden",
} as const;
const resizeOrientations = {
  left: "vertical",
  right: "vertical",
  top: "horizontal",
  bottom: "horizontal",
} as const;
const resizeLabels = {
  left: "shell.resizeChat",
  right: "shell.resizeChatRight",
  top: "shell.resizeChatHeight",
  bottom: "shell.resizeChatBottom",
} as const;
type SheetRect = ReturnType<typeof sheetLimits.readRect>;
const resizeHandle = (
  edge: ResizeEdge,
  rect: SheetRect,
  onReset?: () => void,
): ReactElement => {
  const orientation = resizeOrientations[edge];
  return (
    <div
      role="separator"
      tabIndex={0}
      aria-orientation={orientation}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={floatDrag.edgeValue(rect, edge)}
      aria-label={text(resizeLabels[edge], "ko")}
      data-assistant-resize={edge}
      onDoubleClick={onReset}
      className={
        orientation === "vertical"
          ? "flex-none px-gap-hairline cursor-pointer hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring"
          : "flex-none py-gap-hairline cursor-pointer hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring"
      }
    />
  );
};
const assistantSheet = (props: {
  readonly state: PanelState;
  readonly resizable: "yes" | "no";
  readonly rect: SheetRect;
  readonly onReset?: () => void;
  readonly children: AppShellProps["assistant"];
}): ReactElement => {
  const edge = (side: ResizeEdge): ReactElement | null =>
    props.resizable === "yes"
      ? resizeHandle(side, props.rect, props.onReset)
      : null;
  return (
    <div data-assistant-window="" className={sheetClasses[props.state]}>
      {edge("left")}
      <div className="flex flex-col flex-1 scroll-flex">
        {edge("top")}
        <ChatDragHandle onReset={props.onReset} />
        <div className="flex flex-col flex-1 scroll-flex">{props.children}</div>
        {edge("bottom")}
      </div>
      {edge("right")}
    </div>
  );
};
type SpacerId =
  "assistant-left" | "assistant-right" | "assistant-top" | "assistant-bottom";
type AxisArgs = {
  readonly axis: "horizontal" | "vertical";
  readonly ids: readonly [
    SpacerId,
    typeof sheetLimits.id | "assistant-window",
    SpacerId,
  ];
  readonly shares: ReturnType<typeof floatTools.horizontal>;
  readonly minMid: typeof sheetLimits.minSize | typeof sheetLimits.minHeight;
  readonly maxMid: typeof sheetLimits.maxSize | PanelShare;
  readonly setGroup: (handle: Readonly<GroupImperativeHandle> | null) => void;
  readonly onSync: () => void;
  readonly content: ReactElement;
};
const axisGroup = (args: AxisArgs): ReactElement => (
  <Group
    groupRef={args.setGroup}
    orientation={args.axis}
    onLayoutChange={args.onSync}
    className="flex flex-1 scroll-flex pointer-pass"
  >
    <Panel
      id={args.ids[0]}
      defaultSize={panelShareText(args.shares.start)}
      minSize="0"
      className="flex pointer-pass"
    />
    <Panel
      id={args.ids[1]}
      defaultSize={panelShareText(args.shares.middle)}
      minSize={args.minMid}
      maxSize={args.maxMid}
      className="flex flex-col scroll-flex pointer-pass"
    >
      {args.content}
    </Panel>
    <Panel
      id={args.ids[2]}
      defaultSize={panelShareText(args.shares.end)}
      minSize="0"
      className="flex pointer-pass"
    />
  </Group>
);
const readInitialRect = (): ReturnType<typeof sheetLimits.readRect> =>
  floatTools.nextWidth(sheetLimits.readRect(), readSheetShare());
const ResizableSheet = (props: {
  readonly state: PanelState;
  readonly children: AppShellProps["assistant"];
}): ReactElement => {
  const [initial] = useState(readInitialRect);
  const [rect, setRect] = useState(initial);
  const [hGroup, setHGroup] = useGroupCallbackRef();
  const [vGroup, setVGroup] = useGroupCallbackRef();
  const host = { state: props.state, hGroup, vGroup };
  useFollowEnd(useId(), "none", host);
  const sync = (): void => {
    setRect((cur) => floatDrag.syncHost(host, cur));
  };
  const reset = (): void => {
    saveSheetShare({ rect: floatTools.defaultRect, host });
  };
  return axisGroup({
    axis: "horizontal",
    ids: ["assistant-left", sheetLimits.id, "assistant-right"],
    shares: floatTools.horizontal(initial),
    minMid: sheetLimits.minSize,
    maxMid: sheetLimits.maxSize,
    setGroup: setHGroup,
    onSync: sync,
    content: axisGroup({
      axis: "vertical",
      ids: ["assistant-top", "assistant-window", "assistant-bottom"],
      shares: floatTools.vertical(initial),
      minMid: sheetLimits.minHeight,
      maxMid: panelShareText(layoutPercent(100)),
      setGroup: setVGroup,
      onSync: sync,
      content: assistantSheet({
        state: props.state,
        resizable: "yes",
        rect,
        onReset: reset,
        children: props.children,
      }),
    }),
  });
};
export const AssistantHost = (props: {
  readonly state: PanelState;
  readonly children: AppShellProps["assistant"];
}): ReactElement =>
  panelSupport() === "resizable" ? (
    <ResizableSheet state={props.state}>{props.children}</ResizableSheet>
  ) : (
    assistantSheet({
      state: props.state,
      resizable: "no",
      rect: floatTools.defaultRect,
      children: props.children,
    })
  );
export const ChatBody = (props: {
  readonly chat: ReactElement;
  readonly composer: ReactElement | null;
}): ReactElement => {
  const followId = useId();
  useFollowEnd(followId, props.composer === null ? "none" : "end");
  return (
    <>
      <ChatScrollSlot>
        <div id={followId} className="flex flex-col flex-1 scroll-flex">
          <ChatScroll chat={props.chat} />
        </div>
      </ChatScrollSlot>
      <ChatFooter composer={props.composer} />
    </>
  );
};
export const ChatContent = (props: ChatProps): ReactElement => (
  <>
    <ChatHead
      notice={props.notice ?? null}
      state={props.state}
      onChange={props.onChange}
    />
    <ChatBody chat={props.chat} composer={props.composer ?? null} />
  </>
);
export const PanelLayout = (props: {
  readonly fallback: ReactElement;
  readonly children: ReactElement;
}): ReactElement =>
  panelSupport() === "resizable" ? props.children : props.fallback;
