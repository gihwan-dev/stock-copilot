import type { ReactElement } from "react";
import { Stack, Text, Checkbox } from "../../../shared/ds";
import type { ProfileDraft } from "../../../shared/ipc";
import { riskText } from "../messages";
export const SectorFields = (props: {
  readonly draft: ProfileDraft;
  readonly change: (draft: ProfileDraft) => void;
}): ReactElement => (
  <Stack gap="space-2">
    <Text variant="label">{riskText("risk.excludedSectors", "ko")}</Text>
    {(props.draft.availableSectors ?? []).map(({ id, name }) => (
      <Checkbox
        key={id}
        label={riskText(
          name === null ? "risk.unknownSector" : "risk.excludeSector",
          "ko",
        )}
        dataLabel={name ?? undefined}
        checked={
          (props.draft.excludedSectors ?? []).includes(id)
            ? "checked"
            : "unchecked"
        }
        onChange={(state): void => {
          const kept = (props.draft.excludedSectors ?? []).filter(
            (item) => item !== id,
          );
          props.change({
            ...props.draft,
            excludedSectors: state === "checked" ? [...kept, id] : kept,
          });
        }}
      />
    ))}
  </Stack>
);
