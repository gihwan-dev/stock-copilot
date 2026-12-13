import { expect, test } from "vitest";
import { newsSettingsSchema } from "./news-schema";
import { parseContact } from "./schema";
import { responses } from "./testing/responses";

test("the recorded news settings reply matches the news screen schema", () => {
  const parsed = newsSettingsSchema.safeParse(responses.getNewsSettings);
  expect(parsed.success).toBe(true);
  if (!parsed.success) return;
  expect(parsed.data.sources).toHaveLength(14);
  expect(newsSettingsSchema.safeParse(responses.setAliases).success).toBe(true);
});

test("a news reply with an unknown source is refused", () => {
  const [first] = responses.getNewsSettings.sources;
  expect(
    newsSettingsSchema.safeParse({
      ...responses.getNewsSettings,
      sources: [{ ...first, source: "Naver" }],
    }).success,
  ).toBe(false);
});

test.each([
  ["Hong Gildong name@example.com", "Hong Gildong name@example.com"],
  ["HONG GILDONG <name@example.com>", "HONG GILDONG <name@example.com>"],
  ["Hong (name@example.co.kr)", "Hong (name@example.co.kr)"],
  ["me@example.com", "me@example.com"],
  ["<me@example.com>", "<me@example.com>"],
  ["  Hong Gildong name@example.com  ", "Hong Gildong name@example.com"],
  [
    "Team2 me+sec@sub-domain.example.org",
    "Team2 me+sec@sub-domain.example.org",
  ],
])("the SEC contact %j is accepted", (input, stored) => {
  const parsed = parseContact(input);
  expect(parsed).toEqual({ kind: "ok", value: stored });
  const reply = newsSettingsSchema.safeParse({
    ...responses.getNewsSettings,
    sec_contact: stored,
  });
  expect(reply.success && reply.data.sec_contact).toBe(stored);
});

test.each([
  [""],
  ["   "],
  ["Jürgen name@example.com"],
  ["Hong name@exämple.com"],
  ["Hong\tname@example.com"],
  ["Hong\nname@example.com"],
  [`${"H".repeat(245)} me@example.com`],
])("the SEC contact %j is refused as input and as a stored value", (input) => {
  expect(parseContact(input).kind).toBe("err");
  expect(
    newsSettingsSchema.safeParse({
      ...responses.getNewsSettings,
      sec_contact: input,
    }).success,
  ).toBe(false);
});

test.each([
  ["not-an-email"],
  ["Hong Gildong"],
  ["a@example.com b@example.com"],
  ["Hong a@example.com b@example.com"],
  ["123 name@example.com"],
  ["123 user@example.com"],
  ["a'b@example.com"],
  [`${"a".repeat(232)}@example.com`],
  [`${"a".repeat(242)}@example.com`],
  ["Hong name@example"],
  ["Hong name@example.c"],
  ["Hong name@example.123"],
  ["Hong name@-example.com"],
  ["Hong name@example-.com"],
  ["Hong name@example..com"],
  ["Hong na!me@example.com"],
  ["Hong @example.com"],
  ["Hong at@home name@example.com"],
  ["Hong <name@example.com"],
])(
  "the SEC contact %j is refused as input but read back as stored",
  (input) => {
    expect(parseContact(input).kind).toBe("err");
    const reply = newsSettingsSchema.safeParse({
      ...responses.getNewsSettings,
      sec_contact: input,
    });
    expect(reply.success && reply.data.sec_contact).toBe(input);
  },
);

test.each([
  ["  a'b@example.com  ", "a'b@example.com"],
  [`${"H".repeat(241)} me@example.com`, `${"H".repeat(241)} me@example.com`],
])(
  "a stored SEC contact %j keeps the backend trim and byte limits",
  (input, stored) => {
    const reply = newsSettingsSchema.safeParse({
      ...responses.getNewsSettings,
      sec_contact: input,
    });
    expect(reply.success && reply.data.sec_contact).toBe(stored);
    expect(stored.length).toBeLessThanOrEqual(256);
  },
);

test("the SEC contact length limits leave room for the app name prefix", () => {
  const domain = "@example.com";
  const tail = " me@example.com";
  expect(parseContact(`${"a".repeat(243 - domain.length)}${domain}`).kind).toBe(
    "ok",
  );
  expect(parseContact(`${"a".repeat(244 - domain.length)}${domain}`).kind).toBe(
    "err",
  );
  expect(parseContact(`${"H".repeat(256 - tail.length)}${tail}`).kind).toBe(
    "ok",
  );
  expect(parseContact(`${"H".repeat(257 - tail.length)}${tail}`).kind).toBe(
    "err",
  );
});

test("a cleared SEC contact is read back as null", () => {
  const reply = newsSettingsSchema.safeParse({
    ...responses.getNewsSettings,
    sec_contact: null,
  });
  expect(reply.success && reply.data.sec_contact).toBe(null);
});
