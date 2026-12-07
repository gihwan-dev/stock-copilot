import type { ReactElement } from "react";
import {
  DataText,
  Inline,
  Money,
  PriceChange,
  Stack,
  Table,
  Text,
} from "../../../shared/ds";
import type { CurrencyValue, PortfolioView } from "../../../shared/ipc";
import { portfolioText, type PortfolioMessageKey } from "../messages";

const TableRow = Table.Row;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

type Unrealized = NonNullable<CurrencyValue["profit"]>;
type Signed = NonNullable<PortfolioView["today"]>;
type Gap = Exclude<Unrealized["state"], "ready">;

const totalGapKeys = {
  empty: "unrealizedEmpty",
  "missing-fx": "unrealizedMissingFx",
  "missing-price": "unrealizedMissingPrice",
  "not-computable": "unrealizedNotComputable",
} as const satisfies Record<Gap, PortfolioMessageKey>;

const cellGapKeys = {
  empty: undefined,
  "missing-fx": "unrealizedCellMissingFx",
  "missing-price": "unrealizedCellMissingPrice",
  "not-computable": "unrealizedCellNotComputable",
} as const satisfies Record<Gap, PortfolioMessageKey | undefined>;

const Muted = (props: { readonly text: PortfolioMessageKey }): ReactElement => (
  <Text variant="caption" tone="ink-muted">
    {portfolioText(props.text, "ko")}
  </Text>
);

export const signedLine = (
  value: Signed | undefined,
): readonly ReactElement[] =>
  value === undefined
    ? []
    : [
        <Inline key="profit" gap="space-1" justify="end">
          <PriceChange
            emphasis="caption"
            amount={value.amount}
            rate={value.rate}
            direction={value.direction}
          />
        </Inline>,
      ];

export const profitLine = (
  value: Unrealized | undefined,
): readonly ReactElement[] => {
  if (value === undefined) return [];
  if (value.state === "ready") return signedLine(value.profit);
  const reason = cellGapKeys[value.state];
  return reason === undefined ? [] : [<Muted key="profit" text={reason} />];
};

export const ValueWithProfit = (props: {
  readonly value: ReactElement;
  readonly profit: readonly ReactElement[];
}): ReactElement => (
  <Stack gap="space-1">
    {[
      <Inline key="value" gap="space-1" justify="end">
        {props.value}
      </Inline>,
      ...props.profit,
    ]}
  </Stack>
);

const TotalValue = (props: { readonly value: Unrealized }): ReactElement =>
  props.value.state === "ready" ? (
    <Stack gap="space-1">
      {[
        <Inline key="profit" gap="space-1" justify="end">
          <PriceChange
            amount={props.value.profit.amount}
            rate={props.value.profit.rate}
            direction={props.value.profit.direction}
          />
        </Inline>,
        <Inline key="basis" gap="space-1" justify="end" wrap="wrap">
          <Muted text="unrealizedBasis" />
          <Money value={props.value.purchase} emphasis="caption" />
          <Muted text="unrealizedBasisSuffix" />
        </Inline>,
        ...(props.value.basis === "approximate"
          ? [
              <Inline key="approximate" gap="space-1" justify="end">
                <Muted text="unrealizedApproximateMark" />
              </Inline>,
            ]
          : []),
      ]}
    </Stack>
  ) : (
    <Muted text={totalGapKeys[props.value.state]} />
  );

export const UnrealizedRow = (props: {
  readonly value: Unrealized;
}): ReactElement => (
  <TableRow>
    <TableRowHeader>{portfolioText("unrealizedTitle", "ko")}</TableRowHeader>
    <TableCell align="end">
      <TotalValue value={props.value} />
    </TableCell>
  </TableRow>
);

export const unrealizedNotes = (
  view: PortfolioView,
): readonly ReactElement[] => [
  ...(view.unrealized?.state === "ready" &&
  view.unrealized.basis === "approximate"
    ? [<Muted key="approximate" text="unrealizedApproximate" />]
    : []),
  ...(view.holdingsWithoutCost === undefined
    ? []
    : [
        <Inline key="without-cost" gap="space-1" wrap="wrap">
          <Muted text="unrealizedWithoutCost" />
          <DataText value={view.holdingsWithoutCost} variant="caption" />
        </Inline>,
      ]),
];
