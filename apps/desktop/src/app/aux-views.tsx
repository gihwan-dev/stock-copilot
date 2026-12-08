import type { ReactElement } from "react";
import { BriefingHistoryScreen } from "../features/briefing";
import { OrdersScreen } from "../features/orders";
import { TransactionsScreen } from "../features/transactions";
import { useNavigate, useSources, useTelemetryOverlay } from "./context";

export const BriefingsRouteView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  const headerOverlay = useTelemetryOverlay();
  return (
    <BriefingHistoryScreen
      load={sources.briefings}
      headerOverlay={headerOverlay}
      onBack={(): void => {
        go("/");
      }}
    />
  );
};

export const OrdersView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  const headerOverlay = useTelemetryOverlay();
  return (
    <OrdersScreen
      load={sources.orders}
      headerOverlay={headerOverlay}
      onBack={(): void => {
        go("/");
      }}
    />
  );
};

export const TransactionsView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  const headerOverlay = useTelemetryOverlay();
  return (
    <TransactionsScreen
      load={sources.transactions}
      headerOverlay={headerOverlay}
      onBack={(): void => {
        go("/");
      }}
    />
  );
};
