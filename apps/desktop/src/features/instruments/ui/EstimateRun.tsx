import type { ReactElement } from "react";
import { Badge, Button, Card, Inline, Text } from "../../../shared/ds";
import { manualRunAction, type ManualRun } from "../../../shared/ipc";
import { instrumentsText } from "../messages";
import { rowBadge, type EstimatePhase } from "../model/estimate-runs";

export const RowActivity = (props: {
  readonly phase: EstimatePhase;
}): ReactElement | null => {
  const badge = rowBadge(props.phase);
  switch (badge) {
    case "none":
      return null;
    case "running":
      return (
        <Badge tone="primary">{instrumentsText("row.running", "ko")}</Badge>
      );
    case "waiting":
      return <Badge>{instrumentsText("row.waiting", "ko")}</Badge>;
    case "failed":
      return <Badge tone="alert">{instrumentsText("row.failed", "ko")}</Badge>;
  }
};

export const EstimateState = (props: {
  readonly phase: EstimatePhase;
}): ReactElement => {
  const label = instrumentsText(`estimate.${props.phase}`, "ko");
  if (props.phase === "running") return <Badge tone="primary">{label}</Badge>;
  if (props.phase === "failed" || props.phase === "request-failed")
    return <Badge tone="alert">{label}</Badge>;
  return (
    <Text variant="body-sm" tone="ink-muted">
      {label}
    </Text>
  );
};

export const EstimateAction = (props: {
  readonly phase: EstimatePhase;
  readonly onRun: () => void;
  readonly onCancel: () => void;
}): ReactElement => {
  const action = manualRunAction(props.phase);
  return action === "cancel" ? (
    <Button
      variant="secondary"
      size="control-height-sm"
      onClick={props.onCancel}
    >
      {instrumentsText("estimateCancel", "ko")}
    </Button>
  ) : (
    <Button
      variant="secondary"
      size="control-height-sm"
      disabled={action === "busy" ? "disabled" : "enabled"}
      onClick={props.onRun}
    >
      {instrumentsText("estimateRun", "ko")}
    </Button>
  );
};

export const EstimateRun = (props: {
  readonly phase: EstimatePhase;
  readonly manualRun: ManualRun;
  readonly onRun: () => void;
  readonly onCancel: () => void;
}): ReactElement | null => {
  if (props.manualRun === "unavailable" && props.phase === "idle") return null;
  return (
    <Card title={instrumentsText("estimateTitle", "ko")}>
      <Inline gap="space-2" align="center" justify="between" wrap="wrap">
        {[
          <EstimateState key="state" phase={props.phase} />,
          ...(props.manualRun === "available"
            ? [
                <EstimateAction
                  key="action"
                  phase={props.phase}
                  onRun={props.onRun}
                  onCancel={props.onCancel}
                />,
              ]
            : []),
        ]}
      </Inline>
    </Card>
  );
};
