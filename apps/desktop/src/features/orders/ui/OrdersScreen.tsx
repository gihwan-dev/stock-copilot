import type { ReactElement } from "react";
import { Page } from "../../../shared/ds";
import type { ScreenSources } from "../../../shared/ipc";
import { ordersText } from "../messages";
import { useOrders } from "../model/orders";
import { OrdersStateBody } from "./OrdersViewParts";

const OrdersBody = (props: {
  readonly load: ScreenSources["orders"];
}): ReactElement => {
  const orders = useOrders(props.load);
  return <OrdersStateBody view={orders.view} retry={orders.retry} />;
};

export const OrdersScreen = (props: {
  readonly load: ScreenSources["orders"];
  readonly onBack: () => void;
}): ReactElement => (
  <Page
    layout="fill"
    title={ordersText("title", "ko")}
    actions={{
      label: ordersText("backToHome", "ko"),
      onPress: props.onBack,
    }}
  >
    <OrdersBody load={props.load} />
  </Page>
);
