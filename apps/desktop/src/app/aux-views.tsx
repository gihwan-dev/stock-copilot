import type { ReactElement } from "react";
import { BriefingHistoryScreen } from "../features/briefing";
import { OrdersScreen } from "../features/orders";
import { TransactionsScreen } from "../features/transactions";
import { useNavigate, useSources } from "./context";

export const BriefingsRouteView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  return (
    <BriefingHistoryScreen
      load={sources.briefings}
      onBack={(): void => {
        go("/");
      }}
    />
  );
};

export const OrdersView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  return (
    <OrdersScreen
      load={sources.orders}
      onBack={(): void => {
        go("/");
      }}
    />
  );
};

export const TransactionsView = (): ReactElement => {
  const go = useNavigate();
  const sources = useSources();
  return (
    <TransactionsScreen
      load={sources.transactions}
      onBack={(): void => {
        go("/");
      }}
    />
  );
};
