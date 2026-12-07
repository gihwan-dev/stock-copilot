import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import {
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../../ci/test-temp.mjs";
import {
  gitEnvironment,
  hasWorktree,
  loadProject,
  settledMainCommon,
} from "../../../.claude/hooks/lib/project.mjs";
import { headBranch, sessionProject, sharesGitDirectory } from "../session.mjs";
import { createFixture, repoRoot } from "../../claude-hooks/tests/fixture.mjs";

const run = (cwd, ...args) =>
  execFileSync("git", ["-C", cwd, ...args], {
    env: gitEnvironment(),
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
  });

const gitText = (cwd, ...args) => {
  try {
    return run(cwd, ...args);
  } catch {
    return undefined;
  }
};

const separateSession = (cwd) => {
  const directory = realpathSync(cwd);
  const common = gitText(
    directory,
    "rev-parse",
    "--path-format=absolute",
    "--git-common-dir",
  )?.trim();
  const gitdir = gitText(directory, "rev-parse", "--absolute-git-dir")?.trim();
  if (!common || !gitdir)
    throw new Error("세션의 git 관리 폴더를 확인하지 못했다");
  const project = loadProject(dirname(realpathSync(common)));
  const root = gitText(directory, "rev-parse", "--show-toplevel")?.trim();
  if (!hasWorktree(project, root)) throw new Error("등록된 작업 사본이 아니다");
  return { project, root, cwd: directory, common, gitdir };
};

const outcome = (compute, cwd) => {
  try {
    const value = compute(cwd);
    return {
      root: value.root,
      cwd: value.cwd,
      common: value.common,
      gitdir: value.gitdir,
      project: value.project.root,
    };
  } catch (error) {
    return { error: error.message };
  }
};

const newRepository = (base, name) => {
  const root = join(base, name);
  mkdirSync(root, { recursive: true });
  run(root, "init", "--quiet", "-b", "main");
  run(root, "config", "user.email", "cost@example.invalid");
  run(root, "config", "user.name", "cost");
  writeFileSync(join(root, "file.txt"), "x\n");
  run(root, "add", "file.txt");
  run(root, "commit", "--quiet", "-m", "first");
  return root;
};

const withBase = (body) => {
  const base = realpathSync(mkdtempSync(join(tmpdir(), "session-cost-")));
  try {
    body(base);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
};

test("one combined rev-parse gives the same session as three separate calls", () => {
  const f = createFixture();
  try {
    for (const path of ["harness/claude-hooks", "harness/agent-writable.txt"])
      cpSync(join(repoRoot, path), join(f.root, path), { recursive: true });
    const nested = join(f.root, "nested", "inner");
    mkdirSync(dirname(nested), { recursive: true });
    run(f.root, "worktree", "add", "--quiet", "-b", "nested", nested);
    const separated = join(f.base, "separated");
    mkdirSync(separated);
    run(
      separated,
      "init",
      "--quiet",
      `--separate-git-dir=${join(f.base, "separated.git")}`,
    );
    const bare = join(f.base, "bare.git");
    run(f.base, "init", "--quiet", "--bare", bare);
    const moved = join(f.base, "moved-tree");
    mkdirSync(moved);
    const configured = newRepository(f.base, "configured");
    run(configured, "config", "core.worktree", moved);
    const linkedPath = join(f.base, "linked-worktree");
    symlinkSync(f.worktree, linkedPath);
    const places = [
      f.root,
      join(f.root, "docs"),
      join(f.root, ".git"),
      join(f.root, ".git", "refs"),
      f.worktree,
      join(f.worktree, "docs"),
      linkedPath,
      nested,
      f.outside,
      separated,
      bare,
      configured,
      moved,
    ];
    for (const place of places) {
      assert.deepEqual(
        outcome(sessionProject, place),
        outcome(separateSession, place),
        place,
      );
    }
  } finally {
    rmSync(f.base, { recursive: true, force: true });
  }
});

const gitCommon = (root) => {
  const text = gitText(
    root,
    "rev-parse",
    "--path-format=absolute",
    "--git-common-dir",
  );
  return text === undefined ? undefined : realpathSync.native(text.trim());
};

test("main common directory read from files matches git or defers to git", () => {
  withBase((base) => {
    const cases = {
      canonical: () => {},
      detached: (root) =>
        writeFileSync(
          join(root, ".git", "HEAD"),
          `${run(root, "rev-parse", "HEAD").trim()}\n`,
        ),
      verticalTab: (root) =>
        writeFileSync(join(root, ".git", "HEAD"), "ref:\vrefs/heads/main\n"),
      garbageHead: (root) =>
        writeFileSync(join(root, ".git", "HEAD"), "garbage\n"),
      commondir: (root) =>
        writeFileSync(join(root, ".git", "commondir"), "../elsewhere\n"),
      include: (root) =>
        writeFileSync(
          join(root, ".git", "config"),
          `${readFileSync(join(root, ".git", "config"), "utf8")}[include]\n\tpath = extra\n`,
        ),
      worktreeConfig: (root) =>
        writeFileSync(join(root, ".git", "config.worktree"), ""),
      lockedRefs: (root) => chmodSync(join(root, ".git", "refs"), 0o600),
      noObjects: (root) =>
        rmSync(join(root, ".git", "objects"), { recursive: true }),
    };
    for (const [name, damage] of Object.entries(cases)) {
      const root = newRepository(base, name);
      const common = join(root, ".git");
      damage(root);
      const settled = settledMainCommon(root, common);
      if (settled !== undefined) {
        assert.equal(settled, gitCommon(root), name);
      }
      if (["canonical", "detached"].includes(name)) {
        assert.equal(settled, realpathSync.native(common), name);
      } else {
        assert.equal(settled, undefined, name);
      }
      chmodSync(join(root, ".git"), 0o700);
      if (existsSync(join(root, ".git", "refs")))
        chmodSync(join(root, ".git", "refs"), 0o700);
    }
    const root = newRepository(base, "mismatch");
    assert.equal(settledMainCommon(root, join(base, "elsewhere")), undefined);
    assert.equal(settledMainCommon(root, undefined), undefined);
  });
});

const symbolicBranch = (root) =>
  gitText(root, "symbolic-ref", "--quiet", "--short", "HEAD")?.trim();

const knownOf = (root) => ({
  gitdir: run(root, "rev-parse", "--absolute-git-dir").trim(),
  common: run(
    root,
    "rev-parse",
    "--path-format=absolute",
    "--git-common-dir",
  ).trim(),
});

test("branch read from HEAD matches git symbolic-ref or defers to git", () => {
  withBase((base) => {
    const cases = {
      plain: { read: true, setup: () => {} },
      slashed: {
        read: true,
        setup: (root) => run(root, "switch", "--quiet", "-c", "feat/cost"),
      },
      remoteNamesake: {
        read: true,
        setup: (root) => run(root, "update-ref", "refs/remotes/main", "HEAD"),
      },
      unborn: {
        read: true,
        setup: (root) => run(root, "switch", "--quiet", "--orphan", "fresh"),
      },
      looseTag: { read: false, setup: (root) => run(root, "tag", "main") },
      packedTag: {
        read: false,
        setup: (root) => {
          run(root, "tag", "main");
          run(root, "pack-refs", "--all");
        },
      },
      topRef: {
        read: false,
        setup: (root) => run(root, "update-ref", "refs/main", "HEAD"),
      },
      rootRef: {
        read: false,
        setup: (root) =>
          writeFileSync(
            join(root, ".git", "main"),
            `${run(root, "rev-parse", "HEAD").trim()}\n`,
          ),
      },
      chained: {
        read: false,
        setup: (root) => {
          run(root, "branch", "target");
          run(root, "symbolic-ref", "refs/heads/main", "refs/heads/target");
        },
      },
      detached: {
        read: false,
        setup: (root) => run(root, "switch", "--quiet", "--detach"),
      },
      shouting: {
        read: false,
        setup: (root) => run(root, "switch", "--quiet", "-c", "SHOUT"),
      },
      dotted: {
        read: true,
        setup: (root) => run(root, "switch", "--quiet", "-c", "v1.2-x_y"),
      },
    };
    for (const [name, { read, setup }] of Object.entries(cases)) {
      const root = newRepository(base, name);
      setup(root);
      const known = knownOf(root);
      const fromFiles = headBranch(known);
      if (fromFiles !== undefined) {
        assert.equal(fromFiles.branch, symbolicBranch(root), name);
      }
      assert.equal(fromFiles !== undefined, read, name);
    }
    const main = newRepository(base, "linked-main");
    const linked = join(base, "linked-tree");
    run(main, "worktree", "add", "--quiet", "-b", "linked/side", linked);
    const fromLinked = headBranch(knownOf(linked));
    assert.equal(fromLinked?.branch, symbolicBranch(linked));
    assert.equal(fromLinked?.branch, "linked/side");
  });
});

const gitDirectory = (root) => {
  const text = gitText(root, "rev-parse", "--absolute-git-dir");
  return text === undefined ? undefined : realpathSync.native(text.trim());
};

test("a session git folder is reused only where git would find the same folder", () => {
  withBase((base) => {
    const main = newRepository(base, "main");
    const linked = join(base, "linked");
    run(main, "worktree", "add", "--quiet", "-b", "side", linked);
    const relative = join(base, "relative");
    run(main, "worktree", "add", "--quiet", "-b", "relative", relative);
    const administrative = knownOf(relative).gitdir;
    writeFileSync(
      join(relative, ".git"),
      `gitdir: ${join("..", "main", ".git", "worktrees", "relative")}\n`,
    );
    const pairs = [
      [main, knownOf(main).gitdir, true],
      [linked, knownOf(linked).gitdir, true],
      [linked, knownOf(main).gitdir, false],
      [main, knownOf(linked).gitdir, false],
      [relative, administrative, false],
      [join(base, "missing"), knownOf(main).gitdir, false],
    ];
    for (const [root, gitdir, expected] of pairs) {
      const shared = sharesGitDirectory(root, gitdir);
      assert.equal(shared, expected, `${root} ${gitdir}`);
      if (shared) {
        assert.equal(gitDirectory(root), realpathSync.native(gitdir));
      }
    }
  });
});

const COUNTER = `import childProcess from "node:child_process";
import { appendFileSync } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
for (const name of ["execFileSync", "spawnSync", "execSync", "spawn", "execFile", "exec"]) {
  const original = childProcess[name];
  childProcess[name] = function counted(file, args, ...rest) {
    appendFileSync(process.env.HOOK_SPAWN_LOG, JSON.stringify([file, ...(Array.isArray(args) ? args : [])]) + "\\n");
    return original.call(this, file, args, ...rest);
  };
}
syncBuiltinESMExports();
`;

const countedRun = (script, cwd, input, args = []) => {
  const base = realpathSync(mkdtempSync(join(tmpdir(), "hook-spawns-")));
  try {
    const counter = join(base, "counter.mjs");
    const log = join(base, "spawns.jsonl");
    writeFileSync(counter, COUNTER);
    const result = spawnSync(
      process.execPath,
      ["--import", counter, script, ...args],
      {
        cwd,
        input: JSON.stringify(input),
        encoding: "utf8",
        env: {
          ...process.env,
          HOOK_SPAWN_LOG: log,
          STOCK_COPILOT_HARNESS_STATE: join(base, "state"),
        },
      },
    );
    const spawns = existsSync(log)
      ? readFileSync(log, "utf8")
          .trim()
          .split("\n")
          .map((line) => JSON.parse(line))
      : [];
    return { result, spawns };
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
};

test("Codex PreToolUse starts one git process however many worktrees exist", () => {
  const f = createFixture();
  try {
    for (const path of ["harness/claude-hooks", "harness/agent-writable.txt"])
      cpSync(join(repoRoot, path), join(f.root, path), { recursive: true });
    const script = join(repoRoot, "harness/codex-hooks/dispatch.mjs");
    const input = {
      hook_event_name: "PreToolUse",
      session_id: "cost",
      cwd: f.worktree,
      tool_name: "Bash",
      tool_input: { command: "echo ok" },
    };
    const measure = () => {
      const { result, spawns } = countedRun(script, f.worktree, input);
      assert.equal(result.status, 0, result.stderr);
      assert.equal(result.stdout, "", result.stderr);
      assert.ok(
        spawns.every((argv) => argv.includes("--show-toplevel")),
        JSON.stringify(spawns),
      );
      return spawns.length;
    };
    const few = measure();
    for (let index = 0; index < 12; index += 1)
      run(
        f.root,
        "worktree",
        "add",
        "--quiet",
        "-b",
        `crowd-${index}`,
        join(f.base, `crowd-${index}`),
      );
    assert.deepEqual([few, measure()], [1, 1]);
  } finally {
    rmSync(f.base, { recursive: true, force: true });
  }
});
