import { expect, test } from "vitest";
import { wire } from "./schema";
import { settleRuleSignalExport } from "./rule-scorecard-schema";

const baseReady = {
  status: "ready",
  version: "current-only",
  older: "0",
  minimum: "20",
  rules: [],
} as const;

test("settleRuleSignalExport extracts export summary when present", () => {
  const settled = settleRuleSignalExport({
    status: "ok",
    data: wire({
      ...baseReady,
      export_summary: {
        exported_count: "12",
        saved_path: "/tmp/exports/rule-signals/rule-signals-latest.json",
        exported_at: "2026-12-06T21:00:00+09:00",
      },
    }),
  });
  expect(settled.kind).toBe("ok");
  if (settled.kind !== "ok") return;
  expect(settled.value.exportedCount).toBe("12");
  expect(settled.value.savedPath).toBe(
    "/tmp/exports/rule-signals/rule-signals-latest.json",
  );
  expect(settled.value.exportedAt).toBe("2026-12-06T21:00:00+09:00");
});

test("settleRuleSignalExport rejects responses missing export_summary or containing unknown fields", () => {
  const missing = settleRuleSignalExport({
    status: "ok",
    data: wire(baseReady),
  });
  expect(missing.kind).toBe("err");

  const extra = settleRuleSignalExport({
    status: "ok",
    data: wire({
      ...baseReady,
      export_summary: {
        exported_count: "1",
        saved_path: "/tmp/a.json",
        exported_at: "2026-12-06T21:00:00+09:00",
        extra: "bad",
      },
    }),
  });
  expect(extra.kind).toBe("err");
});
