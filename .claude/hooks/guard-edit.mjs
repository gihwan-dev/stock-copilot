import { claudeSessionInput } from "./lib/session-role.mjs";
import { decideEdit } from "./lib/edit-guard.mjs";
import { readInput, writeOutput } from "./lib/io.mjs";
import { loadProject } from "./lib/project.mjs";
import { recordTiming, timed } from "./lib/timing.mjs";
import { preToolUseOutput } from "./lib/verdict.mjs";

const input = timed("input", () => claudeSessionInput(readInput()));
const project = timed("project", () => loadProject());
writeOutput(
  preToolUseOutput(timed("decide", () => decideEdit(input, project))),
);
recordTiming("guard-edit");
