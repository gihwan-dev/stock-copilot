import {
  Actions,
  DockLocation,
  Model,
  Orientation,
  RowNode,
  TabNode,
  TabSetNode,
  type Action,
  type Node,
} from "flexlayout-react";

const groupsIn = (node: Readonly<Node>): readonly TabSetNode[] => {
  if (node instanceof TabSetNode) return [node];
  return node instanceof RowNode ? node.getChildren().flatMap(groupsIn) : [];
};

const frameGroups = (
  model: Readonly<Model>,
  node: Readonly<Node>,
): readonly TabSetNode[] => {
  const root = model.getRootRow(node.getLayoutId());
  return node.getLayoutId() === Model.MAIN_LAYOUT_ID || root === undefined
    ? []
    : groupsIn(root);
};

const tabsIn = (node: Readonly<Node>): readonly TabNode[] =>
  node instanceof TabNode ? [node] : node.getChildren().flatMap(tabsIn);

const pinned = (group: Readonly<TabSetNode>): "pinned" | "free" =>
  tabsIn(group).some((tab) => tab.isPinned()) ? "pinned" : "free";

export const frameLead = (
  model: Readonly<Model>,
  node: Readonly<Node>,
): readonly TabSetNode[] => {
  const groups = frameGroups(model, node);
  const [lead] = groups;
  if (lead === undefined) return [];
  return groups.length === 1 ||
    groups.every((group) => pinned(group) === "free")
    ? [lead]
    : [];
};

export const frameProxy = (
  model: Readonly<Model> | undefined,
  group: Readonly<TabSetNode> | undefined,
): Readonly<TabSetNode> | undefined =>
  model !== undefined &&
  group !== undefined &&
  frameGroups(model, group).length > 1
    ? group
    : undefined;

export const dropsIntoItself = (
  model: Readonly<Model>,
  proxy: Readonly<TabSetNode> | undefined,
  dragNode: Readonly<Node>,
): "self" | "other" =>
  proxy === dragNode ||
  (dragNode instanceof TabSetNode && frameGroups(model, dragNode).length === 1)
    ? "self"
    : "other";

export const frameFollow = (
  model: Readonly<Model>,
  lead: Readonly<TabSetNode>,
): (() => Action | undefined) => {
  const layoutId = lead.getLayoutId();
  const carried = [...lead.getChildren()];
  const rest = frameGroups(model, lead)
    .filter((group) => group !== lead)
    .flatMap((group) => group.getChildren());
  const beside =
    lead.getParent()?.getOrientation() === Orientation.VERT
      ? DockLocation.BOTTOM
      : DockLocation.RIGHT;
  return (): Action | undefined => {
    const last = carried.at(-1);
    const home = last?.getParent();
    if (!(home instanceof TabSetNode) || home.getLayoutId() === layoutId)
      return undefined;
    if (home === lead)
      return Actions.dockFloatToLayout(layoutId, lead.getId(), beside, -1);
    const after = home.getChildren().findIndex((child) => child === last);
    return Actions.group(
      rest.map((child, order) =>
        Actions.moveNode(
          child.getId(),
          home.getId(),
          DockLocation.CENTER,
          after + 1 + order,
          false,
        ),
      ),
    );
  };
};
