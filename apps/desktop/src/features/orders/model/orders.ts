import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  toScreenState,
  type OrderHistoryView,
  type ScreenSources,
  type ScreenState,
} from "../../../shared/ipc";
import { queryKeys, screenKeys } from "../../../shared/lib";
import { detach } from "../../../shared/platform";

export type OrdersScreenState = ScreenState<OrderHistoryView>;

export const useOrders = (
  load: ScreenSources["orders"],
): { readonly view: OrdersScreenState; readonly retry: () => void } => {
  const client = useQueryClient();
  const query = useQuery({ queryKey: screenKeys.orders, queryFn: load });
  return {
    view: toScreenState(query.data, (data) =>
      data.rows.length === 0 && data.refresh !== "partial-failure"
        ? "empty"
        : "filled",
    ),
    retry: (): void => {
      detach({
        kind: "invalidate-queries",
        client,
        keys: [queryKeys.orders],
      });
    },
  };
};
