import { Outlet, useMatchRoute } from "@tanstack/react-router";
import { useCallback, useState, type ReactElement } from "react";
import { InstrumentDetail, InstrumentList } from "../features/instruments";
import { SelfCheckBar } from "../features/self-check";
import { useLiveTelemetryHeaderOverlay } from "../features/telemetry";
import { UpdateBar } from "../features/updates";
import { AppShell, IconButton, type PanelState } from "../shared/ds";
import { coreEstimateRuns, coreUpdateClient } from "../shared/ipc";
import { referenceTimestampScope, text, type EntityId } from "../shared/lib";
import { useSignalCardRequests } from "../shared/platform";
import { QuoteTargets, useAssistant } from "./assistant";
import {
  InstrumentSelection,
  TelemetryOverlayScope,
  useNavigate,
  useSources,
  type NavigateFn,
} from "./context";

const ReferenceTimestamp = referenceTimestampScope.Provider;

const destinations = [
  { path: "/", also: "/chat", label: "nav.dashboard", icon: "chart-pie" },
  {
    path: "/briefing",
    also: "/briefings",
    label: "nav.briefing",
    icon: "newspaper",
  },
  {
    path: "/settings",
    also: "/settings/status",
    label: "app.openSettings",
    icon: "settings",
  },
] as const;

const Destinations = (props: {
  readonly shown: EntityId | undefined;
  readonly open: NavigateFn;
}): ReactElement => {
  const matchRoute = useMatchRoute();
  return (
    <>
      {destinations.map((item) => (
        <IconButton
          key={item.path}
          icon={item.icon}
          label={text(item.label, "ko")}
          caption="wide"
          tooltipSide="right"
          pressed={
            props.shown === undefined &&
            (matchRoute({ to: item.path }) !== false ||
              matchRoute({ to: item.also }) !== false)
              ? "pressed"
              : "released"
          }
          onClick={(): void => {
            props.open(item.path);
          }}
        />
      ))}
    </>
  );
};

const mainLayout = (
  match: ReturnType<typeof useMatchRoute>,
  instrument: EntityId | undefined,
): "fill" | "scroll" =>
  instrument === undefined &&
  (match({ to: "/" }) !== false ||
    match({ to: "/chat" }) !== false ||
    match({ to: "/transactions" }) !== false)
    ? "fill"
    : "scroll";

const TrackedList = (props: {
  readonly onSelect: (id: EntityId) => void;
}): ReactElement => (
  <InstrumentList
    sources={useSources()}
    estimates={coreEstimateRuns}
    onSelect={props.onSelect}
  />
);

const ShownInstrument = (props: {
  readonly instrument: EntityId;
  readonly onClose: () => void;
}): ReactElement => (
  <InstrumentDetail
    sources={useSources()}
    estimates={coreEstimateRuns}
    instrument={props.instrument}
    onClose={props.onClose}
  />
);

const StatusBars = (props: {
  readonly onOpenSettings: () => void;
}): ReactElement => {
  const sources = useSources();
  return (
    <>
      <UpdateBar client={coreUpdateClient} />
      <SelfCheckBar
        load={sources.selfCheck}
        onOpenSettings={props.onOpenSettings}
      />
    </>
  );
};

const ShellPage = (props: {
  readonly shown: EntityId | undefined;
  readonly settings: "yes" | "no";
  readonly onSelect: (id: EntityId | undefined) => void;
}): ReactElement =>
  props.shown === undefined || props.settings === "yes" ? (
    <InstrumentSelection value={props.onSelect}>
      <Outlet />
    </InstrumentSelection>
  ) : (
    <ShownInstrument
      key={props.shown}
      instrument={props.shown}
      onClose={(): void => {
        props.onSelect(undefined);
      }}
    />
  );

const Shell = (): ReactElement => {
  const go = useNavigate();
  const [shown, setShown] = useState<EntityId | undefined>(undefined);
  const [listState, setListState] = useState<PanelState>("closed");
  const assistant = useAssistant();
  const matchRoute = useMatchRoute();
  const settings = matchRoute({ to: "/settings", fuzzy: true }) !== false;
  const dashboard =
    matchRoute({ to: "/" }) !== false || matchRoute({ to: "/chat" }) !== false;
  const closeAssistant = assistant.change;
  useSignalCardRequests(
    useCallback((): void => {
      closeAssistant("closed");
      setShown(undefined);
      if (!dashboard) go("/");
    }, [closeAssistant, dashboard, go]),
  );
  const navigateTo: NavigateFn = (path) => {
    setShown(undefined);
    setListState("closed");
    go(path);
  };
  const telemetry = useLiveTelemetryHeaderOverlay((): void => {
    navigateTo("/settings/status");
  });
  const nav = (
    <Destinations shown={settings ? undefined : shown} open={navigateTo} />
  );
  const bars = settings ? null : (
    <StatusBars
      onOpenSettings={(): void => {
        navigateTo("/settings");
      }}
    />
  );
  return (
    <ReferenceTimestamp value={telemetry.serverNow}>
      <TelemetryOverlayScope value={telemetry.headerOverlay}>
        <AppShell
          assistant={assistant.panel}
          assistantOpen={assistant.state}
          onAssistantOpenChange={assistant.change}
          navigation={nav}
          main={mainLayout(matchRoute, shown)}
          listOpen={listState}
          onListOpenChange={setListState}
          list={settings ? null : <TrackedList onSelect={setShown} />}
          status={bars}
        >
          <ShellPage
            shown={shown}
            settings={settings ? "yes" : "no"}
            onSelect={setShown}
          />
        </AppShell>
      </TelemetryOverlayScope>
    </ReferenceTimestamp>
  );
};

export const ShellLayout = (): ReactElement => (
  <QuoteTargets>
    <Shell />
  </QuoteTargets>
);
