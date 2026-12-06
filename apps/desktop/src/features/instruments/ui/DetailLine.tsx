import type { ReactElement } from "react";
import { Inline, Text } from "../../../shared/ds";
import type { UiText } from "../../../shared/lib";

export const DetailLine = (props: {
  readonly label: UiText;
  readonly children: ReactElement;
}): ReactElement => (
  <Inline gap="space-2" align="center" wrap="wrap">
    <Text variant="caption" tone="ink-muted">
      {props.label}
    </Text>
    {props.children}
  </Inline>
);
