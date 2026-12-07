import { createHash } from "node:crypto";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";
import { owningWorktree } from "../../.claude/hooks/lib/project.mjs";
import { stateDirectory, writeRecord } from "../../.claude/hooks/lib/state.mjs";
import { recordTiming, timed } from "../../.claude/hooks/lib/timing.mjs";
import { sessionProject } from "../codex-hooks/session.mjs";
import {
  antigravityOutsidePreTool,
  antigravityPostTool,
  antigravityPreTool,
  antigravityStop,
  refusal,
} from "./adapter.mjs";

const hooksInstalled = (common) => {
  const preCommit = join(common, "hooks", "pre-commit");
  if (!existsSync(preCommit)) return false;
  try {
    return readFileSync(preCommit, "utf8").includes("lefthook");
  } catch {
    return false;
  }
};

const threadIdKind = (value) => {
  if (typeof value !== "string" || value.trim() === "") return "absent";
  if (/^thread:delegated-task:/iu.test(value.trim())) return "delegated";
  if (/^mcp:launch:/iu.test(value.trim())) return "launch";
  return "other";
};

const safeRecord = (record, kind, id, payload) => {
  try {
    record(stateDirectory(), kind, id, payload);
  } catch {
    return;
  }
};

const realDirectory = (value) => {
  if (typeof value !== "string" || !isAbsolute(value)) return undefined;
  try {
    return realpathSync(value);
  } catch {
    return undefined;
  }
};

const workspaceDirectories = (input) =>
  Array.isArray(input?.workspacePaths)
    ? input.workspacePaths
        .map(realDirectory)
        .filter((path) => path !== undefined)
    : [];

export const toolSession = (input, cwd = process.cwd()) => {
  const session = sessionProject(cwd);
  const wanted = realDirectory(input?.cwd);
  if (wanted === undefined) return session;
  const owner = owningWorktree(session.project, wanted);
  if (owner === undefined) {
    const workspaces = workspaceDirectories(input);
    return workspaces.includes(wanted) && workspaces.includes(session.root)
      ? { ...session, outsideCwd: wanted }
      : session;
  }
  if (owner === session.root) return session;
  try {
    const moved = sessionProject(wanted);
    return moved.project.root === session.project.root && moved.root === owner
      ? { ...moved, switched: true }
      : session;
  } catch {
    return session;
  }
};

export const switchedFacts = (session) =>
  session.switched === true ? { markerRequired: true } : {};

export const sessionFacts = (session) => ({
  ...switchedFacts(session),
  sessionGit: {
    root: session.root,
    gitdir: session.gitdir,
    common: session.common,
  },
});

const sessionFree = (input, cliEvent) =>
  (cliEvent ?? input?.hookEventName) === "PostToolUse" &&
  (cliEvent === undefined ||
    input?.hookEventName === undefined ||
    input.hookEventName === cliEvent);

export const dispatchEvent = (
  input,
  session,
  record = writeRecord,
  extraFacts = {},
  cliEvent = undefined,
) => {
  if (
    cliEvent !== undefined &&
    input?.hookEventName !== undefined &&
    input.hookEventName !== cliEvent
  ) {
    const mismatch = `Antigravity 훅 이벤트 불일치: CLI=${String(cliEvent)}, stdin=${String(input.hookEventName)}`;
    return cliEvent === "Stop"
      ? { decision: "continue", reason: mismatch }
      : refusal(mismatch);
  }
  const event = cliEvent ?? input?.hookEventName;
  const outside = session.outsideCwd !== undefined;
  if (event === "PreToolUse") {
    const output = outside
      ? antigravityOutsidePreTool(
          input,
          session.project,
          realDirectory(session.common) ?? session.common,
          session.outsideCwd,
        )
      : antigravityPreTool(input, session.project, session.root, extraFacts);
    const id = input?.toolCall?.id;
    if (typeof id === "string" && id.length > 0) {
      safeRecord(
        record,
        "antigravityaudit",
        createHash("sha256").update(id).digest("hex"),
        {
          event: "PreToolUse",
          tool: input?.toolCall?.name,
          decision: output.decision,
          worktree: session.root,
          outsideCwd: session.outsideCwd,
          threadIdKind: threadIdKind(
            Object.hasOwn(extraFacts, "threadId")
              ? extraFacts.threadId
              : process.env.T3CODE_THREAD_ID,
          ),
        },
      );
    }
    return output;
  }
  if (event === "PostToolUse") {
    return antigravityPostTool(input);
  }
  if (event === "Stop") {
    if (outside) return { decision: "allow" };
    return antigravityStop(input, session, {
      hooksReady: hooksInstalled(session.common),
      ...extraFacts,
    });
  }
  return refusal(`알 수 없는 Antigravity 훅 이벤트: ${String(event)}`);
};

const dispatchInSession = (input, cliEvent) => {
  const session = timed("session", () => toolSession(input, process.cwd()));
  return timed("decide", () =>
    dispatchEvent(input, session, writeRecord, sessionFacts(session), cliEvent),
  );
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  let input;
  const cliEvent = process.argv[2];
  const fallbackEvent = cliEvent ?? "PreToolUse";
  try {
    input = JSON.parse(readFileSync(0, "utf8"));
    const output = sessionFree(input, cliEvent)
      ? antigravityPostTool(input)
      : dispatchInSession(input, cliEvent);
    process.stdout.write(`${JSON.stringify(output)}\n`);
  } catch (error) {
    const reason = `Antigravity 하네스 오류: ${error.message}`;
    process.stderr.write(`${reason}\n`);
    const event = cliEvent ?? input?.hookEventName ?? fallbackEvent;
    const output =
      event === "PostToolUse"
        ? {}
        : event === "Stop"
          ? { decision: "continue", reason }
          : refusal(reason);
    process.stdout.write(`${JSON.stringify(output)}\n`);
  }
  recordTiming("antigravity");
}
