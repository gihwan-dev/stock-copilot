import { useMutation } from "@tanstack/react-query";
import { useMatchRoute } from "@tanstack/react-router";
import { useCallback, useState, type ReactElement } from "react";
import { ChatWorkspace, withoutSent, type QuoteDraft } from "../features/chat";
import {
  IconButton,
  Inline,
  Page,
  Stack,
  Text,
  type PanelState,
} from "../shared/ds";
import {
  addQuote,
  quoteTargetScope,
  text,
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

const quoteTarget: QuoteTarget = {
  over: allowQuoteDrop,
  drop: receiveQuoteDrop,
  frameMenu: showFrameMenu,
};

const QuoteTargetContext = quoteTargetScope.Context;

export const QuoteTargets = (props: {
  readonly children: ReactElement;
}): ReactElement => (
  <QuoteTargetContext value={quoteTarget}>{props.children}</QuoteTargetContext>
);

const PanelControls = (props: {
  readonly onMinimize: () => void;
}): ReactElement => (
  <IconButton
    icon="minus"
    label={text("shell.minimizeChat", "ko")}
    size="control-height-sm"
    onClick={props.onMinimize}
  />
);

const DataNotice = (): ReactElement => {
  const [state, setState] = useState<"open" | "closed">("closed");
  return (
    <Stack gap="space-1">
      <Inline gap="space-1" justify="between">
        <Text variant="caption" tone="ink-subtle">
          {text("notice.chatDataShort", "ko")}
        </Text>
        <IconButton
          icon={state === "open" ? "chevron-up" : "chevron-down"}
          label={text(
            state === "open" ? "shell.hideChatNotice" : "shell.showChatNotice",
            "ko",
          )}
          expanded={state}
          size="control-height-sm"
          onClick={(): void => {
            setState(state === "open" ? "closed" : "open");
          }}
        />
      </Inline>
      {state === "open"
        ? [
            <Text key="detail" variant="caption" tone="ink-subtle">
              {text("notice.chatData", "ko")}
            </Text>,
          ]
        : []}
    </Stack>
  );
};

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
        <DataNotice />
      </Page>
    )}
  </ChatWorkspace>
);

const useQuoteInbox = (open: () => void): QuoteDraft => {
  const sources = useSources();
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
  useQuoteRequests({ onQuote: receive, onFrame });
  return { items: quotes, change: setQuotes, accept };
};

export const useAssistant = (): Assistant => {
  const routed = useMatchRoute()({ to: "/chat" }) !== false;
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
              onMinimize={(): void => {
                setChosen("closed");
              }}
            />
          }
        />
      ),
  };
};
