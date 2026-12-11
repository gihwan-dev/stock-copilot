import { expect, test } from "vitest";
import { Stack, Text } from "../../../shared/ds";
import { signalText } from "../messages";
import { OutcomeNotice } from "./OutcomeNotice";

test("an order check that could not finish asks the user to try again as an alert", () => {
  expect(OutcomeNotice({ outcome: "other" })).toMatchObject({
    type: Stack,
    props: {
      live: "polite",
      children: {
        type: Text,
        props: {
          tone: "alert",
          children: signalText("outcomeOther", "ko"),
        },
      },
    },
  });
});
