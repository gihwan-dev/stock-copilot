import { SectionTarget, type SectionPosition } from "./SectionTarget";
import type { Action } from "./control-types";
import { Button } from "./Button";
import type { ReactElement } from "react";
import { useWidgetAppearance } from "./AppFrame";
import {
  useCardMetaPlace,
  useWidgetContext,
  type CardActivity,
} from "./WidgetFrame";
import type { ContextScopeData, UiText } from "../lib";
import { CardBody, type CardInset, type CardLayout } from "./CardBody";
import { Heading } from "./Heading";
import { Icon } from "./Icon";
import { ScrollOwnerScope } from "./scroll-owner";

type Corner = "0" | "4" | "8" | "12";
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
const headerClasses = {
  "0": "flex flex-none flex-wrap items-center gap-space-2",
  "4": "flex flex-none flex-wrap items-center gap-space-2 px-space-1 pt-space-1",
  "8": "flex flex-none flex-wrap items-center gap-space-2 px-space-2 pt-space-2",
  "16": "flex flex-none flex-wrap items-center gap-space-2 px-space-4 pt-space-4",
} as const;
const liveHeaderClasses = {
  "0": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height",
  "4": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height px-space-1 pt-space-1",
  "8": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height px-space-2 pt-space-2",
  "16": "flex flex-none flex-wrap items-center gap-space-2 min-h-toolbar-height px-space-4 pt-space-4",
} as const;
const flowClasses = {
  "4": "flex flex-col bg-surface border-solid border-line border-hairline max-w-full scroll-flex rounded-sm",
  "8": "flex flex-col bg-surface border-solid border-line border-hairline max-w-full scroll-flex rounded-md",
  "12": "flex flex-col bg-surface border-solid border-line border-hairline max-w-full scroll-flex rounded-lg",
} as const;
const fillClasses = {
  "4": "flex flex-col bg-surface border-solid border-line border-hairline h-full max-w-full scroll-flex rounded-sm",
  "8": "flex flex-col bg-surface border-solid border-line border-hairline h-full max-w-full scroll-flex rounded-md",
  "12": "flex flex-col bg-surface border-solid border-line border-hairline h-full max-w-full scroll-flex rounded-lg",
} as const;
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
  readonly inset: CardInset;
  readonly meta?: ReactElement | undefined;
  readonly activity?: CardActivity | undefined;
  readonly title: UiText | undefined;
  readonly actions: Action | undefined;
}): ReactElement => {
  const hasLiveSlot = props.meta !== undefined || props.activity !== undefined;
  return (
    <header
      data-ui-card-header=""
      className={
        hasLiveSlot
          ? liveHeaderClasses[props.inset]
          : headerClasses[props.inset]
      }
    >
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
};
const cardScope = (
  context: ContextScopeData | undefined,
  title: UiText | undefined,
): ContextScopeData | undefined =>
  context ??
  (title === undefined ? undefined : { label: title, scopeKind: "card" });
const scopeKind = (
  scope: ContextScopeData | undefined,
): ContextScopeData["scopeKind"] =>
  scope === undefined ? undefined : (scope.scopeKind ?? "card");
const hasCardHeader = (props: Props): "show" | "hide" =>
  props.title !== undefined ||
  props.meta !== undefined ||
  props.actions !== undefined ||
  props.activity !== undefined
    ? "show"
    : "hide";
const heightOnly = (a: CardActivity | undefined): CardActivity | undefined =>
  a === undefined ? undefined : { ...a, phase: "idle" };
const WidgetCard = (input: Props): ReactElement => {
  const props =
    useCardMetaPlace(input.title) === "frame"
      ? { ...input, meta: undefined, activity: undefined }
      : input;
  const scope = cardScope(props.context, props.title);
  return (
    <SectionTarget position={props.position}>
      <section
        data-widget-card=""
        data-context-scope={scopeKind(scope)}
        data-context-label={scope?.label}
        data-context-summary={scope?.summary}
        className="flex flex-none flex-col w-full max-w-full gap-space-1"
      >
        {hasCardHeader(props) === "show" ? (
          <CardHeader
            inset="0"
            title={props.title}
            meta={props.meta}
            activity={heightOnly(props.activity)}
            actions={props.actions}
          />
        ) : null}
        <ScrollOwnerScope owner="card">
          <div
            data-widget-body=""
            className="flex flex-none flex-col gap-space-2 w-full max-w-full"
          >
            {props.children}
          </div>
        </ScrollOwnerScope>
      </section>
    </SectionTarget>
  );
};
const RoundedSurface = (props: {
  readonly corner: "4" | "8" | "12";
  readonly layout: CardLayout;
  readonly scope: ContextScopeData | undefined;
  readonly children: ReactElement;
}): ReactElement => (
  <section
    data-ui-card=""
    data-context-scope={scopeKind(props.scope)}
    data-context-label={props.scope?.label}
    data-context-summary={props.scope?.summary}
    className={
      props.layout === "fill"
        ? fillClasses[props.corner]
        : flowClasses[props.corner]
    }
  >
    {props.children}
  </section>
);
const CardSurface = (props: {
  readonly corner: Corner;
  readonly layout: CardLayout;
  readonly scope: ContextScopeData | undefined;
  readonly children: ReactElement;
}): ReactElement => {
  if (props.corner === "0")
    return (
      <section
        data-ui-card=""
        data-context-scope={scopeKind(props.scope)}
        data-context-label={props.scope?.label}
        data-context-summary={props.scope?.summary}
        className={
          props.layout === "fill"
            ? "bg-surface border-hairline border-line border-solid flex flex-col h-full max-w-full scroll-flex"
            : "bg-surface border-hairline border-line border-solid flex flex-col max-w-full scroll-flex"
        }
      >
        {props.children}
      </section>
    );
  return (
    <RoundedSurface
      corner={props.corner}
      layout={props.layout}
      scope={props.scope}
    >
      {props.children}
    </RoundedSurface>
  );
};
export const Card = (input: Props): ReactElement => {
  const widget = useWidgetContext();
  const props =
    widget?.presentation === "static"
      ? { ...input, activity: heightOnly(input.activity) }
      : input;
  const appearance = useWidgetAppearance();
  const layout = props.layout ?? "flow";
  if (widget?.presentation === "tab")
    return (
      <WidgetCard
        title={props.title === widget.title ? undefined : props.title}
        actions={props.actions}
        meta={props.meta}
        activity={props.activity}
        position={props.position}
        context={props.context}
      >
        {props.children}
      </WidgetCard>
    );
  return (
    <SectionTarget position={props.position}>
      <CardSurface
        corner={appearance.radius}
        layout={layout}
        scope={cardScope(props.context, props.title)}
      >
        <>
          {hasCardHeader(props) === "show" ? (
            <CardHeader
              inset={appearance.padding}
              meta={props.meta}
              activity={props.activity}
              title={props.title}
              actions={props.actions}
            />
          ) : null}
          <CardBody inset={appearance.padding} layout={layout}>
            {props.children}
          </CardBody>
        </>
      </CardSurface>
    </SectionTarget>
  );
};
