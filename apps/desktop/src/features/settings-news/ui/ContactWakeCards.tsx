import { useState, type ReactElement } from "react";
import {
  Button,
  Card,
  Select,
  Stack,
  Text,
  TextField,
} from "../../../shared/ds";
import {
  parseContact,
  type ContactText,
  type RouteState,
  type StoredContactText,
  type WakeCriteria,
} from "../../../shared/ipc";
import {
  emptyInputValue,
  parseInputValue,
  type InputValue,
} from "../../../shared/lib";
import { newsText } from "../messages";
import { RouteLine } from "./RouteLine";
import type { NewsChange } from "../model";
import {
  countChoices,
  inputOf,
  moveChoices,
  pickCount,
  pickMove,
} from "./choices";

type Save = (change: NewsChange) => void;

type StoredContact = StoredContactText | null;

const asInput = (contact: StoredContact | ContactText): InputValue => {
  if (contact === null) return emptyInputValue;
  const value = parseInputValue(contact);
  return value.kind === "ok" ? value.value : emptyInputValue;
};

const ContactField = (props: {
  readonly value: InputValue;
  readonly onChange: (value: InputValue) => void;
  readonly invalid: "valid" | "invalid";
}): ReactElement =>
  props.invalid === "invalid" ? (
    <TextField
      label={newsText("news.secLabel", "ko")}
      value={props.value}
      onChange={props.onChange}
      error={newsText("news.secInvalid", "ko")}
    />
  ) : (
    <TextField
      label={newsText("news.secLabel", "ko")}
      value={props.value}
      onChange={props.onChange}
      hint={newsText("news.secHint", "ko")}
    />
  );

type ContactDraft =
  | { readonly kind: "synced" }
  | { readonly kind: "submitted"; readonly value: InputValue }
  | {
      readonly kind: "editing";
      readonly value: InputValue;
      readonly invalid: "valid" | "invalid";
    };

type ContactState = {
  readonly seen: StoredContact;
  readonly draft: ContactDraft;
};

const followContact = (
  state: ContactState,
  contact: StoredContact,
): ContactState => ({
  seen: contact,
  draft: state.draft.kind === "editing" ? state.draft : { kind: "synced" },
});

const editDraft = (state: ContactState, value: InputValue): ContactState =>
  value === asInput(state.seen)
    ? { seen: state.seen, draft: { kind: "synced" } }
    : {
        seen: state.seen,
        draft: {
          kind: "editing",
          value,
          invalid:
            state.draft.kind === "editing" ? state.draft.invalid : "valid",
        },
      };

type Submission = {
  readonly draft: ContactDraft;
  readonly change: NewsChange | undefined;
};

const submitDraft = (value: InputValue): Submission => {
  if (value.trim() === "")
    return {
      draft: { kind: "submitted", value: emptyInputValue },
      change: { kind: "contact", contact: null },
    };
  const parsed = parseContact(value);
  if (parsed.kind === "err")
    return {
      draft: { kind: "editing", value, invalid: "invalid" },
      change: undefined,
    };
  return {
    draft: { kind: "submitted", value: asInput(parsed.value) },
    change: { kind: "contact", contact: parsed.value },
  };
};

type ContactEditor = {
  readonly value: InputValue;
  readonly invalid: "valid" | "invalid";
  readonly edit: (value: InputValue) => void;
  readonly submit: () => NewsChange | undefined;
};

const useContactEditor = (contact: StoredContact): ContactEditor => {
  const [state, setState] = useState<ContactState>(() => ({
    seen: contact,
    draft: { kind: "synced" },
  }));
  const current =
    state.seen === contact ? state : followContact(state, contact);
  if (current !== state) setState(current);
  const value =
    current.draft.kind === "synced" ? asInput(contact) : current.draft.value;
  return {
    value,
    invalid: current.draft.kind === "editing" ? current.draft.invalid : "valid",
    edit: (next): void => {
      setState((before) => editDraft(before, next));
    },
    submit: (): NewsChange | undefined => {
      const submission = submitDraft(value);
      setState({ seen: current.seen, draft: submission.draft });
      return submission.change;
    },
  };
};

export const ContactCard = (props: {
  readonly contact: StoredContact;
  readonly route: RouteState | undefined;
  readonly save: Save;
}): ReactElement => {
  const editor = useContactEditor(props.contact);
  const submit = (): void => {
    const change = editor.submit();
    if (change !== undefined) props.save(change);
  };
  return (
    <Card title={newsText("news.secTitle", "ko")}>
      <Stack gap="space-3">
        {props.route === undefined
          ? []
          : [<RouteLine key="route" route="sec" state={props.route} />]}
        <ContactField
          value={editor.value}
          onChange={editor.edit}
          invalid={editor.invalid}
        />
        <Button variant="secondary" onClick={submit}>
          {newsText("news.save", "ko")}
        </Button>
      </Stack>
    </Card>
  );
};

export const WakeCard = (props: {
  readonly wake: WakeCriteria;
  readonly save: Save;
}): ReactElement | null => {
  const move = inputOf(props.wake.daily_move_percent);
  const count = inputOf(props.wake.news_per_hour);
  if (move === undefined || count === undefined) return null;
  return (
    <Card title={newsText("news.wakeTitle", "ko")}>
      <Stack gap="space-3">
        <Text>{newsText("news.wakeDisclosure", "ko")}</Text>
        <Select
          label={newsText("news.wakeMove", "ko")}
          options={moveChoices}
          value={move}
          onChange={(value): void => {
            const picked = pickMove(value);
            if (picked !== undefined)
              props.save({
                kind: "wake",
                wake: { ...props.wake, daily_move_percent: picked },
              });
          }}
        />
        <Select
          label={newsText("news.wakeNews", "ko")}
          options={countChoices}
          value={count}
          onChange={(value): void => {
            const picked = pickCount(value);
            if (picked !== undefined)
              props.save({
                kind: "wake",
                wake: { ...props.wake, news_per_hour: picked },
              });
          }}
        />
      </Stack>
    </Card>
  );
};
