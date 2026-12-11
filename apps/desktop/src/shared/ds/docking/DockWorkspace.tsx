import { createContext, use, type ReactElement } from "react";
import { Layout, type ILayoutProps, type TabNode } from "flexlayout-react";
import {
  dockPanels,
  parseDockPanel,
  quoteTargetScope,
  type DockPanel,
  type DockWidgetSlot,
} from "../../lib";
import { DockLoading, type DockLoadingPlace } from "./DockLoading";
import { WidgetFrame } from "../WidgetFrame";
import { ScrollArea } from "../ScrollArea";
import { useDockSession } from "./controller";
import { dockText, dockTitle, dockLabels } from "./messages";
type Sections = {
  readonly overview: DockWidgetSlot;
  readonly positions: DockWidgetSlot;
  readonly briefing: DockWidgetSlot;
  readonly signals: DockWidgetSlot;
  readonly allocation: DockWidgetSlot;
  readonly holdings: DockWidgetSlot;
  readonly candidates: DockWidgetSlot;
  readonly economy: DockWidgetSlot;
  readonly journal: DockWidgetSlot;
};
const SectionContext = createContext<Sections | undefined>(undefined);
const Empty = (): ReactElement => (
  <div
    data-dock-empty=""
    className="flex flex-1 items-center justify-center text-body-sm text-ink-muted"
  >
    {dockText.empty}
  </div>
);
function Widget({ panel }: { readonly panel: DockPanel }): ReactElement | null {
  const sections = use(SectionContext);
  if (sections === undefined) return null;
  return (
    <div className="flex flex-col h-full w-full scroll-flex">
      <ScrollArea direction="both" dockPanel={panel} label={dockTitle[panel]}>
        <WidgetFrame
          panel={panel}
          title={dockTitle[panel]}
          loading={sections[panel].loading}
        >
          {sections[panel].content}
        </WidgetFrame>
      </ScrollArea>
    </div>
  );
}
const factory = (node: Readonly<TabNode>): ReactElement | null => {
  const panel = parseDockPanel(node.getId());
  return panel === undefined ? null : <Widget panel={panel} />;
};
function SelectedLoading({
  panel,
  place,
}: {
  readonly panel: DockPanel;
  readonly place: DockLoadingPlace;
}): ReactElement | null {
  const sections = use(SectionContext);
  return sections === undefined ? null : (
    <DockLoading
      panel={panel}
      loading={sections[panel].loading}
      place={place}
    />
  );
}
const renderTabSet: NonNullable<ILayoutProps["onRenderTabSet"]> = (
  node,
  renderValues,
) => {
  const panel = parseDockPanel(node.getSelectedNode()?.getId());
  if (panel === undefined) return;
  const indicator = (
    <SelectedLoading
      key="loading"
      panel={panel}
      place={node.getType() === "border" ? "border" : "tabset"}
    />
  );
  renderValues.buttons.push(indicator);
};
const labelByKey = new Map(Object.entries({ ...dockLabels, ...dockTitle }));
const translateDock: NonNullable<ILayoutProps["i18nTranslator"]> = (key) =>
  labelByKey.get(key) ?? key;
function StaticWorkspace({
  sections,
}: {
  readonly sections: Sections;
}): ReactElement | null {
  const session = useDockSession();
  if (session?.model === undefined) return null;
  const visible = dockPanels.filter(
    (panel) => session.model?.getNodeById(panel) !== undefined,
  );
  return (
    <ScrollArea direction="vertical">
      <div className="flex flex-col w-full">
        {visible.length === 0 ? (
          <Empty />
        ) : (
          visible.map((panel) => (
            <section
              key={panel}
              data-tab-id={panel}
              data-context-scope="frame"
              data-context-label={dockTitle[panel]}
              tabIndex={-1}
              aria-label={dockTitle[panel]}
            >
              <div className="flex items-center gap-space-2">
                <button
                  type="button"
                  onClick={(): void => {
                    session.close(panel);
                  }}
                  className="px-space-2 py-space-1 text-caption text-ink-muted cursor-pointer hover:text-primary"
                >
                  {dockText.remove}
                </button>
                <DockLoading panel={panel} loading={sections[panel].loading} />
              </div>
              <WidgetFrame
                presentation="static"
                panel={panel}
                title={dockTitle[panel]}
                loading={sections[panel].loading}
              >
                {sections[panel].content}
              </WidgetFrame>
            </section>
          ))
        )}
      </div>
    </ScrollArea>
  );
}
export function DockWorkspace({
  sections,
}: {
  readonly sections: Readonly<Record<DockPanel, DockWidgetSlot>>;
}): ReactElement | null {
  const session = useDockSession();
  const target = quoteTargetScope.useTarget();
  if (session?.model === undefined) return null;
  const { layoutHandle } = session;
  return (
    <div
      data-dock-workspace=""
      aria-label={dockText.workspace}
      className="relative flex flex-1 h-full w-full scroll-flex bg-bg"
      onDragStartCapture={session.floatDrag}
      onContextMenu={target?.frameMenu}
    >
      {session.mode === "static" ? (
        <StaticWorkspace sections={sections} />
      ) : (
        <SectionContext value={sections}>
          <Layout
            ref={layoutHandle}
            model={session.model}
            factory={factory}
            realtimeResize={false}
            supportsPopout={false}
            constrainFloatPanels
            invalidateTabContentOnParentRender={false}
            i18nTranslator={translateDock}
            onRenderTabSet={renderTabSet}
            onContextMenu={session.menu}
            onTabSetPlaceHolder={Empty}
          />
        </SectionContext>
      )}
    </div>
  );
}
