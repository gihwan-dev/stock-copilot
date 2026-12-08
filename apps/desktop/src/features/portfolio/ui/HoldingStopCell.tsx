import type { ReactElement } from "react";
import {
  Inline,
  Money,
  Percent,
  Stack,
  Text,
  TimestampText,
} from "../../../shared/ds";
import type { HoldingStopView } from "../../../shared/ipc";
import { portfolioText, type PortfolioMessageKey } from "../messages";
import type { StopCellState } from "../model/portfolio";

const standingKeys = {
  holding: "stopGapLabel",
  "price-below": "stopPriceBelow",
  breached: "stopBreached",
} as const satisfies Record<HoldingStopView["standing"], PortfolioMessageKey>;

const storedStandingKeys = {
  holding: "stopStoredGapLabel",
  "price-below": "stopStoredPriceBelow",
  breached: "stopBreached",
} as const satisfies Record<HoldingStopView["standing"], PortfolioMessageKey>;

const pendingKeys = {
  loading: "stopLoading",
  failed: "stopLoadFailed",
  "no-entry": "stopNoEntry",
  delayed: "stopDelayed",
  unavailable: "stopUnavailable",
} as const satisfies Record<
  Exclude<StopCellState["kind"], "ready">,
  PortfolioMessageKey
>;

export const HoldingStopCell = (props: {
  readonly state: StopCellState;
}): ReactElement => {
  if (props.state.kind !== "ready") {
    return (
      <Text variant="caption" tone="ink-muted">
        {portfolioText(pendingKeys[props.state.kind], "ko")}
      </Text>
    );
  }
  const { stop, storedAt } = props.state;
  const labels = storedAt === undefined ? standingKeys : storedStandingKeys;
  const stamp =
    storedAt === undefined
      ? []
      : [
          <Inline key="stored" gap="space-1" align="center" justify="end">
            <Text variant="caption" tone="ink-muted">
              {portfolioText("stopStoredAt", "ko")}
            </Text>
            <TimestampText value={storedAt} />
          </Inline>,
        ];
  return (
    <Stack gap="space-1">
      {[
        <Money key="line" value={stop.line} />,
        <Percent key="gap" value={stop.gapRate} />,
        <Text
          key="standing"
          variant="caption"
          tone={stop.standing === "holding" ? "ink-muted" : "alert"}
        >
          {portfolioText(labels[stop.standing], "ko")}
        </Text>,
        ...stamp,
      ]}
    </Stack>
  );
};
