import type { ReactElement } from "react";
import {
  Card,
  EmptyState,
  Skeleton,
  StatusBar,
  Page,
} from "../../../shared/ds";
import type {
  CommandFailureReason,
  IpcFailure,
  PortfolioView,
  ScreenSources,
} from "../../../shared/ipc";
import { text, type EntityId, type UiText } from "../../../shared/lib";
import { portfolioText, type PortfolioMessageKey } from "../messages";
import {
  useHoldingStops,
  useHoldingStopsPhase,
  usePortfolio,
  type RefetchPhase,
} from "../model/portfolio";
import { AllocationSection } from "./AllocationSection";
import { HoldingsCard } from "./HoldingsCard";
import { SummaryCard } from "./SummaryCards";

const reasonBodies = {
  network: "errorNetworkBody",
  "server-busy": "errorServerBusyBody",
  "response-mismatch": "errorResponseMismatchBody",
  rejected: "errorRejectedBody",
  "instruments-not-ready": "errorInstrumentsBody",
  "access-denied": "errorAccessBody",
  unknown: "errorUnknownBody",
} as const satisfies Readonly<
  Record<CommandFailureReason, PortfolioMessageKey>
>;

const reasonBody = (
  reason: CommandFailureReason | null | undefined,
): PortfolioMessageKey =>
  reason === null || reason === undefined
    ? "errorUnknownBody"
    : reasonBodies[reason];

const failureBody = (failure: IpcFailure): PortfolioMessageKey => {
  switch (failure.kind) {
    case "command":
      return failure.error.kind === "user-fixable"
        ? "errorAccessBody"
        : reasonBody(failure.error.reason);
    case "framework":
    case "invalid-response":
    case "timeout":
      return "errorUnknownBody";
  }
};

type HeaderOverlay = {
  readonly label: UiText;
  readonly icon?: "plug" | "refresh-cw" | "clock" | "circle-alert" | undefined;
  readonly trigger: ReactElement;
  readonly content: ReactElement;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
};

type Props = {
  readonly sources: Pick<
    ScreenSources,
    "portfolio" | "allocation" | "holdingStops"
  >;
  readonly headerOverlay?: HeaderOverlay | undefined;
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenTransactions: () => void;
  readonly reports: Readonly<
    Record<"holdings" | "candidates" | "economy", ReactElement>
  >;
  readonly briefing: ReactElement;
  readonly signals: ReactElement;
  readonly startup: ReactElement | undefined;
};

const Positions = (props: {
  readonly view: PortfolioView;
  readonly load: ScreenSources["holdingStops"];
  readonly portfolioPhase: RefetchPhase;
  readonly onOpenInstrument: (symbol: EntityId) => void;
  readonly onOpenTransactions: () => void;
}): ReactElement => {
  const stops = useHoldingStops(props.load);
  const stopsPhase = useHoldingStopsPhase(stops.status);
  const phase: RefetchPhase =
    props.portfolioPhase === "fetching" || stopsPhase === "fetching"
      ? "fetching"
      : "idle";
  return (
    <HoldingsCard
      holdings={props.view.holdings}
      stops={stops}
      recordedAt={props.view.recordedAt}
      refetchPhase={phase}
      onOpenInstrument={props.onOpenInstrument}
      onOpenTransactions={props.onOpenTransactions}
    />
  );
};

const accountSections = (
  ready: {
    readonly view: PortfolioView;
    readonly retry: () => void;
    readonly phase: RefetchPhase;
  },
  props: Props,
): Readonly<Record<"overview" | "positions" | "allocation", ReactElement>> => ({
  overview: <SummaryCard view={ready.view} refetchPhase={ready.phase} />,
  positions: (
    <Positions
      view={ready.view}
      load={props.sources.holdingStops}
      portfolioPhase={ready.phase}
      onOpenInstrument={props.onOpenInstrument}
      onOpenTransactions={props.onOpenTransactions}
    />
  ),
  allocation: (
    <AllocationSection load={props.sources.allocation} retry={ready.retry} />
  ),
});

const AccountNotice = (props: {
  readonly state: Exclude<
    ReturnType<typeof usePortfolio>["view"],
    { status: "ready" }
  >;
}): ReactElement => {
  switch (props.state.status) {
    case "loading":
      return (
        <Card title={portfolioText("loadingTitle", "ko")}>
          <Skeleton variant="text" lines={3} />
        </Card>
      );
    case "empty":
      return (
        <EmptyState title={text("app.readySummary", "ko")}>
          {portfolioText("emptyBody", "ko")}
        </EmptyState>
      );
    case "error":
      return (
        <EmptyState title={portfolioText("errorTitle", "ko")}>
          {portfolioText(failureBody(props.state.failure), "ko")}
        </EmptyState>
      );
  }
};

const unavailableSections = (
  state: Exclude<ReturnType<typeof usePortfolio>["view"], { status: "ready" }>,
): ReturnType<typeof accountSections> => {
  const notice = <AccountNotice state={state} />;
  return { overview: notice, positions: notice, allocation: notice };
};

export const PortfolioOverview = (props: Props): ReactElement => {
  const portfolio = usePortfolio(
    props.sources.portfolio,
    props.startup === undefined ? "enabled" : "waiting",
  );
  const view = portfolio.view;
  if (props.startup !== undefined)
    return (
      <Page
        title={text("app.homeTitle", "ko")}
        headerOverlay={props.headerOverlay}
      >
        {props.startup}
      </Page>
    );
  const sections =
    view.status === "ready"
      ? accountSections(
          { view: view.data, retry: portfolio.retry, phase: portfolio.phase },
          props,
        )
      : unavailableSections(view);
  return (
    <Page
      layout="workspace"
      headerOverlay={props.headerOverlay}
      actions={
        view.status === "error"
          ? { label: portfolioText("retry", "ko"), onPress: portfolio.retry }
          : undefined
      }
      title={text("app.homeTitle", "ko")}
      widgets={{
        ...sections,
        ...props.reports,
        briefing: props.briefing,
        signals: props.signals,
      }}
    >
      {view.status === "ready" && view.data.connection === "stored" ? (
        <StatusBar tone="info">{portfolioText("storedNotice", "ko")}</StatusBar>
      ) : undefined}
    </Page>
  );
};
