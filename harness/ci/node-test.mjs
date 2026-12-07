import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const CONCURRENCY_VARIABLE = "STOCK_COPILOT_NODE_TEST_CONCURRENCY";

export const LOCAL_CONCURRENCY = "4";

export const UNLIMITED = "max";

const COUNT = /^[1-9][0-9]*$/u;

const switchedOn = (value) =>
  value !== undefined && value !== "" && value !== "false" && value !== "0";

export const runsInCi = (env) =>
  switchedOn(env.CI) || switchedOn(env.GITHUB_ACTIONS);

const limited = (count) => ({ flags: [`--test-concurrency=${count}`] });

export const concurrencyFlags = (env) => {
  const chosen = env[CONCURRENCY_VARIABLE];
  if (chosen === undefined || chosen === "")
    return runsInCi(env) ? { flags: [] } : limited(LOCAL_CONCURRENCY);
  if (chosen === UNLIMITED) return { flags: [] };
  return COUNT.test(chosen)
    ? limited(chosen)
    : {
        problem: `${CONCURRENCY_VARIABLE}=${chosen}: 1 이상의 정수나 ${UNLIMITED}(node 기본 병렬도)만 받는다`,
      };
};

export const nodeTestArguments = (env, args) => {
  const concurrency = concurrencyFlags(env);
  return concurrency.problem === undefined
    ? { args: ["--test", ...concurrency.flags, ...args] }
    : concurrency;
};

const main = (root, env, args) => {
  const planned = nodeTestArguments(env, args);
  if (planned.problem !== undefined) {
    process.stderr.write(`node-test: ${planned.problem}\n`);
    return 2;
  }
  return (
    spawnSync(process.execPath, planned.args, { cwd: root, stdio: "inherit" })
      .status ?? 1
  );
};

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.cwd(), process.env, process.argv.slice(2));
}
