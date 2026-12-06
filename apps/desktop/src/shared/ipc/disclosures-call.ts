import type { Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import type { ImportantDisclosuresView } from "./disclosure-views";
import { settleImportantDisclosures } from "./disclosures-schema";
import { wireOutcome, type IpcFailure } from "./schema";

export type { ImportantDisclosureLine } from "./disclosure-views";

export const getImportantDisclosures = (): Promise<
  Result<ImportantDisclosuresView, IpcFailure>
> =>
  settleCall(commands.getImportantDisclosures(), (outcome) =>
    settleImportantDisclosures(wireOutcome(outcome)),
  );
