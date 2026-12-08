import type { ReactElement } from "react";
import { Card, Page, TimestampText } from "../../../shared/ds";
import type { ScreenSources } from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { ordersText } from "../messages";
import { useOrders } from "../model/orders";
import { OrdersStateBody } from "./OrdersViewParts";

type HeaderOverlay = {
  readonly label: UiText;
  readonly icon?: "plug" | "refresh-cw" | "clock" | "circle-alert" | undefined;
  readonly trigger: ReactElement;
  readonly content: ReactElement;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
};

const OrdersBody = (props: {
  readonly load: ScreenSources["orders"];
}): ReactElement => {
  const orders = useOrders(props.load);
  if (orders.view.status === "ready") {
    return (
      <Card
        title={ordersText("tableCaption", "ko")}
        meta={
          <TimestampText
            value={orders.view.data.recordedAt}
            freshness="market"
          />
        }
        activity={{
          phase: orders.phase,
          label: ordersText("refreshing", "ko"),
        }}
      >
        <OrdersStateBody view={orders.view} retry={orders.retry} />
      </Card>
    );
  }
  return <OrdersStateBody view={orders.view} retry={orders.retry} />;
};

export const OrdersScreen = (props: {
  readonly load: ScreenSources["orders"];
  readonly headerOverlay?: HeaderOverlay | undefined;
  readonly onBack: () => void;
}): ReactElement => (
  <Page
    title={ordersText("title", "ko")}
    headerOverlay={props.headerOverlay}
    actions={{
      label: ordersText("backToHome", "ko"),
      onPress: props.onBack,
    }}
  >
    <OrdersBody load={props.load} />
  </Page>
);
