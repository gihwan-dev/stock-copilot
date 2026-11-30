import {
  createContext,
  use,
  useMemo,
  useState,
  type DragEvent,
  type RefObject,
} from "react";
import {
  Actions,
  DockLocation,
  Model,
  TabSetNode,
  type Action,
  type ILayoutApi,
  type ILayoutProps,
  type Node,
} from "flexlayout-react";
import { dockSelector, type DockSelector } from "./brand";
import { defaultDock } from "./dock";
import { widgetLayout, type DockSnapshot } from "./widget-layout";
import { dockPanels, type DockPanel, type DockProfile } from "./dock-panels";

export type DockSources = {
  readonly profile: DockProfile;
  readonly initial: DockSnapshot | undefined;
  readonly mode: "resizable" | "static";
  readonly onFocusTab: (panel?: DockPanel) => void;
  readonly persist: (
    profile: DockProfile,
    model: Extract<DockSnapshot, { version: 2 }>,
  ) => void;
};
type LayoutRef = Readonly<RefObject<ILayoutApi | null>>;
type Dispatch = (model: Readonly<Model>, action: Readonly<Action>) => void;
type DockDragEvent = Readonly<DragEvent<HTMLElement>>;
type DragContext = {
  readonly model: Model | undefined;
  readonly layoutHandle: LayoutRef;
};
type DockPlatform = {
  readonly menu: NonNullable<ILayoutProps["onContextMenu"]>;
  readonly dispatch: Dispatch;
  readonly floatDrag: (context: DragContext, event: DockDragEvent) => void;
};
export type FloatDrag = DockPlatform["floatDrag"];
type Preferences = DockSources & {
  readonly model: Model | undefined;
  readonly menu: NonNullable<ILayoutProps["onContextMenu"]>;
  readonly layoutHandle: LayoutRef;
  readonly floatDrag: (event: DockDragEvent) => void;
  readonly save: () => void;
  readonly reset: () => void;
  readonly show: (panel: DockPanel) => void;
  readonly close: (panel: DockPanel) => void;
};
const PreferencesContext = createContext<Preferences | undefined>(undefined);
export const dockPreferencesScope = {
  Context: PreferencesContext,
  useSession: (): Preferences | undefined => use(PreferencesContext),
} as const;

type FloatGroup = { readonly path: DockSelector; readonly group: TabSetNode };
const soleGroup = (
  model: Readonly<Model>,
  node: Readonly<Node>,
): readonly FloatGroup[] => {
  const groups = model.getRootRow(node.getLayoutId())?.getChildren() ?? [];
  const [group] = groups;
  return groups.length === 1 && group instanceof TabSetNode
    ? [{ path: dockSelector(node.getPath()), group }]
    : [];
};
const floatGroups = (model: Readonly<Model>): readonly FloatGroup[] =>
  dockPanels.flatMap((panel) => {
    const node = model.getNodeById(panel);
    return node === undefined || node.getLayoutId() === Model.MAIN_LAYOUT_ID
      ? []
      : soleGroup(model, node);
  });

export const floatGroup = (
  model: Readonly<Model> | undefined,
  find: (
    selector: DockSelector,
  ) => ReturnType<ParentNode["querySelector"]> | undefined,
): TabSetNode | undefined =>
  model === undefined
    ? undefined
    : floatGroups(model).find(({ path }) => (find(path) ?? null) !== null)
        ?.group;

const bindContext =
  <Context, Event>(
    run: (context: Context, event: Event) => void,
    context: Context,
  ): ((event: Event) => void) =>
  (event: Event): void => {
    run(context, event);
  };

const dockCommands = (
  model: Model | undefined,
  dispatch: Dispatch,
  onFocusTab: DockSources["onFocusTab"],
): Pick<Preferences, "show" | "close"> => ({
  show(panel): void {
    if (model === undefined) return;
    if (model.getNodeById(panel) === undefined) {
      const target =
        model.getActiveTabset() ?? model.getFirstTabSet() ?? model.getRootRow();
      if (target !== undefined)
        dispatch(
          model,
          Actions.addTab(
            { type: "tab", id: panel, component: panel, name: panel },
            target.getId(),
            DockLocation.CENTER,
            -1,
            true,
          ),
        );
    } else dispatch(model, Actions.selectTab(panel));
    onFocusTab(panel);
  },
  close(panel): void {
    if (model !== undefined) dispatch(model, Actions.deleteTab(panel));
  },
});

export function useDockPreferences(
  options: DockSources,
  platform: DockPlatform,
): Preferences {
  const { profile, mode, initial, persist, onFocusTab } = options;
  const [edit, setEdit] = useState<DockSnapshot>();
  const [layoutHandle] = useState<LayoutRef>(() => ({ current: null }));
  const snapshot = edit ?? initial;
  const model = useMemo(
    () =>
      snapshot === undefined
        ? undefined
        : Model.fromJson(widgetLayout(snapshot)),
    [snapshot],
  );
  return {
    ...options,
    ...dockCommands(model, platform.dispatch, onFocusTab),
    model,
    menu: platform.menu,
    layoutHandle,
    floatDrag: bindContext(platform.floatDrag, { model, layoutHandle }),
    save(): void {
      if (model === undefined) return;
      const next = { version: 2, layout: model.toJson() } as const;
      persist(profile, next);
      if (mode === "static") setEdit(next);
    },
    reset(): void {
      const defaults = {
        version: 2,
        layout: Model.fromJson(widgetLayout(defaultDock(profile))).toJson(),
      } as const;
      setEdit(defaults);
      persist(profile, defaults);
      onFocusTab(dockPanels[0]);
    },
  };
}
export const useRevealDockWidget = (): ((panel: DockPanel) => void) => {
  const session = dockPreferencesScope.useSession();
  return (panel): void => {
    if (session !== undefined) session.show(panel);
  };
};
