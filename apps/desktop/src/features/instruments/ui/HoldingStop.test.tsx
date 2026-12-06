import type { ReactElement } from "react";
import { expect, test } from "vitest";
import { Money, Percent, Stack, Text } from "../../../shared/ds";
import type { HoldingStopView } from "../../../shared/ipc";
import {
  parseMoney,
  parsePercentDisplay,
  type Result,
} from "../../../shared/lib";
import { instrumentsText } from "../messages";
import { DetailLine } from "./DetailLine";
import { HoldingStop } from "./HoldingStop";

const okValue = <T, E>(result: Result<T, E>): T =>
  result.kind === "ok" ? result.value : expect.unreachable();

const stop = (standing: HoldingStopView["standing"]): HoldingStopView => ({
  line: okValue(parseMoney("64000", "KRW")),
  gapRate: okValue(parsePercentDisplay("10.36")),
  standing,
});

test("a held instrument shows the stop line, the gap to the price and how it is set", () => {
  const view = stop("holding");
  const shown = HoldingStop({ stop: view });
  expect(shown).toMatchObject({
    type: Stack,
    props: {
      children: [
        {
          type: DetailLine,
          props: {
            label: instrumentsText("stopLine", "ko"),
            children: { type: Money, props: { value: view.line } },
          },
        },
        {
          type: DetailLine,
          props: {
            label: instrumentsText("stopGap", "ko"),
            children: { type: Percent, props: { value: view.gapRate } },
          },
        },
        {
          type: Text,
          props: { children: instrumentsText("stopNote", "ko") },
        },
      ],
    },
  });
});

const caption = (standing: HoldingStopView["standing"]): ReactElement =>
  HoldingStop({ stop: stop(standing) });

test("a live price under the line says the close decides the sell", () => {
  expect(caption("price-below")).toMatchObject({
    props: {
      children: [
        {},
        {},
        { type: Text, props: { children: instrumentsText("stopBelow", "ko") } },
      ],
    },
  });
});

test("a close already under the line keeps saying breached after an intraday rebound", () => {
  expect(caption("breached")).toMatchObject({
    props: {
      children: [
        {},
        {},
        {
          type: Text,
          props: { children: instrumentsText("stopBreached", "ko") },
        },
      ],
    },
  });
});

test("without a stop line the card says it cannot be computed yet", () => {
  expect(HoldingStop({ stop: undefined })).toMatchObject({
    type: Text,
    props: { children: instrumentsText("stopUnknown", "ko") },
  });
});
