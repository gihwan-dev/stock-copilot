import type { PanelState } from "../shared/ds";

export const settledChoice = (
  chosen: PanelState | undefined,
  route: "chat-route" | "elsewhere",
): PanelState | undefined =>
  chosen ?? (route === "chat-route" ? "open" : undefined);
