import {
  parseFreeText,
  type FreeText,
  type ScreenPx,
  type UiText,
} from "./brand";
import { text } from "./messages";
import { makeQuote, type Quote } from "./quote";

export type ContextScopeKind = "frame" | "card" | "item";

export type ContextScopeData = {
  readonly label: FreeText | UiText;
  readonly summary?: FreeText | UiText | undefined;
  readonly scopeKind?: ContextScopeKind | undefined;
};

export type InspectorPoint = {
  readonly x: ScreenPx;
  readonly y: ScreenPx;
};

export type InspectorRect = {
  readonly left: ScreenPx;
  readonly top: ScreenPx;
  readonly width: ScreenPx;
  readonly height: ScreenPx;
};

export type ContextPreview = {
  readonly path: FreeText | UiText;
  readonly snippet?: FreeText | undefined;
};

const pathSeparator = " › ";
const snippetLimit = 64;
const skippedTagNames = new Set(["SVG", "SCRIPT", "STYLE"]);
const blockTagNames = new Set([
  "DIV",
  "P",
  "LI",
  "TR",
  "SECTION",
  "HEADER",
  "H1",
  "H2",
  "H3",
  "H4",
  "BR",
]);

const isSkippedContextTag = (tag: FreeText): "skip" | "keep" =>
  skippedTagNames.has(tag) ? "skip" : "keep";

const joinContextElementText = (
  tag: FreeText,
  chunks: readonly FreeText[],
): FreeText | undefined => {
  const sep = tag === "TR" ? " | " : "";
  const end = blockTagNames.has(tag) ? "\n" : "";
  const parsed = parseFreeText(`${chunks.join(sep)}${end}`);
  return parsed.kind === "ok" ? parsed.value : undefined;
};

const flattenSegment = (value: FreeText | UiText): FreeText | undefined => {
  const parsed = parseFreeText(
    value.replaceAll(/[\p{Cc}\p{Zl}\p{Zp}\s]+/gu, " ").trim(),
  );
  return parsed.kind === "ok" && parsed.value !== "" ? parsed.value : undefined;
};

const composeContextPath = (
  segments: readonly (FreeText | UiText)[],
): FreeText | UiText => {
  const unique = segments
    .flatMap((segment) => {
      const clean = flattenSegment(segment);
      return clean === undefined ? [] : [clean];
    })
    .filter((segment, index, all) => all.indexOf(segment) === index);
  const joined = parseFreeText(unique.join(pathSeparator));
  return joined.kind === "ok" && joined.value !== ""
    ? joined.value
    : text("quote.originScreen", "ko");
};

const normalizeContextBody = (raw: FreeText | UiText): FreeText | undefined => {
  const lines = raw
    .replaceAll("\r\n", "\n")
    .split("\n")
    .map((line) => line.replaceAll(/[\t\f\v ]+/gu, " ").trim())
    .filter((line) => line !== "");
  const parsed = parseFreeText(lines.join("\n"));
  return parsed.kind === "ok" && parsed.value !== "" ? parsed.value : undefined;
};

const buildContextQuote = (
  segments: readonly (FreeText | UiText)[],
  rawBody: FreeText | UiText,
): Quote | undefined => {
  const body = normalizeContextBody(rawBody);
  if (body === undefined) return undefined;
  return makeQuote(composeContextPath(segments), body);
};

const contextSnippet = (raw: FreeText | UiText): FreeText | undefined => {
  const flat = flattenSegment(raw);
  if (flat === undefined) return undefined;
  const points = Array.from(flat);
  const clipped =
    points.length > snippetLimit
      ? `${points
          .slice(0, snippetLimit - 1)
          .join("")
          .trimEnd()}…`
      : flat;
  const parsed = parseFreeText(clipped);
  return parsed.kind === "ok" && parsed.value !== "" ? parsed.value : undefined;
};

const makeContextHit = (
  labels: readonly FreeText[],
  body: FreeText | undefined,
  box: readonly [ScreenPx, ScreenPx, ScreenPx, ScreenPx],
): { readonly box: InspectorRect; readonly preview: ContextPreview } => ({
  box: { left: box[0], top: box[1], width: box[2], height: box[3] },
  preview: {
    path: composeContextPath(labels),
    snippet: body === undefined ? undefined : contextSnippet(body),
  },
});

const isPickerShortcutKey = (key: FreeText, code: FreeText): "yes" | "no" =>
  code === "KeyC" || key.toLowerCase() === "c" ? "yes" : "no";

export const contextTools = {
  composePath: composeContextPath,
  normalizeBody: normalizeContextBody,
  buildQuote: buildContextQuote,
  makeQuote,
  makeHit: makeContextHit,
  snippet: contextSnippet,
  isSkippedTag: isSkippedContextTag,
  joinText: joinContextElementText,
  isPickerKey: isPickerShortcutKey,
} as const;
