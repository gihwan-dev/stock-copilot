import type { ReactElement } from "react";
import { Stack } from "../../../shared/ds";
import type { ContextScopeKind, FreeText, UiText } from "../../../shared/lib";

type ContextScopeGap = "space-1" | "space-2" | "space-3" | "space-4";

export const ContextScope = (props: {
  readonly label: FreeText | UiText;
  readonly summary?: FreeText | UiText | undefined;
  readonly kind?: ContextScopeKind | undefined;
  readonly gap?: ContextScopeGap | undefined;
  readonly children: ReactElement | readonly ReactElement[];
}): ReactElement => (
  <Stack
    gap={props.gap ?? "space-2"}
    context={{
      label: props.label,
      summary: props.summary,
      scopeKind: props.kind ?? "frame",
    }}
  >
    {props.children}
  </Stack>
);
