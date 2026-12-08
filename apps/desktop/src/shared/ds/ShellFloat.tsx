import { useId, useState, type ReactElement } from "react";
import {
  Group,
  Panel,
  Separator,
  useGroupCallbackRef,
  type GroupImperativeHandle,
} from "react-resizable-panels";
import {
  floatTools,
  layoutPercent,
  panelShareText,
  text,
  type LayoutPercent,
  type PanelShare,
  type UiText,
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
  open: "flex flex-col flex-1 bg-surface shadow-popover rounded-md border-hairline border-solid border-line scroll-flex pointer-catch",
  closed: "hidden",
} as const;
const handleHidden = { open: undefined, closed: "true" } as const;
const hHandleClasses = {
  open: "flex-none pl-gap-hairline pointer-catch hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring",
  closed: "flex-none pl-gap-hairline pointer-pass",
} as const;
const vHandleClasses = {
  open: "flex-none pt-gap-hairline pointer-catch hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus focus-visible:outline-focus-ring",
  closed: "flex-none pt-gap-hairline pointer-pass",
} as const;
const AssistantSheet = (props: {
  readonly state: PanelState;
  readonly onReset?: () => void;
  readonly children: AppShellProps["assistant"];
}): ReactElement => (
  <div data-assistant-window="" className={sheetClasses[props.state]}>
    <ChatDragHandle onReset={props.onReset} />
    <div className="flex flex-col flex-1 scroll-flex">{props.children}</div>
  </div>
);
type SpacerId =
  "assistant-left" | "assistant-right" | "assistant-top" | "assistant-bottom";
type AxisArgs = {
  readonly axis: "horizontal" | "vertical";
  readonly resetKey?: "a" | "b";
  readonly ids: readonly [
    SpacerId,
    typeof sheetLimits.id | "assistant-window",
    SpacerId,
  ];
  readonly shares: ReturnType<typeof floatTools.horizontal>;
  readonly minMid: typeof sheetLimits.minSize | typeof sheetLimits.minHeight;
  readonly maxMid: typeof sheetLimits.maxSize | PanelShare;
  readonly labels: readonly [UiText, UiText];
  readonly state: PanelState;
  readonly setGroup: (handle: Readonly<GroupImperativeHandle> | null) => void;
  readonly onReset: () => void;
  readonly onSave: (
    start: LayoutPercent | undefined,
    mid: LayoutPercent | undefined,
  ) => void;
  readonly content: ReactElement;
};
const sheetHandle = (args: {
  readonly axis: "horizontal" | "vertical";
  readonly state: PanelState;
  readonly label: UiText;
  readonly onReset: () => void;
}): ReactElement => (
  <Separator
    aria-label={args.label}
    disableDoubleClick
    disabled={args.state === "closed"}
    aria-hidden={handleHidden[args.state]}
    onDoubleClick={args.onReset}
    className={
      args.axis === "horizontal"
        ? hHandleClasses[args.state]
        : vHandleClasses[args.state]
    }
  />
);
const axisGroup = (args: AxisArgs): ReactElement => (
  <Group
    key={args.resetKey}
    groupRef={args.setGroup}
    orientation={args.axis}
    onLayoutChanged={(layout, meta): void => {
      if (!meta.isUserInteraction) return;
      const m = new Map(Object.entries(meta.requestedLayout ?? layout));
      const start = m.get(args.ids[0]);
      const mid = m.get(args.ids[1]);
      args.onSave(
        start === undefined ? undefined : layoutPercent(start),
        mid === undefined ? undefined : layoutPercent(mid),
      );
    }}
    className="flex flex-1 scroll-flex pointer-pass"
  >
    <Panel
      id={args.ids[0]}
      defaultSize={panelShareText(args.shares.start)}
      minSize="0"
      className="flex pointer-pass"
    />
    {sheetHandle({
      axis: args.axis,
      state: args.state,
      label: args.labels[0],
      onReset: args.onReset,
    })}
    <Panel
      id={args.ids[1]}
      defaultSize={panelShareText(args.shares.middle)}
      minSize={args.minMid}
      maxSize={args.maxMid}
      className="flex flex-col scroll-flex pointer-pass"
    >
      {args.content}
    </Panel>
    {sheetHandle({
      axis: args.axis,
      state: args.state,
      label: args.labels[1],
      onReset: args.onReset,
    })}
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
  const [initial, setInitial] = useState(readInitialRect);
  const [resetKey, setResetKey] = useState<"a" | "b">("a");
  const [hGroup, setHGroup] = useGroupCallbackRef();
  const [vGroup, setVGroup] = useGroupCallbackRef();
  useFollowEnd(useId(), "none", { state: props.state, hGroup, vGroup });
  const reset = (): void => {
    saveSheetShare({ rect: floatTools.defaultRect });
    setInitial(floatTools.defaultRect);
    setResetKey((k) => (k === "a" ? "b" : "a"));
  };
  return axisGroup({
    axis: "horizontal",
    resetKey,
    ids: ["assistant-left", sheetLimits.id, "assistant-right"],
    shares: floatTools.horizontal(initial),
    minMid: sheetLimits.minSize,
    maxMid: sheetLimits.maxSize,
    labels: [
      text("shell.resizeChat", "ko"),
      text("shell.resizeChatRight", "ko"),
    ],
    state: props.state,
    setGroup: setHGroup,
    onReset: reset,
    onSave: (left, width): void => {
      saveSheetShare({
        rect: floatTools.merge(sheetLimits.readRect(), { left, width }),
      });
    },
    content: axisGroup({
      axis: "vertical",
      ids: ["assistant-top", "assistant-window", "assistant-bottom"],
      shares: floatTools.vertical(initial),
      minMid: sheetLimits.minHeight,
      maxMid: panelShareText(layoutPercent(100)),
      labels: [
        text("shell.resizeChatHeight", "ko"),
        text("shell.resizeChatBottom", "ko"),
      ],
      state: props.state,
      setGroup: setVGroup,
      onReset: reset,
      onSave: (top, height): void => {
        saveSheetShare({
          rect: floatTools.merge(sheetLimits.readRect(), { top, height }),
        });
      },
      content: (
        <AssistantSheet state={props.state} onReset={reset}>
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
    <AssistantSheet state={props.state}>{props.children}</AssistantSheet>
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
