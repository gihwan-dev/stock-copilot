export const PLATFORM_FILE_ALLOWLIST = [
  "src/shared/platform/index.ts",
  "src/shared/platform/input.ts",
  "src/shared/platform/canvasTheme.ts",
  "src/shared/platform/detach.ts",
  "src/shared/platform/quote.ts",
  "src/shared/platform/refetch-pace.ts",
  "src/shared/platform/signal-guide.ts",
  "src/shared/platform/tab-room.ts",
  "src/shared/platform/useCoreEvent.ts",
  "src/shared/platform/useDocumentTitle.ts",
];

export const IPC_TESTING_FILE_ALLOWLIST = [
  "src/shared/ipc/testing/fakes.ts",
  "src/shared/ipc/testing/mockBindings.ts",
  "src/shared/ipc/testing/responses.ts",
];

export const TYPE_PREDICATE_ALLOWLIST = ["src/shared/lib/money.ts"];

export const THROW_ALLOWLIST = ["src/shared/ipc/testing/fakes.ts"];

export const CHART_NUMBER_ALLOWLIST = [
  "src/shared/ds/LineChart.tsx",
  "src/shared/ds/DonutChart.tsx",
  "src/shared/ds/Treemap.tsx",
  "src/shared/ds/CandleChart.tsx",
];

export const RAW_TYPE_ALLOWLIST = [
  "src/shared/ds/testing/overflow.ts",
  "src/shared/ds/testing/overflow-geometry.ts",
  "src/shared/ds/testing/stress.ts",
  "src/shared/ds/Markdown.tsx",
  "src/shared/platform/input.ts",
  "src/shared/platform/canvasTheme.ts",
  "src/shared/lib/brand.ts",
  "src/shared/lib/money.ts",
  "src/shared/lib/format.ts",
  "src/shared/ipc/schema.ts",
  "src/shared/ipc/event-schema.ts",
  "src/shared/ipc/settings-schema.ts",
  "src/shared/ipc/bindings.ts",
];

export const PROMISE_REJECTION_ALLOWLIST = [
  "src/shared/platform/input.ts",
  "src/shared/ipc/call.ts",
  "src/shared/platform/detach.ts",
];

export const MONEY_FILE = "src/shared/lib/money.ts";

export const MONEY_KEY_READERS = [];

export const MESSAGES_FILES = ["src/**/messages.ts"];

export const FILE_PLACEHOLDERS = [".gitkeep"];
