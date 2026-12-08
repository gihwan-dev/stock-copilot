import { Popover as BasePopover } from "@base-ui/react/popover";
import type { ReactElement } from "react";
import type { UiText } from "../lib";
import { ScrollArea } from "./ScrollArea";

export function Popover(props: {
  readonly label: UiText;
  readonly trigger: ReactElement;
  readonly children: ReactElement;
  readonly visibility: "open" | "closed";
  readonly onChange: (value: "open" | "closed") => void;
}): ReactElement {
  return (
    <BasePopover.Root
      open={props.visibility === "open"}
      onOpenChange={(open): void => {
        props.onChange(open ? "open" : "closed");
      }}
    >
      <BasePopover.Trigger render={props.trigger} />
      <BasePopover.Portal>
        <BasePopover.Positioner
          side="bottom"
          align="end"
          className="z-popover max-w-full max-h-full"
        >
          <BasePopover.Popup
            aria-label={props.label}
            className="flex flex-col max-w-full max-h-full p-space-3 bg-surface-raised rounded-md shadow-popover text-body-sm text-ink scroll-flex"
          >
            <ScrollArea direction="both">{props.children}</ScrollArea>
          </BasePopover.Popup>
        </BasePopover.Positioner>
      </BasePopover.Portal>
    </BasePopover.Root>
  );
}
