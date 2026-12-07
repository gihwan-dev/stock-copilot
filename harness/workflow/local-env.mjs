export const DEFAULT_LOCAL_CARGO_BUILD_JOBS = "4";

export const LOCAL_RUST_WORKER_LIMIT = 1;

export const LOCAL_FRONTEND_WORKER_LIMIT = 1;

export const isCiEnvironment = (env = process.env) =>
  env.CI === "true" || env.GITHUB_ACTIONS === "true";

export const localBuildEnv = (env = process.env) => {
  if (isCiEnvironment(env)) {
    return { ...env };
  }
  const current = env.CARGO_BUILD_JOBS;
  return {
    ...env,
    CARGO_BUILD_JOBS:
      typeof current === "string" && current.trim() !== ""
        ? current
        : DEFAULT_LOCAL_CARGO_BUILD_JOBS,
  };
};

export const cargoEnvPrefix = (env = process.env) =>
  isCiEnvironment(env)
    ? ""
    : `CARGO_BUILD_JOBS=${localBuildEnv(env).CARGO_BUILD_JOBS} `;
