import type { ReactElement } from "react";
import { Money, Table, Text } from "../../../shared/ds";
import type { CurrencyValue, PortfolioView } from "../../../shared/ipc";
import type { Currency } from "../../../shared/lib";
import { portfolioText, type PortfolioMessageKey } from "../messages";
import { profitLine, signedLine, ValueWithProfit } from "./UnrealizedPnl";

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const currencyKeys = {
  KRW: "currencyKrw",
  USD: "currencyUsd",
} as const satisfies Record<Currency, PortfolioMessageKey>;

const CurrencyRow = (props: {
  readonly value: CurrencyValue;
}): ReactElement => (
  <TableRow>
    <TableRowHeader>
      {portfolioText(currencyKeys[props.value.currency], "ko")}
    </TableRowHeader>
    <TableCell align="end">
      <ValueWithProfit
        value={<Money value={props.value.holdings} />}
        profit={profitLine(props.value.profit)}
      />
    </TableCell>
    <TableCell align="end">
      {props.value.buyingPower === undefined ? (
        <Text variant="caption" tone="ink-muted">
          {portfolioText("notObserved", "ko")}
        </Text>
      ) : (
        <Money value={props.value.buyingPower} />
      )}
    </TableCell>
  </TableRow>
);

const ConvertedRow = (props: {
  readonly value: NonNullable<PortfolioView["usdConversion"]>;
}): ReactElement => (
  <TableRow>
    <TableRowHeader>{portfolioText("dollarConverted", "ko")}</TableRowHeader>
    <TableCell align="end">
      <ValueWithProfit
        value={<Money value={props.value.holdingsKrw} />}
        profit={signedLine(props.value.profitKrw)}
      />
    </TableCell>
    <TableCell align="end">
      <Money value={props.value.buyingPowerKrw} />
    </TableCell>
  </TableRow>
);

export const CurrencyTable = (props: {
  readonly view: PortfolioView;
}): ReactElement => (
  <TableRoot
    dense="compact"
    frame="currency"
    caption={portfolioText("currencyTitle", "ko")}
  >
    <TableHead>
      <TableRow>
        <TableHeader>{portfolioText("currencyColumn", "ko")}</TableHeader>
        <TableHeader align="end">
          {portfolioText(
            props.view.currencies.some((value) => value.profit !== undefined)
              ? "holdingsProfitColumn"
              : "holdingsColumn",
            "ko",
          )}
        </TableHeader>
        <TableHeader align="end">
          {portfolioText("buyingPowerColumn", "ko")}
        </TableHeader>
      </TableRow>
    </TableHead>
    <TableBody>
      {[
        ...props.view.currencies.map((value): ReactElement => (
          <CurrencyRow key={value.currency} value={value} />
        )),
        ...(props.view.usdConversion === undefined
          ? []
          : [
              <ConvertedRow key="converted" value={props.view.usdConversion} />,
            ]),
      ]}
    </TableBody>
  </TableRoot>
);
