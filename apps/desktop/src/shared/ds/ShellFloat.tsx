import { useId, useState, type ReactElement } from "react";
import {
  Group,
  Panel,
  useGroupCallbackRef,
  type GroupImperativeHandle,
} from "react-resizable-panels";
import {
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
const ResizeHandle = (props: {
  readonly edge: ResizeEdge;
  readonly onReset?: (() => void) | undefined;
}): ReactElement => {
  const orientation = resizeOrientations[props.edge];
  return (
    <div
      role="separator"
      tabIndex={0}
      aria-orientation={orientation}
      aria-label={text(resizeLabels[props.edge], "ko")}
      data-assistant-resize={props.edge}
      onDoubleClick={props.onReset}
      className={
        orientation === "vertical"
          ? "flex-none px-gap-hairline cursor-pointer hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring"
          : "flex-none py-gap-hairline cursor-pointer hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring"
      }
    />
  );
};
const AssistantSheet = (props: {
  readonly state: PanelState;
  readonly resizable: "yes" | "no";
  readonly onReset?: () => void;
  readonly children: AppShellProps["assistant"];
}): ReactElement => (
  <div data-assistant-window="" className={sheetClasses[props.state]}>
    {props.resizable === "yes" ? (
      <ResizeHandle edge="left" onReset={props.onReset} />
    ) : null}
    <div className="flex flex-col flex-1 scroll-flex">
      {props.resizable === "yes" ? (
        <ResizeHandle edge="top" onReset={props.onReset} />
      ) : null}
      <ChatDragHandle onReset={props.onReset} />
      <div className="flex flex-col flex-1 scroll-flex">{props.children}</div>
      {props.resizable === "yes" ? (
        <ResizeHandle edge="bottom" onReset={props.onReset} />
      ) : null}
    </div>
    {props.resizable === "yes" ? (
      <ResizeHandle edge="right" onReset={props.onReset} />
    ) : null}
  </div>
);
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
  readonly content: ReactElement;
};
const axisGroup = (args: AxisArgs): ReactElement => (
  <Group
    groupRef={args.setGroup}
    orientation={args.axis}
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
  const [hGroup, setHGroup] = useGroupCallbackRef();
  const [vGroup, setVGroup] = useGroupCallbackRef();
  useFollowEnd(useId(), "none", { state: props.state, hGroup, vGroup });
  const reset = (): void => {
    saveSheetShare({
      rect: floatTools.defaultRect,
      host: { state: props.state, hGroup, vGroup },
    });
  };
  return axisGroup({
    axis: "horizontal",
    ids: ["assistant-left", sheetLimits.id, "assistant-right"],
    shares: floatTools.horizontal(initial),
    minMid: sheetLimits.minSize,
    maxMid: sheetLimits.maxSize,
    setGroup: setHGroup,
    content: axisGroup({
      axis: "vertical",
      ids: ["assistant-top", "assistant-window", "assistant-bottom"],
      shares: floatTools.vertical(initial),
      minMid: sheetLimits.minHeight,
      maxMid: panelShareText(layoutPercent(100)),
      setGroup: setVGroup,
      content: (
        <AssistantSheet state={props.state} resizable="yes" onReset={reset}>
          {props.children}
        </AssistantSheet>
      ),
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
    <AssistantSheet state={props.state} resizable="no">
      {props.children}
    </AssistantSheet>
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
