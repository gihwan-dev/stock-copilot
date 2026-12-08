import { Outlet, useMatchRoute } from "@tanstack/react-router";
import { useCallback, useState, type ReactElement } from "react";
import { InstrumentDetail, InstrumentList } from "../features/instruments";
import { SelfCheckBar } from "../features/self-check";
import { UpdateBar } from "../features/updates";
import { AppShell, IconButton, type PanelState } from "../shared/ds";
import { coreEstimateRuns, coreUpdateClient } from "../shared/ipc";
import { text, type EntityId } from "../shared/lib";
import { useSignalCardRequests } from "../shared/platform";
import { QuoteTargets, useAssistant } from "./assistant";
import {
  InstrumentSelection,
  useNavigate,
  useSources,
  type NavigateFn,
} from "./context";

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
    match({ to: "/orders" }) !== false ||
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
  const openSettings = (): void => {
    setShown(undefined);
    go("/settings");
  };
  const page =
    shown === undefined || settings ? (
      <InstrumentSelection value={setShown}>
        <Outlet />
      </InstrumentSelection>
    ) : (
      <ShownInstrument
        key={shown}
        instrument={shown}
        onClose={(): void => {
          setShown(undefined);
        }}
      />
    );
  return (
    <AppShell
      assistant={assistant.panel}
      assistantOpen={assistant.state}
      onAssistantOpenChange={assistant.change}
      navigation={
        <Destinations
          shown={settings ? undefined : shown}
          open={(path): void => {
            setShown(undefined);
            setListState("closed");
            go(path);
          }}
        />
      }
      main={mainLayout(matchRoute, shown)}
      listOpen={listState}
      onListOpenChange={setListState}
      list={settings ? null : <TrackedList onSelect={setShown} />}
      status={settings ? null : <StatusBars onOpenSettings={openSettings} />}
    >
      {page}
    </AppShell>
  );
};

export const ShellLayout = (): ReactElement => (
  <QuoteTargets>
    <Shell />
  </QuoteTargets>
);
