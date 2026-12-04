import { useMutation } from "@tanstack/react-query";
import { useMatchRoute } from "@tanstack/react-router";
import { useCallback, useState, type ReactElement } from "react";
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

type Extent = "regular" | "wide";

export type Assistant = {
  readonly state: PanelState;
  readonly extent: Extent;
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
  readonly extent: Extent;
  readonly onExtent: (next: Extent) => void;
  readonly onMinimize: () => void;
}): ReactElement => (
  <Inline gap="space-1" align="center">
    <IconButton
      icon={props.extent === "wide" ? "panel-left-close" : "panel-left-open"}
      label={text(
        props.extent === "wide" ? "shell.narrowChat" : "shell.widenChat",
        "ko",
      )}
      size="control-height-sm"
      onClick={(): void => {
        props.onExtent(props.extent === "wide" ? "regular" : "wide");
      }}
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
  const [extent, setExtent] = useState<Extent>("wide");
  const open = useCallback((): void => {
    setChosen("open");
  }, []);
  const quotes = useQuoteInbox(open);
  return {
    state: choice ?? "closed",
    extent,
    change: setChosen,
    panel:
      choice === undefined ? null : (
        <AssistantPanel
          quotes={quotes}
          controls={
            <PanelControls
              extent={extent}
              onExtent={setExtent}
              onMinimize={(): void => {
                setChosen("closed");
              }}
            />
          }
        />
      ),
  };
};
