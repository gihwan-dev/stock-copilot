import { expect, it } from "vitest";
import { defaultDock } from "./dock";
import { widgetLayout } from "./widget-layout";

it("adds auto-hiding left, right and bottom borders while preserving saved border tabs", () => {
  const migrated = widgetLayout(defaultDock("summary-row"));
  expect(migrated.global).toMatchObject({
    borderEnableAutoHide: true,
    borderEnableDrop: true,
    borderAutoSelectTabWhenOpen: true,
    borderAutoSelectTabWhenClosed: true,
  });
  expect(migrated.borders?.map((border) => border.location)).toEqual([
    "left",
    "right",
    "bottom",
  ]);
  const restored = widgetLayout({
    version: 2,
    layout: {
      layout: migrated.layout,
      borders: [
        {
          type: "border",
          location: "right",
          selected: 0,
          size: 320,
          children: [
            {
              type: "tab",
              id: "economy",
              name: "economy",
              component: "economy",
            },
          ],
        },
      ],
    },
  });
  expect(restored.borders).toMatchObject([
    {
      type: "border",
      location: "right",
      selected: 0,
      size: 320,
      children: [{ id: "economy" }],
    },
    { type: "border", location: "left", children: [] },
    { type: "border", location: "bottom", children: [] },
  ]);
});
