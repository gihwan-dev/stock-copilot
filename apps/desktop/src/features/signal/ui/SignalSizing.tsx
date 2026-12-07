import type { ReactElement } from "react";
import {
  DataText,
  Inline,
  Money,
  Percent,
  Quantity,
  Stack,
  Text,
} from "../../../shared/ds";
import type {
  SignalCardView,
  SignalSizingGap,
  SignalWeightGap,
} from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { signalText, type SignalMessageKey } from "../messages";

type SignalSizing = SignalCardView["sizing"];

const gapKeys = {
  "no-proposal": "sizingNoProposal",
  unreadable: "sizingUnreadable",
  "price-unknown": "sizingPriceUnknown",
  "not-computable": "sizingNotComputable",
} as const satisfies Record<SignalSizingGap, SignalMessageKey>;

const weightKeys = {
  "insufficient-cash": "weightInsufficientCash",
  "sell-exceeds-holding": "weightSellExceedsHolding",
  "account-unreadable": "weightAccountUnreadable",
  "not-computable": "weightNotComputable",
} as const satisfies Record<SignalWeightGap, SignalMessageKey>;

const weightGapKey = (gap: SignalWeightGap | undefined): SignalMessageKey =>
  gap === undefined ? "weightNotComputable" : weightKeys[gap];

const blockingNotice = (
  gap: SignalWeightGap | undefined,
): readonly ReactElement[] => {
  switch (gap) {
    case "insufficient-cash":
      return [
        <Text key="blocking" variant="caption" tone="alert">
          {signalText("sizingInsufficientCash", "ko")}
        </Text>,
      ];
    case "sell-exceeds-holding":
      return [
        <Text key="blocking" variant="caption" tone="alert">
          {signalText("sizingSellExceedsHolding", "ko")}
        </Text>,
      ];
    case "account-unreadable":
    case "not-computable":
    case undefined:
      return [];
  }
};

export const Fact = (props: {
  readonly label: UiText;
  readonly children: ReactElement;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    <Text variant="caption" tone="ink-muted">
      {props.label}
    </Text>
    {props.children}
  </Inline>
);

export const SizingSummary = (props: {
  readonly sizing: SignalSizing;
}): ReactElement => {
  switch (props.sizing.kind) {
    case "pending":
      return (
        <Text variant="body-sm" tone="ink-muted">
          {signalText("sizingPending", "ko")}
        </Text>
      );
    case "zero":
      return <DataText value={props.sizing.reason} variant="body-sm" />;
    case "unavailable":
      return (
        <Text variant="body-sm" tone="ink-muted">
          {signalText(gapKeys[props.sizing.reason], "ko")}
        </Text>
      );
    case "sized":
      return (
        <Stack gap="space-1">
          {[
            <Inline key="facts" gap="space-3" align="center" wrap="wrap">
              <Fact label={signalText("quantity", "ko")}>
                <Quantity value={props.sizing.quantity} />
              </Fact>
              <Fact
                label={signalText(
                  props.sizing.amountBasis === "estimated"
                    ? "amountEstimated"
                    : "amount",
                  "ko",
                )}
              >
                <Money value={props.sizing.amount} />
              </Fact>
            </Inline>,
            ...blockingNotice(props.sizing.weightGap),
          ]}
        </Stack>
      );
  }
};

export const SizingFacts = (props: {
  readonly sizing: SignalSizing;
}): ReactElement => {
  if (props.sizing.kind !== "sized") return <Stack gap="space-1">{[]}</Stack>;
  return (
    <Stack gap="space-1">
      <Fact label={signalText("costs", "ko")}>
        {props.sizing.costs === undefined ? (
          <Text variant="body-sm">{signalText("costsUnknown", "ko")}</Text>
        ) : (
          <Money value={props.sizing.costs} />
        )}
      </Fact>
      <Fact label={signalText("weightAfter", "ko")}>
        {props.sizing.weightAfter === undefined ? (
          <Text variant="body-sm">
            {signalText(weightGapKey(props.sizing.weightGap), "ko")}
          </Text>
        ) : (
          <Percent value={props.sizing.weightAfter} />
        )}
      </Fact>
    </Stack>
  );
};
