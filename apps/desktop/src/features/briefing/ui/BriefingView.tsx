import type { ReactElement } from "react";
import { Button, Card, Inline, Stack } from "../../../shared/ds";
import type { BriefingSummary } from "../../../shared/ipc";
import type { EntityId, ExternalUrl } from "../../../shared/lib";
import { briefingText } from "../messages";
import type { BriefingActivity } from "../model/activity";
import type { BriefingRun } from "../model/runs";
import { Body, Stamp } from "./BriefingReader";
import { RunControl, runVisibility } from "./BriefingRun";

const CardStamp = (props: {
  readonly briefing: BriefingSummary;
  readonly history: (() => void) | undefined;
  readonly activity: BriefingActivity;
  readonly run: BriefingRun | undefined;
}): ReactElement => (
  <Inline gap="space-2" align="center" justify="between" wrap="wrap">
    {[
      <Stamp key="stamp" briefing={props.briefing} activity={props.activity} />,
      ...(runVisibility(props.run) === "shown"
        ? [<RunControl key="run" run={props.run} />]
        : []),
      ...(props.history === undefined
        ? []
        : [
            <Button
              key="history"
              variant="ghost"
              size="control-height-sm"
              onClick={props.history}
            >
              {briefingText("openHistory", "ko")}
            </Button>,
          ]),
    ]}
  </Inline>
);

export type BriefingLayout = "flow" | "fill";

type BriefingViewProps = {
  readonly briefing: BriefingSummary;
  readonly onOpenSource: (url: ExternalUrl) => void;
  readonly onOpenHistory: (() => void) | undefined;
  readonly onOpenInstrument?: ((symbol: EntityId) => void) | undefined;
  readonly layout?: BriefingLayout;
  readonly activity?: BriefingActivity;
  readonly run?: BriefingRun | undefined;
};

export const BriefingView = (props: BriefingViewProps): ReactElement => (
  <Card
    title={briefingText(props.briefing.kind, "ko")}
    layout={props.layout ?? "flow"}
  >
    <Stack gap="space-3">
      <CardStamp
        briefing={props.briefing}
        history={props.onOpenHistory}
        activity={props.activity ?? "idle"}
        run={props.run}
      />
      <Body
        briefing={props.briefing}
        onOpenSource={props.onOpenSource}
        onOpenInstrument={props.onOpenInstrument}
        presentation="full"
        run={props.run}
      />
    </Stack>
  </Card>
);
