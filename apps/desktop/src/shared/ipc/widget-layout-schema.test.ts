import { expect, it } from "vitest";
import { readWidgetLayout } from "./settings-schema";

const baseLayout = {
  type: "row",
  id: "root",
  children: [
    {
      type: "tabset",
      id: "main",
      children: [{ type: "tab", id: "overview" }],
    },
  ],
};

it("accepts valid border layouts and rejects duplicate locations or panel ids", () => {
  const valid = readWidgetLayout({
    layout: baseLayout,
    borders: [
      {
        type: "border",
        location: "right",
        selected: 0,
        size: 300,
        children: [{ type: "tab", id: "economy" }],
      },
      { type: "border", location: "bottom", children: [] },
    ],
  });
  expect(valid?.borders).toMatchObject([
    {
      type: "border",
      location: "right",
      selected: 0,
      size: 300,
      children: [{ id: "economy", name: "economy", component: "economy" }],
    },
    { type: "border", location: "bottom", children: [] },
  ]);
  expect(
    readWidgetLayout({
      layout: baseLayout,
      borders: [
        { type: "border", location: "right", children: [] },
        { type: "border", location: "right", children: [] },
      ],
    }),
  ).toBeUndefined();
  expect(
    readWidgetLayout({
      layout: baseLayout,
      borders: [
        {
          type: "border",
          location: "left",
          children: [{ type: "tab", id: "overview" }],
        },
      ],
    }),
  ).toBeUndefined();
});
