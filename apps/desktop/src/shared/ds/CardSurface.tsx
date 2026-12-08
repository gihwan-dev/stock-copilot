import type { ReactElement } from "react";
import type { ContextScopeData } from "../lib";

type CardCorner = "0" | "4" | "8" | "12";
export type CardLayout = "flow" | "fill";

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

const RoundedSurface = (props: {
  readonly corner: "4" | "8" | "12";
  readonly layout: CardLayout;
  readonly scope: ContextScopeData | undefined;
  readonly children: ReactElement;
}): ReactElement => (
  <section
    data-ui-card=""
    data-context-scope={
      props.scope === undefined ? undefined : (props.scope.scopeKind ?? "card")
    }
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

export const CardSurface = (props: {
  readonly corner: CardCorner;
  readonly layout: CardLayout;
  readonly scope: ContextScopeData | undefined;
  readonly children: ReactElement;
}): ReactElement => {
  if (props.corner === "0")
    return (
      <section
        data-ui-card=""
        data-context-scope={
          props.scope === undefined
            ? undefined
            : (props.scope.scopeKind ?? "card")
        }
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
