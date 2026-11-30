import {
  createContext,
  use,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  Actions,
  DockLocation,
  Model,
  type Action,
  type ILayoutApi,
  type ILayoutProps,
} from "flexlayout-react";
import { defaultDock } from "./dock";
import { widgetLayout, type DockSnapshot } from "./widget-layout";
import { dockPanels, type DockPanel, type DockProfile } from "./dock-panels";

export type DockDragRequest = {
  readonly layout: Readonly<ILayoutApi>;
  readonly panel: DockPanel;
  readonly dragEvent: Readonly<DragEvent>;
  readonly onStart: () => void;
  readonly onDrop: () => void;
};

export type DockSources = {
  readonly profile: DockProfile;
  readonly initial: DockSnapshot | undefined;
  readonly mode: "resizable" | "static";
  readonly onFocusTab: (panel?: DockPanel) => void;
  readonly onStartDrag: (request: DockDragRequest) => void;
  readonly persist: (
    profile: DockProfile,
    model: Extract<DockSnapshot, { version: 2 }>,
  ) => void;
};
type Preferences = DockSources & {
  readonly model: Model | undefined;
  readonly layoutRef: Readonly<RefObject<ILayoutApi | null>>;
  readonly menu: NonNullable<ILayoutProps["onContextMenu"]>;
  readonly save: () => void;
  readonly reset: () => void;
  readonly show: (panel: DockPanel) => void;
  readonly drag: (
    panel: DockPanel,
    dragEvent: Readonly<DragEvent>,
    onStart: () => void,
  ) => void;
  readonly close: (panel: DockPanel) => void;
};
const PreferencesContext = createContext<Preferences | undefined>(undefined);
export const dockPreferencesScope = {
  Context: PreferencesContext,
  useSession: (): Preferences | undefined => use(PreferencesContext),
} as const;

export function useDockPreferences(
  options: DockSources,
  menu: Preferences["menu"],
  dispatch: (model: Readonly<Model>, action: Readonly<Action>) => void,
): Preferences {
  const { profile, mode, initial, persist, onFocusTab, onStartDrag } = options;
  const [edit, setEdit] = useState<DockSnapshot>();
  const layoutRef = useRef<ILayoutApi | null>(null);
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
    model,
    layoutRef,
    menu,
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
    show(panel): void {
      if (model === undefined) return;
      if (model.getNodeById(panel) === undefined) {
        const target =
          model.getActiveTabset() ??
          model.getFirstTabSet() ??
          model.getRootRow();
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
    drag(panel, dragEvent, onStart): void {
      const layout = layoutRef.current;
      if (model === undefined || layout === null) return;
      if (model.getNodeById(panel) !== undefined) return;
      onStartDrag({
        layout,
        panel,
        dragEvent,
        onStart,
        onDrop(): void {
          onFocusTab(panel);
        },
      });
    },
    close(panel): void {
      if (model !== undefined) dispatch(model, Actions.deleteTab(panel));
    },
  };
}
export const useRevealDockWidget = (): ((panel: DockPanel) => void) => {
  const session = dockPreferencesScope.useSession();
  return (panel): void => {
    if (session !== undefined) session.show(panel);
  };
};
