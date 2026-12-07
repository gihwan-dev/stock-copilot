import type { ReactElement } from "react";
import { Card, Inline, Select, Stack, Text } from "../../../shared/ds";
import type { AiSettings, AiTaskSetting } from "../../../shared/ipc";
import { aiText } from "../messages";
import type { AiChange } from "../model";
import {
  applyModelChoice,
  effortChoices,
  inputOf,
  modelChoices,
  pickEffort,
} from "./choices";

const taskRow = (
  row: AiTaskSetting,
  save: (change: AiChange) => void,
): readonly ReactElement[] => {
  const model = inputOf(row.model);
  const effort = inputOf(row.effort);
  if (model === undefined || effort === undefined) return [];
  return [
    <Stack key={row.task} gap="space-2">
      <Text variant="label">{aiText(`ai.task.${row.task}`, "ko")}</Text>
      <Inline gap="space-3" wrap="wrap">
        <Select
          label={aiText("ai.modelHeader", "ko")}
          options={modelChoices}
          value={model}
          onChange={(value): void => {
            applyModelChoice(row, value, save);
          }}
        />
        <Select
          label={aiText("ai.effortHeader", "ko")}
          options={effortChoices}
          value={effort}
          onChange={(value): void => {
            const picked = pickEffort(value);
            if (picked !== undefined)
              save({
                kind: "task",
                setting: { ...row, effort: picked },
              });
          }}
        />
      </Inline>
    </Stack>,
  ];
};

export const ModelsCard = (props: {
  readonly settings: AiSettings;
  readonly save: (change: AiChange) => void;
}): ReactElement => (
  <Card title={aiText("ai.modelsTitle", "ko")}>
    <Stack gap="space-4">
      <Text tone="ink-muted">{aiText("ai.modelsBody", "ko")}</Text>
      {props.settings.tasks.flatMap((row) => taskRow(row, props.save))}
    </Stack>
  </Card>
);
