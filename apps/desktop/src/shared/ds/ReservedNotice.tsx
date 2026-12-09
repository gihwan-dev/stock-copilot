import type { ReactElement } from "react";
import type { UiText } from "../lib";
import { Toolbar } from "./Toolbar";
import { Text } from "./Text";

export const ReservedNotice = (props: {
  readonly message: UiText | undefined;
  readonly tone: "ink" | "alert";
}): ReactElement => (
  <Toolbar>
    {props.message === undefined ? (
      []
    ) : (
      <Text variant="body-sm" live="polite" tone={props.tone}>
        {props.message}
      </Text>
    )}
  </Toolbar>
);
