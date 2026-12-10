import type { ReactElement } from "react";
import type { DockPanel, DockWidgetSlot, UiText } from "../lib";
import { DockWidgetControls, DockWorkspace } from "./docking";
import { Button } from "./Button";
import type { Action } from "./control-types";
import { ChatBody } from "./ShellFloat";
import { Heading } from "./Heading";
import { Icon } from "./Icon";
import type { LayoutChildren } from "./layout-children";
import { Popover } from "./Popover";

type HeaderOverlayIcon = "plug" | "refresh-cw" | "clock" | "circle-alert";

type HeaderOverlay = {
  readonly label: UiText;
  readonly icon?: HeaderOverlayIcon | undefined;
  readonly trigger: ReactElement;
  readonly content: ReactElement;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
};

type Props = {
  readonly layout?: "scroll" | "fill" | "workspace";
  readonly title: UiText;
  readonly conversation?: {
    readonly messages: ReactElement;
    readonly composer: ReactElement | null;
  };
  readonly headerOverlay?: HeaderOverlay | undefined;
  readonly actions?: Action | undefined;
  readonly navigation?: ReactElement;
  readonly widgets?: Readonly<Record<DockPanel, DockWidgetSlot>>;
  readonly children?: LayoutChildren["children"] | undefined;
};

const rootClasses = {
  workspace: "@container flex flex-col flex-1 w-full max-w-full scroll-flex",
  scroll: "@container flex flex-col w-full max-w-full scroll-flex",
  fill: "@container flex flex-col flex-1 w-full max-w-full scroll-flex",
} as const;

const bodyClasses = {
  workspace: "flex flex-1 flex-col w-full max-w-full scroll-flex",
  scroll:
    "flex flex-col items-center w-full max-w-full scroll-flex p-space-3 @content-medium:p-space-6",
  fill: "flex flex-col items-center flex-1 w-full max-w-full scroll-flex p-space-3 @content-medium:p-space-6",
} as const;

const innerClasses = {
  workspace: "flex flex-1 flex-col w-full max-w-full scroll-flex",
  scroll: "flex flex-col gap-space-6 w-full max-w-content-max scroll-flex",
  fill: "flex flex-col flex-1 gap-space-4 w-full max-w-content-max scroll-flex",
} as const;

const headerClasses = {
  page: "anchor-page-header flex flex-wrap items-center gap-space-2 px-space-3 @content-medium:px-space-6 py-space-1 min-h-toolbar-height border-b-hairline border-solid border-line bg-surface w-full max-w-full scroll-flex",
  conversation:
    "anchor-page-header flex flex-wrap items-center gap-space-2 px-space-4 py-space-1 min-h-toolbar-height border-b-hairline border-solid border-line bg-surface w-full max-w-full scroll-flex",
} as const;

const ConversationBody = (props: {
  readonly conversation: NonNullable<Props["conversation"]>;
  readonly widgets: Props["widgets"];
  readonly children: Props["children"];
}): ReactElement => (
  <div className="flex flex-col flex-1 w-full max-w-full scroll-flex">
    {props.children === undefined ? null : (
      <div className="flex flex-col gap-space-1 px-space-4 py-space-2 border-b-hairline border-solid border-line">
        {props.children}
      </div>
    )}
    {props.widgets === undefined ? null : (
      <DockWorkspace sections={props.widgets} />
    )}
    <ChatBody
      chat={props.conversation.messages}
      composer={props.conversation.composer}
    />
  </div>
);

const PageHeader = (props: {
  readonly kind: "page" | "conversation";
  readonly title: UiText;
  readonly layout: "scroll" | "fill" | "workspace";
  readonly headerOverlay: HeaderOverlay | undefined;
  readonly navigation: ReactElement | undefined;
  readonly actions: Action | undefined;
}): ReactElement => (
  <header className={headerClasses[props.kind]}>
    <div className="flex-1 wrap-slot scroll-flex py-gap-hairline">
      <Heading level={1}>{props.title}</Heading>
    </div>
    {props.headerOverlay === undefined ? null : (
      <Popover
        label={props.headerOverlay.label}
        trigger={
          <button
            type="button"
            className="inline-flex flex-none items-center justify-center gap-space-1 px-space-2 py-space-1 rounded-sm border-hairline border-solid border-line-strong bg-surface text-label text-ink cursor-pointer hover:bg-surface-sunken focus-visible:outline-focus"
          >
            {props.headerOverlay.icon === undefined ? null : (
              <Icon name={props.headerOverlay.icon} size="icon-sm" />
            )}
            {props.headerOverlay.trigger}
            {props.headerOverlay.icon === undefined ? null : (
              <Icon name="chevron-down" size="icon-sm" />
            )}
          </button>
        }
        visibility={props.headerOverlay.visibility}
        onChange={props.headerOverlay.onChange}
      >
        {props.headerOverlay.content}
      </Popover>
    )}
    {props.layout === "workspace" ? <DockWidgetControls /> : null}
    {props.navigation === undefined ? null : (
      <div className="max-w-full scroll-flex">{props.navigation}</div>
    )}
    {props.actions === undefined ? null : (
      <Button
        size="control-height-sm"
        onClick={props.actions.onPress}
        disabled={props.actions.disabled ?? "enabled"}
      >
        {props.actions.label}
      </Button>
    )}
  </header>
);

export const Page = (props: Props): ReactElement => {
  const layout = props.layout ?? "scroll";
  return (
    <div
      data-context-page={
        props.conversation === undefined ? props.title : undefined
      }
      className={rootClasses[layout]}
    >
      <PageHeader
        kind={props.conversation === undefined ? "page" : "conversation"}
        title={props.title}
        layout={layout}
        headerOverlay={props.headerOverlay}
        navigation={props.navigation}
        actions={props.actions}
      />
      {props.conversation === undefined ? (
        <div className={bodyClasses[layout]}>
          <div className={innerClasses[layout]}>
            {props.children}
            {props.widgets !== undefined ? (
              <DockWorkspace sections={props.widgets} />
            ) : null}
          </div>
        </div>
      ) : (
        <ConversationBody
          conversation={props.conversation}
          widgets={props.widgets}
        >
          {props.children}
        </ConversationBody>
      )}
    </div>
  );
};
