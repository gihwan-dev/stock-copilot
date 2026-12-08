import { SectionTarget, type SectionPosition } from "./SectionTarget";
import type { Action } from "./control-types";
import { Button } from "./Button";
import type { ReactElement } from "react";
import { useWidgetAppearance } from "./AppFrame";
import { useWidgetTitle } from "./WidgetFrame";
import type { ContextScopeData, UiText } from "../lib";
import { CardSurface, type CardLayout } from "./CardSurface";
import { Heading } from "./Heading";
import { Icon } from "./Icon";
import { ScrollArea as CardBody } from "./ScrollArea";
import { ScrollOwnerScope } from "./scroll-owner";

type Inset = "0" | "4" | "8" | "16";
type CardActivity = {
  readonly phase: "idle" | "fetching";
  readonly label: UiText;
};
type Props = {
  readonly position?: SectionPosition | undefined;
  readonly title?: UiText | undefined;
  readonly actions?: Action | undefined;
  readonly meta?: ReactElement | undefined;
  readonly activity?: CardActivity | undefined;
  readonly layout?: CardLayout;
  readonly context?: ContextScopeData | undefined;
  readonly children: ReactElement | readonly ReactElement[];
};

const bodyClasses = {
  "0": "flex flex-col gap-space-2",
  "4": "flex flex-col gap-space-2 p-space-1",
  "8": "flex flex-col gap-space-2 p-space-2",
  "16": "flex flex-col gap-space-2 p-space-4",
} as const;

const headerClasses = {
  "0": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height",
  "4": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height px-space-1 pt-space-1",
  "8": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height px-space-2 pt-space-2",
  "16": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height px-space-4 pt-space-4",
} as const;

const Body = (props: {
  readonly inset: Inset;
  readonly layout: CardLayout;
  readonly children: ReactElement | readonly ReactElement[];
}): ReactElement =>
  props.layout === "fill" ? (
    <ScrollOwnerScope owner="card">
      <CardBody direction="both">
        <div data-ui-card-body="" className={bodyClasses[props.inset]}>
          {props.children}
        </div>
      </CardBody>
    </ScrollOwnerScope>
  ) : (
    <ScrollOwnerScope owner="own">
      <CardBody direction="horizontal">
        <div data-ui-card-body="" className={bodyClasses[props.inset]}>
          {props.children}
        </div>
      </CardBody>
    </ScrollOwnerScope>
  );

const ActivityBadge = (props: {
  readonly activity: CardActivity | undefined;
}): ReactElement | null =>
  props.activity?.phase === "fetching" ? (
    <span
      role="status"
      aria-live="polite"
      className="inline-flex flex-none items-center gap-space-1 px-space-2 rounded-sm bg-primary-soft text-primary text-size-xs font-medium"
    >
      <Icon name="refresh-cw" size="icon-sm" />
      <span>{props.activity.label}</span>
    </span>
  ) : null;

const CardHeader = (props: {
  readonly inset: Inset;
  readonly meta?: ReactElement | undefined;
  readonly activity?: CardActivity | undefined;
  readonly title: UiText | undefined;
  readonly actions: Action | undefined;
}): ReactElement => (
  <header data-ui-card-header="" className={headerClasses[props.inset]}>
    {props.title === undefined ? null : (
      <div className="flex-1 scroll-flex">
        <Heading level={3}>{props.title}</Heading>
      </div>
    )}
    <ActivityBadge activity={props.activity} />
    {props.meta === undefined ? null : (
      <div className="max-w-full scroll-flex">{props.meta}</div>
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

const cardScope = (
  context: ContextScopeData | undefined,
  title: UiText | undefined,
): ContextScopeData | undefined =>
  context ??
  (title === undefined ? undefined : { label: title, scopeKind: "card" });

const hasWidgetHeader = (props: Props): "show" | "hide" =>
  props.title !== undefined ||
  props.meta !== undefined ||
  props.actions !== undefined ||
  props.activity?.phase === "fetching"
    ? "show"
    : "hide";

const WidgetCard = (props: Props): ReactElement => {
  const scope = cardScope(props.context, props.title);
  return (
    <SectionTarget position={props.position}>
      <section
        data-widget-card=""
        data-context-scope={
          scope === undefined ? undefined : (scope.scopeKind ?? "card")
        }
        data-context-label={scope?.label}
        data-context-summary={scope?.summary}
        className="flex flex-col flex-1 w-full max-w-full gap-space-1"
      >
        {hasWidgetHeader(props) === "show" ? (
          <CardHeader
            inset="0"
            title={props.title}
            meta={props.meta}
            activity={props.activity}
            actions={props.actions}
          />
        ) : null}
        <ScrollOwnerScope owner="card">
          <div
            data-widget-body=""
            className="flex flex-1 flex-col gap-space-2 w-full max-w-full"
          >
            {props.children}
          </div>
        </ScrollOwnerScope>
      </section>
    </SectionTarget>
  );
};

export const Card = (props: Props): ReactElement => {
  const widget = useWidgetTitle();
  const appearance = useWidgetAppearance();
  const layout = props.layout ?? "flow";
  if (widget !== undefined) {
    return (
      <WidgetCard
        title={props.title === widget ? undefined : props.title}
        actions={props.actions}
        meta={props.meta}
        activity={props.activity}
        position={props.position}
        context={props.context}
      >
        {props.children}
      </WidgetCard>
    );
  }
  const showHeader =
    props.title !== undefined ||
    props.actions !== undefined ||
    props.activity?.phase === "fetching";
  return (
    <SectionTarget position={props.position}>
      <CardSurface
        corner={appearance.radius}
        layout={layout}
        scope={cardScope(props.context, props.title)}
      >
        <>
          {showHeader ? (
            <CardHeader
              inset={appearance.padding}
              meta={props.meta}
              activity={props.activity}
              title={props.title}
              actions={props.actions}
            />
          ) : null}
          <Body inset={appearance.padding} layout={layout}>
            {props.children}
          </Body>
        </>
      </CardSurface>
    </SectionTarget>
  );
};
