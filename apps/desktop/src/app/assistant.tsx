import { useMutation } from "@tanstack/react-query";
import { useMatchRoute } from "@tanstack/react-router";
import {
  createContext,
  use,
  useCallback,
  useMemo,
  useState,
  type ReactElement,
} from "react";
import { ChatWorkspace, withoutSent, type QuoteDraft } from "../features/chat";
import {
  Disclosure,
  IconButton,
  Inline,
  Page,
  Text,
  type PanelState,
} from "../shared/ds";
import {
  addQuote,
  idleContextPicker,
  quoteTargetScope,
  text,
  type ContextPickerSetter,
  type ContextPickerSnapshot,
  type DockPanel,
  type Quote,
  type QuoteTarget,
} from "../shared/lib";
import {
  allowQuoteDrop,
  receiveQuoteDrop,
  showFrameMenu,
  useQuoteRequests,
} from "../shared/platform";
import { settledChoice } from "./assistant-state";
import { useSources } from "./context";
import { frameQuote } from "./frame-quote";

export type Assistant = {
  readonly state: PanelState;
  readonly panel: ReactElement | null;
  readonly change: (next: PanelState) => void;
};

type PickerContextValue = {
  readonly state: ContextPickerSnapshot;
  readonly set: ContextPickerSetter;
};

const noopPickerSet: ContextPickerSetter = () => undefined;
const PickerStateContext = createContext<PickerContextValue>({
  state: idleContextPicker,
  set: noopPickerSet,
});
const QuoteTargetContext = quoteTargetScope.Context;

export const QuoteTargets = (props: {
  readonly children: ReactElement;
}): ReactElement => {
  const [picker, setPicker] =
    useState<ContextPickerSnapshot>(idleContextPicker);
  const toggle = useCallback((): void => {
    setPicker((current) =>
      current.mode === "picking"
        ? idleContextPicker
        : { mode: "picking", preview: undefined },
    );
  }, []);
  const cancel = useCallback((): void => {
    setPicker(idleContextPicker);
  }, []);
  const target = useMemo<QuoteTarget>(
    () => ({
      over: allowQuoteDrop,
      drop: receiveQuoteDrop,
      frameMenu: showFrameMenu,
      picker: { state: picker, toggle, cancel },
    }),
    [picker, toggle, cancel],
  );
  const pickerState = useMemo<PickerContextValue>(
    () => ({ state: picker, set: setPicker }),
    [picker],
  );
  return (
    <PickerStateContext value={pickerState}>
      <QuoteTargetContext value={target}>{props.children}</QuoteTargetContext>
    </PickerStateContext>
  );
};

const PanelControls = (props: {
  readonly picking: ContextPickerSnapshot["mode"];
  readonly onTogglePick: () => void;
  readonly onMinimize: () => void;
}): ReactElement => (
  <Inline gap="space-1" align="center">
    <IconButton
      icon="target"
      label={text("shell.pickContext", "ko")}
      size="control-height-sm"
      pressed={props.picking === "picking" ? "pressed" : "released"}
      onClick={props.onTogglePick}
    />
    <IconButton
      icon="minus"
      label={text("shell.minimizeChat", "ko")}
      size="control-height-sm"
      onClick={props.onMinimize}
    />
  </Inline>
);

const AssistantPanel = (props: {
  readonly quotes: QuoteDraft;
  readonly controls: ReactElement;
}): ReactElement => (
  <ChatWorkspace quotes={props.quotes}>
    {(conversation): ReactElement => (
      <Page
        title={text("shell.chat", "ko")}
        layout="fill"
        conversation={conversation}
        navigation={props.controls}
      >
        <Disclosure title={text("notice.chatDataShort", "ko")}>
          <Text>{text("notice.chatData", "ko")}</Text>
        </Disclosure>
      </Page>
    )}
  </ChatWorkspace>
);

const useQuoteInbox = (open: () => void): QuoteDraft => {
  const sources = useSources();
  const picker = use(PickerStateContext);
  const [quotes, setQuotes] = useState<readonly Quote[]>([]);
  const receive = useCallback(
    (quote: Quote | undefined): void => {
      open();
      if (quote !== undefined) setQuotes((current) => addQuote(current, quote));
    },
    [open],
  );
  const frame = useMutation({
    mutationFn: (panel: DockPanel) => frameQuote(sources, panel),
    onSuccess: receive,
  });
  const askFrame = frame.mutate;
  const onFrame = useCallback(
    (panel: DockPanel): void => {
      askFrame(panel);
    },
    [askFrame],
  );
  const accept = useCallback((sent: readonly Quote[]): void => {
    setQuotes((current) => withoutSent(current, sent));
  }, []);
  useQuoteRequests({
    onQuote: receive,
    onFrame,
    pickerMode: picker.state.mode,
    onPickerChange: picker.set,
  });
  return { items: quotes, change: setQuotes, accept };
};

export const useAssistant = (): Assistant => {
  const routed = useMatchRoute()({ to: "/chat" }) !== false;
  const target = quoteTargetScope.useTarget();
  const [chosen, setChosen] = useState<PanelState | undefined>(undefined);
  const choice = settledChoice(chosen, routed ? "chat-route" : "elsewhere");
  if (choice !== chosen) setChosen(choice);
  const open = useCallback((): void => {
    setChosen("open");
  }, []);
  const quotes = useQuoteInbox(open);
  return {
    state: choice ?? "closed",
    change: setChosen,
    panel:
      choice === undefined ? null : (
        <AssistantPanel
          quotes={quotes}
          controls={
            <PanelControls
              picking={target?.picker?.state.mode ?? "idle"}
              onTogglePick={(): void => {
                if (target?.picker !== undefined) target.picker.toggle();
              }}
              onMinimize={(): void => {
                setChosen("closed");
              }}
            />
          }
        />
      ),
  };
};
