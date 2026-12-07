import { claudeSessionInput } from "./lib/session-role.mjs";
import { decideBash } from "./lib/bash-guard.mjs";
import { readInput, writeOutput } from "./lib/io.mjs";
import { loadProject } from "./lib/project.mjs";
import { recordTiming, timed } from "./lib/timing.mjs";
import { preToolUseOutput } from "./lib/verdict.mjs";

const input = timed("input", () => claudeSessionInput(readInput()));
const project = timed("project", () => loadProject());
writeOutput(
  preToolUseOutput(timed("decide", () => decideBash(input, project))),
);
recordTiming("guard-bash");
