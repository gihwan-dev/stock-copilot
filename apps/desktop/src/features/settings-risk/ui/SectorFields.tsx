import type { ReactElement } from "react";
import {
  Stack,
  Disclosure,
  DataText,
  Inline,
  Checkbox,
} from "../../../shared/ds";
import {
  parseFreeText,
  emptyFreeText,
  type FreeText,
  type Result,
  type BrandError,
} from "../../../shared/lib";
import type { ProfileDraft } from "../../../shared/ipc";
import { riskText } from "../messages";
const display = (result: Result<FreeText, BrandError>): FreeText => {
  return result.kind === "ok" ? result.value : emptyFreeText;
};
export const SectorFields = (props: {
  readonly draft: ProfileDraft;
  readonly change: (draft: ProfileDraft) => void;
}): ReactElement => {
  const selected = props.draft.excludedSectors ?? [];
  return (
    <Disclosure
      title={riskText("risk.excludedSectors", "ko")}
      detail={
        selected.length === 0
          ? undefined
          : display(parseFreeText(selected.length.toString()))
      }
    >
      <Stack gap="space-2">
        {(props.draft.availableSectors ?? []).map(({ id, name }, index) => {
          const label =
            name ??
            display(
              parseFreeText(
                `${riskText("risk.unknownSector", "ko")} ${(index + 1).toString()}`,
              ),
            );
          return (
            <Stack
              key={id}
              gap="space-1"
              context={{ label, scopeKind: "item" }}
            >
              <Inline
                gap="space-2"
                align="center"
                justify="between"
                wrap="wrap"
              >
                <DataText value={label} variant="body-sm" />
                <Checkbox
                  label={riskText("risk.excludeSector", "ko")}
                  checked={selected.includes(id) ? "checked" : "unchecked"}
                  onChange={(state): void => {
                    const kept = selected.filter((item) => item !== id);
                    props.change({
                      ...props.draft,
                      excludedSectors:
                        state === "checked" ? [...kept, id] : kept,
                    });
                  }}
                />
              </Inline>
            </Stack>
          );
        })}
      </Stack>
    </Disclosure>
  );
};
