import type { JournalView, ScreenState } from "../../../shared/ipc";
import { parseEntityId, type EntityId } from "../../../shared/lib";

const focusTarget = (target: EntityId | "composer"): readonly EntityId[] => {
  const parsed = parseEntityId(`journal-${target}`);
  return parsed.kind === "ok" ? [parsed.value] : [];
};

export const neighbours = (
  order: readonly EntityId[],
  entryId: EntityId,
): readonly EntityId[] => {
  const at = order.indexOf(entryId);
  const around = [
    ...order.slice(at + 1, at + 2),
    ...(at > 0 ? order.slice(at - 1, at) : []),
  ];
  return [...around.flatMap(focusTarget), ...focusTarget("composer")];
};

export const entryOrder = (
  view: ScreenState<JournalView>,
): readonly EntityId[] =>
  view.status === "ready"
    ? view.data.days.flatMap((day) => day.entries.map((entry) => entry.id))
    : [];
