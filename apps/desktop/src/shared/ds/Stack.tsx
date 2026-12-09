import { SectionTarget, type SectionPosition } from "./SectionTarget";
import type { ReactElement } from "react";
import type { ContextScopeData } from "../lib";
import { LayoutItems, type LayoutChildren } from "./layout-children";
import type { SpacingToken } from "./tokens";

type GapKey =
  | "space-1"
  | "space-2"
  | "space-3"
  | "space-4"
  | "space-5"
  | "space-6"
  | "space-7"
  | "space-8"
  | "space-9"
  | "space-10"
  | "space-11"
  | "space-12";

type Props = LayoutChildren & {
  readonly position?: SectionPosition;
  readonly gap?: SpacingToken;
  readonly emphasis?: "plain" | "spotlight";
  readonly live?: "polite";
  readonly context?: ContextScopeData | undefined;
};

const stackClasses = {
  "space-1":
    "flex flex-none flex-col gap-space-1 w-full max-w-full scroll-flex",
  "space-2":
    "flex flex-none flex-col gap-space-2 w-full max-w-full scroll-flex",
  "space-3":
    "flex flex-none flex-col gap-space-3 w-full max-w-full scroll-flex",
  "space-4":
    "flex flex-none flex-col gap-space-4 w-full max-w-full scroll-flex",
  "space-5":
    "flex flex-none flex-col gap-space-5 w-full max-w-full scroll-flex",
  "space-6":
    "flex flex-none flex-col gap-space-6 w-full max-w-full scroll-flex",
  "space-7":
    "flex flex-none flex-col gap-space-7 w-full max-w-full scroll-flex",
  "space-8":
    "flex flex-none flex-col gap-space-8 w-full max-w-full scroll-flex",
  "space-9":
    "flex flex-none flex-col gap-space-9 w-full max-w-full scroll-flex",
  "space-10":
    "flex flex-none flex-col gap-space-10 w-full max-w-full scroll-flex",
  "space-11":
    "flex flex-none flex-col gap-space-11 w-full max-w-full scroll-flex",
  "space-12":
    "flex flex-none flex-col gap-space-12 w-full max-w-full scroll-flex",
} as const;

const StackBox = (
  props: LayoutChildren & {
    readonly track: GapKey;
    readonly live: "polite" | "off";
    readonly context?: ContextScopeData | undefined;
  },
): ReactElement => {
  const scope =
    props.context === undefined
      ? undefined
      : (props.context.scopeKind ?? "item");
  return props.live === "polite" ? (
    <div
      role="status"
      aria-live="polite"
      data-context-scope={scope}
      data-context-label={props.context?.label}
      data-context-summary={props.context?.summary}
      className={stackClasses[props.track]}
    >
      <LayoutItems mode="block">{props.children}</LayoutItems>
    </div>
  ) : (
    <div
      data-context-scope={scope}
      data-context-label={props.context?.label}
      data-context-summary={props.context?.summary}
      className={stackClasses[props.track]}
    >
      <LayoutItems mode="block">{props.children}</LayoutItems>
    </div>
  );
};

const Spotlight = (props: {
  readonly emphasis: Props["emphasis"];
  readonly children: ReactElement;
}): ReactElement =>
  props.emphasis === "spotlight" ? (
    <div
      data-spotlight=""
      className="rounded-md outline-solid outline-focus outline-primary outline-offset-focus"
    >
      {props.children}
    </div>
  ) : (
    props.children
  );

export const Stack = (props: Props): ReactElement => (
  <SectionTarget position={props.position}>
    <Spotlight emphasis={props.emphasis}>
      <StackBox
        track={props.gap ?? "space-4"}
        live={props.live ?? "off"}
        context={props.context}
      >
        {props.children}
      </StackBox>
    </Spotlight>
  </SectionTarget>
);
