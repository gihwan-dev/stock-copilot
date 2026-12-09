import type { ReactElement } from "react";
import {
  Badge,
  DataText,
  Inline,
  LineChart,
  Percent,
  Stack,
  Table,
  Text,
  type ChartPoint,
} from "../../../shared/ds";
import type { ScorecardCombination } from "../../../shared/ipc";
import type { PercentDisplay, UiText } from "../../../shared/lib";
import { useColorScheme } from "../../../shared/platform";
import { scorecardText } from "../messages";

const ReliabilityChart = (props: {
  readonly data: readonly ChartPoint[];
}): ReactElement => (
  <LineChart
    data={props.data}
    label={scorecardText("scorecard.reliability", "ko")}
    empty={scorecardText("scorecard.reliabilityEmpty", "ko")}
    theme={useColorScheme()}
  />
);

const TableRoot = Table.Root;
const TableHead = Table.Head;
const TableBody = Table.Body;
const TableRow = Table.Row;
const TableHeader = Table.Header;
const TableRowHeader = Table.RowHeader;
const TableCell = Table.Cell;

const line = (
  label: UiText,
  child: Readonly<ReactElement>,
  key?: UiText,
): ReactElement => (
  <Inline key={key} gap="space-2" align="center" wrap="wrap">
    <Text variant="caption" tone="ink-muted">
      {label}
    </Text>
    {child}
  </Inline>
);

const maybePercent = (value: PercentDisplay | undefined): ReactElement =>
  value === undefined ? (
    <Text variant="body-sm">{scorecardText("scorecard.notYet", "ko")}</Text>
  ) : (
    <Percent value={value} />
  );

const Bins = (props: {
  readonly combination: ScorecardCombination;
}): ReactElement => (
  <TableRoot caption={scorecardText("scorecard.binsCaption", "ko")}>
    <TableHead>
      <TableRow>
        <TableHeader>{scorecardText("scorecard.bin", "ko")}</TableHeader>
        <TableHeader align="end">
          {scorecardText("scorecard.meanPrediction", "ko")}
        </TableHeader>
        <TableHeader align="end">
          {scorecardText("scorecard.hitRate", "ko")}
        </TableHeader>
        <TableHeader align="end">
          {scorecardText("scorecard.count", "ko")}
        </TableHeader>
      </TableRow>
    </TableHead>
    <TableBody>
      {props.combination.bins.map((bin): ReactElement => (
        <TableRow key={bin.id}>
          <TableRowHeader>
            <DataText value={bin.label} variant="body-sm" />
          </TableRowHeader>
          <TableCell align="end">
            <DataText value={bin.meanPrediction} variant="body-sm" />
          </TableCell>
          <TableCell align="end">
            <DataText value={bin.hitRate} variant="body-sm" />
          </TableCell>
          <TableCell align="end">
            <DataText value={bin.count} variant="body-sm" />
          </TableCell>
        </TableRow>
      ))}
    </TableBody>
  </TableRoot>
);

const intervalValue = (combination: ScorecardCombination): ReactElement => {
  const { intervalLow, intervalHigh, intervalEdge } = combination;
  if (intervalLow === undefined || intervalHigh === undefined)
    return (
      <Text variant="body-sm">{scorecardText("scorecard.notYet", "ko")}</Text>
    );
  return (
    <Inline gap="space-2" align="center" wrap="wrap">
      {[
        <Inline key="range" gap="space-1" align="center" wrap="wrap">
          <Percent value={intervalLow} />
          <Text variant="body-sm">
            {scorecardText("scorecard.intervalTo", "ko")}
          </Text>
          <Percent value={intervalHigh} />
        </Inline>,
        ...(intervalEdge === "unconfirmed"
          ? [
              <Badge key="edge" tone="neutral">
                {scorecardText("scorecard.edgeUnconfirmed", "ko")}
              </Badge>,
            ]
          : []),
      ]}
    </Inline>
  );
};

const returnsSection = (combination: ScorecardCombination): ReactElement => (
  <Stack key="returns" gap="space-1">
    {line(
      scorecardText("scorecard.signalReturn", "ko"),
      maybePercent(combination.signalReturn),
    )}
    {line(
      scorecardText("scorecard.benchmark", "ko"),
      maybePercent(combination.benchmarkReturn),
    )}
    {line(
      scorecardText("scorecard.interval", "ko"),
      intervalValue(combination),
    )}
  </Stack>
);

export const CombinationView = (props: {
  readonly combination: ScorecardCombination;
}): ReactElement => {
  const points: readonly ChartPoint[] = props.combination.bins.map(
    (bin): ChartPoint => ({ id: bin.id, label: bin.label, value: bin.hitRate }),
  );
  return (
    <Stack gap="space-4">
      {[
        line(
          scorecardText("scorecard.judged", "ko"),
          <DataText value={props.combination.judged} variant="body-sm" />,
          scorecardText("scorecard.judged", "ko"),
        ),
        ...(props.combination.verdict === "pending"
          ? [
              <Text key="pending" variant="body-sm" tone="alert">
                {scorecardText("scorecard.pending", "ko")}
              </Text>,
            ]
          : []),
        line(
          scorecardText("scorecard.brier", "ko"),
          props.combination.brier === undefined ? (
            <Text variant="body-sm">
              {scorecardText("scorecard.notYet", "ko")}
            </Text>
          ) : (
            <DataText value={props.combination.brier} variant="body-sm" />
          ),
          scorecardText("scorecard.brier", "ko"),
        ),
        <ReliabilityChart key="chart" data={points} />,
        <Bins key="bins" combination={props.combination} />,
        returnsSection(props.combination),
        line(
          scorecardText("scorecard.comparisons", "ko"),
          <DataText value={props.combination.comparisons} variant="body-sm" />,
          scorecardText("scorecard.comparisons", "ko"),
        ),
      ]}
    </Stack>
  );
};
