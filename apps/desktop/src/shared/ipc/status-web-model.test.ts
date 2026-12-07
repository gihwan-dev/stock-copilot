import { expect, test } from "vitest";
import { wire } from "./schema";
import { settleStatus } from "./status-schema";
import { responses } from "./testing/responses";

test("a blocked web model check reaches the status view and nothing else does", () => {
  const quiet = settleStatus({
    status: "ok",
    data: wire(responses.getStatus),
  });
  expect(quiet.kind).toBe("ok");
  if (quiet.kind === "ok") {
    expect("webModel" in quiet.value).toBe(false);
  }
  const blocked = settleStatus({
    status: "ok",
    data: wire({ ...responses.getStatus, web_model: "blocked" }),
  });
  expect(blocked.kind).toBe("ok");
  if (blocked.kind === "ok") {
    expect(blocked.value.webModel).toStrictEqual({ kind: "blocked" });
    expect(blocked.value.aiRuntime).toStrictEqual({ kind: "ready" });
  }
  const retrying = settleStatus({
    status: "ok",
    data: wire({ ...responses.getStatus, web_model: "retrying" }),
  });
  expect(retrying.kind).toBe("ok");
  if (retrying.kind === "ok") {
    expect(retrying.value.webModel).toStrictEqual({ kind: "retrying" });
    expect(retrying.value.aiRuntime).toStrictEqual({ kind: "ready" });
  }
  expect(
    settleStatus({
      status: "ok",
      data: wire({ ...responses.getStatus, web_model: "needs-key" }),
    }).kind,
  ).toBe("err");
  expect(
    settleStatus({
      status: "ok",
      data: wire({ ...responses.getStatus, web_model: "verified" }),
    }).kind,
  ).toBe("err");
});
