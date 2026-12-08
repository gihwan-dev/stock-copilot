import { useState, type ReactElement } from "react";
import {
  Button,
  Card,
  Divider,
  Inline,
  Stack,
  Text,
  TextField,
} from "../../../shared/ds";
import {
  parseSecretText,
  type KeyCheck,
  type NewsSettings,
  type OptionalKey,
  type RouteState,
} from "../../../shared/ipc";
import { emptyInputValue, type InputValue } from "../../../shared/lib";
import { newsText } from "../messages";
import { connectionLine, requestNotice, useKeySaver } from "../model";
import { useNewsClient } from "./client";
import { ConnectionStatus, RequestFailure } from "./KeyStatus";
import { RouteLine } from "./RouteLine";

const KeyInput = (props: {
  readonly name: OptionalKey;
  readonly value: InputValue;
  readonly onChange: (value: InputValue) => void;
  readonly invalid: "valid" | "invalid";
  readonly disabled: "enabled" | "disabled";
}): ReactElement =>
  props.invalid === "invalid" ? (
    <TextField
      label={newsText(`news.key.${props.name}`, "ko")}
      type="secret"
      value={props.value}
      onChange={props.onChange}
      disabled={props.disabled}
      error={newsText("news.keyInvalid", "ko")}
    />
  ) : (
    <TextField
      label={newsText(`news.key.${props.name}`, "ko")}
      type="secret"
      value={props.value}
      onChange={props.onChange}
      disabled={props.disabled}
    />
  );

const KeyActions = (props: {
  readonly presence: "set" | "unset";
  readonly busy: "pending" | "settled";
  readonly onSave: () => void;
  readonly onCheck: () => void;
}): ReactElement => (
  <Inline gap="space-2">
    <Button
      variant="secondary"
      disabled={props.busy === "pending" ? "disabled" : "enabled"}
      onClick={props.onSave}
    >
      {newsText("news.save", "ko")}
    </Button>
    {props.presence === "set"
      ? [
          <Button
            key="recheck"
            variant="ghost"
            disabled={props.busy === "pending" ? "disabled" : "enabled"}
            onClick={props.onCheck}
          >
            {newsText("news.recheck", "ko")}
          </Button>,
        ]
      : []}
  </Inline>
);

const KeyRow = (props: {
  readonly name: OptionalKey;
  readonly presence: "set" | "unset";
  readonly check: KeyCheck | null | undefined;
  readonly route?: RouteState;
}): ReactElement => {
  const saver = useKeySaver(useNewsClient(), props.name);
  const [value, setValue] = useState<InputValue>(emptyInputValue);
  const [invalid, setInvalid] = useState<"valid" | "invalid">("valid");
  const submit = (): void => {
    const parsed = parseSecretText(value);
    setValue(emptyInputValue);
    if (parsed.kind === "err") {
      setInvalid("invalid");
      return;
    }
    setInvalid("valid");
    saver.save(parsed.value);
  };
  return (
    <Stack gap="space-2">
      <Text tone={props.presence === "set" ? "ink-muted" : "ink"}>
        {newsText(
          props.presence === "set" ? "news.keySet" : "news.keyUnset",
          "ko",
        )}
      </Text>
      {props.presence === "unset"
        ? [
            <Text key="benefit" variant="body-sm" tone="ink-muted">
              {newsText(`news.keyBenefit.${props.name}`, "ko")}
            </Text>,
          ]
        : []}
      {props.route === undefined
        ? []
        : [<RouteLine key="route" route="dart" state={props.route} />]}
      <KeyInput
        name={props.name}
        value={value}
        onChange={setValue}
        invalid={invalid}
        disabled={saver.state === "pending" ? "disabled" : "enabled"}
      />
      <ConnectionStatus
        line={connectionLine(props.presence, props.check, saver.state)}
      />
      <RequestFailure notice={requestNotice(saver.state, saver.action)} />
      <KeyActions
        presence={props.presence}
        busy={saver.state === "pending" ? "pending" : "settled"}
        onSave={submit}
        onCheck={(): void => {
          saver.check();
        }}
      />
    </Stack>
  );
};

export const KeysCard = (props: {
  readonly keys: NewsSettings["keys"];
  readonly routes: NewsSettings["routes"];
  readonly checks: NewsSettings["checks"];
}): ReactElement => (
  <Card title={newsText("news.keysTitle", "ko")}>
    <Stack gap="space-4">
      {props.routes === undefined ? (
        <KeyRow
          name="dart"
          presence={props.keys.dart}
          check={props.checks?.dart}
        />
      ) : (
        <KeyRow
          name="dart"
          presence={props.keys.dart}
          check={props.checks?.dart}
          route={props.routes.dart}
        />
      )}
      <Divider />
      <KeyRow
        name="fred"
        presence={props.keys.fred}
        check={props.checks?.fred}
      />
      <Divider />
      <KeyRow
        name="ecos"
        presence={props.keys.ecos}
        check={props.checks?.ecos}
      />
    </Stack>
  </Card>
);
