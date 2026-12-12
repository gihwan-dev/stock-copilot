import type { ReactElement } from "react";
import {
  Badge,
  Button,
  Card,
  Split,
  Stack,
  Inline,
  Money,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type { PortfolioView } from "../../../shared/ipc";
import { useRevealDockWidget } from "../../../shared/lib";
import { portfolioText } from "../messages";
import type { RefetchPhase } from "../model/portfolio";
import { PerformanceSummary } from "./PerformanceCard";
import { CurrencyTable } from "./CurrencyTable";
import { unrealizedNotes } from "./UnrealizedPnl";

const MetaLine = (props: { readonly view: PortfolioView }): ReactElement => (
  <Inline wrap="metadata">
    {[
      <Inline key="recorded" gap="space-1">
        <Text variant="caption" tone="ink-muted">
          {portfolioText("recordedAt", "ko")}
        </Text>
        <TimestampText value={props.view.recordedAt} />
      </Inline>,
      ...(props.view.usdConversion === undefined
        ? []
        : [
            <Inline key="rate-number" gap="space-1">
              <Text variant="caption" tone="ink-muted">
                {portfolioText("dollarUnit", "ko")}
              </Text>
              <Money
                value={props.view.usdConversion.krwPerUsd}
                emphasis="caption"
              />
            </Inline>,
          ]),
      ...(props.view.exchangeRate === undefined
        ? []
        : [
            <Inline key="rate-at" gap="space-1">
              <Text variant="caption" tone="ink-muted">
                {portfolioText("exchangeRateNote", "ko")}
              </Text>
              <TimestampText value={props.view.exchangeRate.at} />
            </Inline>,
          ]),
    ]}
  </Inline>
);

const TotalValue = (props: { readonly view: PortfolioView }): ReactElement => (
  <>
    <Inline gap="space-2" align="center" wrap="wrap">
      <Money
        value={props.view.totalApproximate}
        notation="full"
        emphasis="display"
      />
      <Badge tone="neutral">{portfolioText("totalApproximate", "ko")}</Badge>
    </Inline>
    <PerformanceSummary
      today={props.view.today}
      unrealized={props.view.unrealized}
    />
  </>
);

const ValuationNotes = (props: {
  readonly view: PortfolioView;
}): ReactElement => {
  const openWidget = useRevealDockWidget();
  return (
    <>
      <Stack gap="space-1">
        {[
          <Text key="basis" variant="caption" tone="ink-muted">
            {portfolioText("totalHint", "ko")}
          </Text>,
          ...(props.view.totalCoverage === "partial"
            ? [
                <Text key="partial" variant="caption" tone="ink-muted">
                  {portfolioText("totalPartial", "ko")}
                </Text>,
              ]
            : []),
          ...unrealizedNotes(props.view),
          <MetaLine key="observed" view={props.view} />,
        ]}
      </Stack>
      <Inline gap="space-1" justify="end">
        <Button
          variant="secondary"
          size="control-height-sm"
          onClick={(): void => {
            openWidget("allocation");
          }}
        >
          {portfolioText("allocationLink", "ko")}
        </Button>
      </Inline>
    </>
  );
};

export const SummaryCard = (props: {
  readonly view: PortfolioView;
  readonly refetchPhase?: RefetchPhase | undefined;
}): ReactElement => (
  <Card
    title={portfolioText("totalTitle", "ko")}
    lead="frame"
    meta={<TimestampText value={props.view.recordedAt} />}
    activity={{
      phase: props.refetchPhase ?? "idle",
      label: portfolioText("refreshing", "ko"),
    }}
  >
    <Split
      size="chat-width"
      secondaryFooter={<ValuationNotes view={props.view} />}
    >
      <TotalValue view={props.view} />
      <CurrencyTable view={props.view} />
    </Split>
  </Card>
);
