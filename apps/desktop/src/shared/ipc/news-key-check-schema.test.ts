import { expect, test } from "vitest";
import { newsSettingsSchema } from "./news-schema";
import { settleWithSchema, wire } from "./schema";
import { responses } from "./testing/responses";

type OddCheck = Readonly<
  Partial<
    Record<
      "result" | "checked_at" | "key",
      "maybe" | "confirmed" | "yesterday" | "x" | "2026-12-06T15:10:00+09:00"
    >
  >
>;

test("the recorded check reply keeps each key's result and time", () => {
  const settled = settleWithSchema(
    { status: "ok", data: wire(responses.checkOptionalKey) },
    newsSettingsSchema,
  );
  expect(settled.kind).toBe("ok");
  expect(
    settled.kind === "ok" ? settled.value.checks : undefined,
  ).toStrictEqual({
    dart: { result: "confirmed", checked_at: "2026-12-06T15:10:00+09:00" },
    fred: null,
    ecos: null,
  });
});

test("a reply without checks stays valid and an unknown result or time is refused", () => {
  const plain = settleWithSchema(
    { status: "ok", data: wire(responses.setOptionalKey) },
    newsSettingsSchema,
  );
  expect(plain.kind === "ok" ? plain.value.checks : "err").toBeUndefined();
  const odd = (dart: OddCheck): "ok" | "err" =>
    settleWithSchema(
      {
        status: "ok",
        data: wire({
          ...responses.checkOptionalKey,
          checks: { dart, fred: null, ecos: null },
        }),
      },
      newsSettingsSchema,
    ).kind;
  expect(
    odd({ result: "maybe", checked_at: "2026-12-06T15:10:00+09:00" }),
  ).toBe("err");
  expect(odd({ result: "confirmed", checked_at: "yesterday" })).toBe("err");
  expect(
    odd({
      result: "confirmed",
      checked_at: "2026-12-06T15:10:00+09:00",
      key: "x",
    }),
  ).toBe("err");
});
