import {
  createContext,
  use,
  useMemo,
  useState,
  type DragEvent as ReactDragEvent,
  type RefObject,
} from "react";
import {
  Actions,
  CLASSES,
  DockLocation,
  Model,
  type TabSetNode,
  type Action,
  type ILayoutApi,
  type IJsonTabNode,
  type ILayoutProps,
  type Node,
} from "flexlayout-react";
import { dockSelector } from "./brand";
import { defaultDock } from "./dock";
import { widgetLayout, type DockSnapshot } from "./widget-layout";
import { dockPanels, type DockPanel, type DockProfile } from "./dock-panels";
import {
  dropsIntoItself,
  frameFollow,
  frameLead,
  frameProxy,
} from "./dock-frame";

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
type DockDragEvent = Readonly<ReactDragEvent<HTMLElement>>;
type DragContext = {
  readonly model: Model | undefined;
  readonly layoutHandle: LayoutRef;
  readonly begin: (group: Readonly<TabSetNode> | undefined) => () => void;
};
type PanelDragContext = {
  readonly layoutHandle: LayoutRef;
  readonly tab: IJsonTabNode | undefined;
  readonly onStart: () => void;
  readonly onDrop: (node?: Readonly<Node>) => void;
};
type DragSources = {
  readonly platform: DockPlatform;
  readonly onFocusTab: DockSources["onFocusTab"];
};
type DockPlatform = {
  readonly menu: NonNullable<ILayoutProps["onContextMenu"]>;
  readonly dispatch: Dispatch;
  readonly floatDrag: (context: DragContext, event: DockDragEvent) => void;
  readonly panelDrag: (context: PanelDragContext, event: DockDragEvent) => void;
};
export type FloatDrag = DockPlatform["floatDrag"];
export type PanelDrag = DockPlatform["panelDrag"];
type Preferences = DockSources & {
  readonly model: Model | undefined;
  readonly menu: NonNullable<ILayoutProps["onContextMenu"]>;
  readonly layoutHandle: LayoutRef;
  readonly floatDrag: (event: DockDragEvent) => void;
  readonly save: () => void;
  readonly reset: () => void;
  readonly show: (panel: DockPanel) => void;
  readonly drag: (
    panel: DockPanel,
    onStart: () => void,
  ) => (event: DockDragEvent) => void;
  readonly close: (panel: DockPanel) => void;
};
const PreferencesContext = createContext<Preferences | undefined>(undefined);
export const dockPreferencesScope = {
  Context: PreferencesContext,
  useSession: (): Preferences | undefined => use(PreferencesContext),
} as const;

const floatGroups = (
  model: Readonly<Model> | undefined,
): readonly TabSetNode[] =>
  model === undefined
    ? []
    : [
        ...new Set(
          dockPanels.flatMap((panel) => {
            const node = model.getNodeById(panel);
            return node === undefined ? [] : frameLead(model, node);
          }),
        ),
      ];
export const dockFloat = {
  handle: dockSelector(CLASSES.FLEXLAYOUT__FLOAT_WINDOW_DRAG_HANDLE),
  frame: dockSelector(CLASSES.FLEXLAYOUT__FLOAT_WINDOW),
  groups: floatGroups,
} as const;
const withoutSelfDrop = (
  model: Model,
  proxy: Readonly<TabSetNode> | undefined,
): void => {
  model.setOnAllowDrop(
    (dragNode, drop) =>
      drop.node.getLayoutId() !== dragNode.getLayoutId() ||
      dropsIntoItself(model, proxy, dragNode) === "other",
  );
};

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

const dockDrags = (
  { model, layoutHandle }: Omit<DragContext, "begin">,
  setProxy: (lead: Readonly<TabSetNode> | undefined) => void,
  { platform, onFocusTab }: DragSources,
): Pick<Preferences, "drag" | "floatDrag"> => ({
  drag: (panel, onStart) =>
    bindContext(platform.panelDrag, {
      layoutHandle,
      tab:
        model === undefined || model.getNodeById(panel) !== undefined
          ? undefined
          : { type: "tab", id: panel, component: panel, name: panel },
      onStart,
      onDrop(node): void {
        if (node !== undefined) onFocusTab(panel);
      },
    }),
  floatDrag: bindContext(platform.floatDrag, {
    model,
    layoutHandle,
    begin(group): () => void {
      const lead = frameProxy(model, group);
      const follow =
        model === undefined || lead === undefined
          ? undefined
          : frameFollow(model, lead);
      setProxy(lead);
      return (): void => {
        setProxy(undefined);
        const action = follow?.();
        if (model !== undefined && action !== undefined)
          platform.dispatch(model, action);
      };
    },
  }),
});

export function useDockPreferences(
  options: DockSources,
  platform: DockPlatform,
): Preferences {
  const { profile, mode, initial, persist, onFocusTab } = options;
  const [edit, setEdit] = useState<DockSnapshot>();
  const [layoutHandle] = useState<LayoutRef>(() => ({ current: null }));
  const [proxy, setProxy] = useState<Readonly<TabSetNode>>();
  const snapshot = edit ?? initial;
  const model = useMemo(
    () =>
      snapshot === undefined
        ? undefined
        : Model.fromJson(widgetLayout(snapshot)),
    [snapshot],
  );
  if (model !== undefined) withoutSelfDrop(model, proxy);
  return {
    ...options,
    ...dockCommands(model, platform.dispatch, onFocusTab),
    model,
    ...dockDrags({ model, layoutHandle }, setProxy, { platform, onFocusTab }),
    menu: platform.menu,
    layoutHandle,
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
