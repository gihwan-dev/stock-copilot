import type { ReactElement } from "react";
import type { EntityId, FreeText, UiText } from "../lib";
import { Group, Panel, Separator } from "react-resizable-panels";
import { PanelLayout } from "./AppShell";
import { DataText } from "./Numbers";
import { ScrollArea } from "./ScrollArea";
import { Icon } from "./Icon";

type Entry = {
  readonly id: EntityId;
  readonly title: FreeText | undefined;
  readonly fallback: UiText;
};

type Props = {
  readonly heading: UiText;
  readonly add: UiText;
  readonly entries: readonly Entry[];
  readonly selected: EntityId | undefined;
  readonly availability: "enabled" | "disabled";
  readonly select: (session: EntityId) => void;
  readonly create: () => void;
  readonly feedback: ReactElement | null;
  readonly children: ReactElement;
};

const Row = (props: {
  readonly state: "selected" | "idle";
  readonly entry: Entry;
  readonly select: Props["select"];
}): ReactElement => (
  <button
    type="button"
    aria-current={props.state === "selected" ? "page" : undefined}
    onClick={(): void => {
      props.select(props.entry.id);
    }}
    className={rowClasses[props.state]}
  >
    {props.entry.title === undefined ? (
      props.entry.fallback
    ) : (
      <DataText value={props.entry.title} variant="body-sm" />
    )}
  </button>
);

const rowClasses = {
  selected:
    "block w-full text-left status-sentence px-space-3 py-space-2 text-body-sm text-primary bg-primary-soft font-semibold scroll-outline-inset focus-visible:outline-solid focus-visible:outline-focus",
  idle: "block w-full text-left status-sentence px-space-3 py-space-2 text-body-sm text-ink hover:bg-surface-sunken scroll-outline-inset focus-visible:outline-solid focus-visible:outline-focus",
} as const;

const SessionList = (
  props: Pick<Props, "entries" | "selected" | "select">,
): ReactElement => (
  <ScrollArea direction="vertical">
    <ul className="flex flex-col">
      {props.entries.map((entry) => (
        <li key={entry.id} className="scroll-flex">
          <Row
            entry={entry}
            state={props.selected === entry.id ? "selected" : "idle"}
            select={props.select}
          />
        </li>
      ))}
    </ul>
  </ScrollArea>
);

const List = (props: { readonly tree: Props }): ReactElement => (
  <nav
    aria-label={props.tree.heading}
    className="flex flex-col flex-1 scroll-flex bg-surface"
  >
    <button
      type="button"
      onClick={(): void => {
        props.tree.create();
      }}
      disabled={props.tree.availability === "disabled"}
      className="flex flex-none items-center gap-space-2 w-full px-space-3 py-space-3 text-left text-body-sm font-semibold text-primary hover:bg-surface-sunken scroll-outline-inset focus-visible:outline-solid focus-visible:outline-focus disabled:opacity-disabled"
    >
      <Icon name="plus" size="icon-sm" />
      {props.tree.add}
    </button>
    <SessionList
      entries={props.tree.entries}
      selected={props.tree.selected}
      select={props.tree.select}
    />
    {props.tree.feedback === null ? null : (
      <div className="flex flex-col flex-none px-space-3 py-space-2">
        {props.tree.feedback}
      </div>
    )}
  </nav>
);

export const ConversationTree = (props: Props): ReactElement => {
  const list = <List tree={props} />;
  const content = (
    <div className="flex flex-col flex-1 scroll-flex">{props.children}</div>
  );
  return (
    <div className="@container flex flex-col flex-1 scroll-flex w-full">
      <PanelLayout
        fallback={
          <>
            {list}
            {content}
          </>
        }
      >
        <Group orientation="horizontal" className="flex flex-1 scroll-flex">
          <Panel
            defaultSize="30"
            minSize={144}
            maxSize="35"
            className="flex flex-col scroll-flex"
          >
            {list}
          </Panel>
          <Separator
            aria-label={props.heading}
            className="flex-none pl-gap-hairline bg-line hover:bg-primary focus-visible:bg-primary focus-visible:outline-solid focus-visible:outline-focus"
          />
          <Panel minSize="50" className="flex flex-col scroll-flex">
            {content}
          </Panel>
        </Group>
      </PanelLayout>
    </div>
  );
};
