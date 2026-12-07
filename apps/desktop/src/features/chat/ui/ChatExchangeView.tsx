import { memo, useState, type ReactElement } from "react";
import {
  Badge,
  Button,
  Inline,
  Markdown,
  Skeleton,
  Stack,
  Text,
} from "../../../shared/ds";
import type { ExternalUrl, UiText } from "../../../shared/lib";
import { showSignalCards } from "../../../shared/platform";
import { useOpenLink } from "../model/queries";
import { chatText } from "../messages";
import type { AssistantReply, ChatExchange } from "../model/transcript";
import { linkVerdict, replyFold } from "../model/view";
import { ChatCardView } from "./ChatCardView";
import { ChatSources } from "./ChatSources";
import { QuoteChips } from "./QuoteChips";
import { changeLabel, failureLabel, toolLabel } from "./labels";

const denyLinks = (): "deny" => "deny";

const replyNotice = (reply: AssistantReply): UiText | undefined => {
  switch (reply.phase) {
    case "streaming":
      return reply.tool === undefined
        ? chatText("chat.writing", "ko")
        : toolLabel(reply.tool);
    case "done":
      return undefined;
    case "cancelled":
      return chatText("chat.cancelled", "ko");
    case "interrupted":
      return chatText("chat.interrupted", "ko");
    case "rate-limited":
      return chatText("chat.rateLimited", "ko");
    case "failed":
      return failureLabel(reply.failure);
  }
};

const noticeItems = (reply: AssistantReply): readonly ReactElement[] => {
  const notice = replyNotice(reply);
  return notice === undefined
    ? []
    : [
        <Text
          key="notice"
          variant="caption"
          tone={reply.phase === "streaming" ? "ink-muted" : "alert"}
        >
          {notice}
        </Text>,
      ];
};

const numberMarks = {
  computed: {
    tone: "neutral",
    label: chatText("chat.computed", "ko"),
    body: chatText("chat.computedBody", "ko"),
  },
  unverified: {
    tone: "alert",
    label: chatText("chat.unverified", "ko"),
    body: chatText("chat.unverifiedBody", "ko"),
  },
} as const;

const numberItems = (
  numbers: AssistantReply["numbers"],
): readonly ReactElement[] => {
  if (numbers !== "computed" && numbers !== "unverified") return [];
  const mark = numberMarks[numbers];
  return [
    <Inline key="numbers" gap="space-2" wrap="wrap">
      <Badge tone={mark.tone}>{mark.label}</Badge>
      <Text variant="caption" tone="ink-muted">
        {mark.body}
      </Text>
    </Inline>,
  ];
};

const ReplyText = (props: {
  readonly reply: AssistantReply;
  readonly openLink: (url: ExternalUrl) => void;
}): ReactElement => {
  const [open, setOpen] = useState<"open" | "closed">("closed");
  const fold =
    props.reply.phase === "streaming"
      ? ({ kind: "whole" } as const)
      : replyFold(props.reply.text);
  const shown =
    fold.kind === "folded" && open === "closed" ? fold.head : props.reply.text;
  return (
    <Stack gap="space-1">
      <Markdown
        flavor="gfm"
        content={shown}
        linkAllowed={(url) => linkVerdict(props.reply, url)}
        onOpenLink={props.openLink}
      />
      {fold.kind === "folded"
        ? [
            <Inline key="fold" gap="space-1">
              <Button
                variant="ghost"
                size="control-height-sm"
                onClick={() => {
                  setOpen(open === "closed" ? "open" : "closed");
                }}
              >
                {chatText(open === "closed" ? "chat.more" : "chat.less", "ko")}
              </Button>
            </Inline>,
          ]
        : []}
    </Stack>
  );
};

const replyNotes = (reply: AssistantReply): readonly ReactElement[] => [
  ...(reply.researched === "researched"
    ? [
        <Text key="researched" variant="caption" tone="ink-muted">
          {chatText("chat.webResearched", "ko")}
        </Text>,
      ]
    : []),
  ...reply.changes.map((change) =>
    change === "approval-request" ? (
      <Inline key={change} gap="space-2" align="center" wrap="wrap">
        <Text variant="caption" tone="ink-muted">
          {changeLabel(change)}
        </Text>
        <Button
          variant="ghost"
          size="control-height-sm"
          onClick={showSignalCards}
        >
          {chatText("chat.showSignals", "ko")}
        </Button>
      </Inline>
    ) : (
      <Text key={change} variant="caption" tone="ink-muted">
        {changeLabel(change)}
      </Text>
    ),
  ),
];

const BlockGap = (props: { readonly children: ReactElement }): ReactElement => (
  <Stack gap="space-3">
    <Stack gap="space-1">{[]}</Stack>
    {props.children}
    <Stack gap="space-1">{[]}</Stack>
  </Stack>
);

const replyBody = (
  reply: AssistantReply,
  openLink: (url: ExternalUrl) => void,
): ReactElement => {
  if (reply.text !== "") return <ReplyText reply={reply} openLink={openLink} />;
  return reply.phase === "streaming" ? (
    <BlockGap>
      <Skeleton variant="text" />
    </BlockGap>
  ) : (
    <BlockGap>
      <ReplyFooter reply={reply} />
    </BlockGap>
  );
};

const Reply = (props: {
  readonly reply: AssistantReply;
  readonly openLink: (url: ExternalUrl) => void;
}): ReactElement => (
  <Stack gap="space-1">
    <Text variant="caption" tone="ink-subtle">
      {chatText("chat.assistant", "ko")}
    </Text>
    {replyNotes(props.reply)}
    {replyBody(props.reply, props.openLink)}
    {props.reply.cards.map((card) => (
      <ChatCardView key={`${card.kind}-${card.id}`} card={card} />
    ))}
    {props.reply.text === "" && props.reply.phase !== "streaming"
      ? []
      : [<ReplyFooter key="footer" reply={props.reply} />]}
  </Stack>
);

const ReplyFooter = (props: {
  readonly reply: AssistantReply;
}): ReactElement => (
  <Stack gap="space-2">
    {numberItems(props.reply.numbers)}
    {props.reply.phase === "done"
      ? [<ChatSources key="sources" sources={props.reply.sources} />]
      : []}
    {noticeItems(props.reply)}
  </Stack>
);

const Exchange = (props: { readonly exchange: ChatExchange }): ReactElement => {
  const openLink = useOpenLink();
  const quotes = props.exchange.quotes ?? [];
  return (
    <Stack gap="space-3">
      {quotes.length === 0 ? [] : [<QuoteChips key="quotes" quotes={quotes} />]}
      <Inline justify="end">
        <Markdown
          appearance="question"
          content={props.exchange.question}
          linkAllowed={denyLinks}
          onOpenLink={openLink}
        />
      </Inline>
      <Reply reply={props.exchange.reply} openLink={openLink} />
    </Stack>
  );
};

const MemoizedExchange = memo(Exchange);

export const ChatExchangeView: typeof Exchange = (props) => (
  <MemoizedExchange exchange={props.exchange} />
);
