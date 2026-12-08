import type { ReactElement } from "react";
import { ScrollArea } from "./ScrollArea";
import { ScrollOwnerScope } from "./scroll-owner";

export type CardInset = "0" | "4" | "8" | "16";
export type CardLayout = "flow" | "fill";

const bodyClasses = {
  "0": "flex flex-col gap-space-2",
  "4": "flex flex-col gap-space-2 p-space-1",
  "8": "flex flex-col gap-space-2 p-space-2",
  "16": "flex flex-col gap-space-2 p-space-4",
} as const;

export const CardBody = (props: {
  readonly inset: CardInset;
  readonly layout: CardLayout;
  readonly children: ReactElement | readonly ReactElement[];
}): ReactElement =>
  props.layout === "fill" ? (
    <ScrollOwnerScope owner="card">
      <ScrollArea direction="both">
        <div data-ui-card-body="" className={bodyClasses[props.inset]}>
          {props.children}
        </div>
      </ScrollArea>
    </ScrollOwnerScope>
  ) : (
    <ScrollOwnerScope owner="own">
      <ScrollArea direction="horizontal">
        <div data-ui-card-body="" className={bodyClasses[props.inset]}>
          {props.children}
        </div>
      </ScrollArea>
    </ScrollOwnerScope>
  );
