export const sourceKeys = {
  "kind-disclosure": "source.kind-disclosure",
  "dart-disclosure-api": "source.dart-disclosure-api",
  "dart-disclosure-rss": "source.dart-disclosure-rss",
  "dart-fundamentals": "source.dart-fundamentals",
  "kind-corp-list": "source.kind-corp-list",
  hankyung: "source.hankyung",
  maekyung: "source.maekyung",
  yonhap: "source.yonhap",
  edaily: "source.edaily",
  "segye-finance": "source.segye-finance",
  "google-news": "source.google-news",
  "web-search": "source.web-search",
  "yahoo-finance": "source.yahoo-finance",
  "sec-edgar": "source.sec-edgar",
  "bank-of-korea": "source.bank-of-korea",
  "federal-reserve": "source.federal-reserve",
  "us-treasury": "source.us-treasury",
  fred: "source.fred",
} as const;

export const sourceCodes = [
  "kind-disclosure",
  "dart-disclosure-api",
  "dart-disclosure-rss",
  "dart-fundamentals",
  "kind-corp-list",
  "hankyung",
  "maekyung",
  "yonhap",
  "edaily",
  "segye-finance",
  "google-news",
  "web-search",
  "yahoo-finance",
  "sec-edgar",
  "bank-of-korea",
  "federal-reserve",
  "us-treasury",
  "fred",
] as const;

export const runtimeProblemKeys = {
  "claude-signed-out": "runtime.claude-signed-out",
  "ai-env-tools": "runtime.ai-env-tools",
  "ai-env-mcp-servers": "runtime.ai-env-mcp-servers",
  "ai-env-plugins": "runtime.ai-env-plugins",
  "ai-env-skills": "runtime.ai-env-skills",
  "ai-env-slash-commands": "runtime.ai-env-slash-commands",
  "ai-env-permission-mode": "runtime.ai-env-permission-mode",
  "ai-env-api-key-source": "runtime.ai-env-api-key-source",
  "ai-env-cli-version": "runtime.ai-env-cli-version",
} as const;

export const runtimeProblemCodes = [
  "claude-signed-out",
  "ai-env-tools",
  "ai-env-mcp-servers",
  "ai-env-plugins",
  "ai-env-skills",
  "ai-env-slash-commands",
  "ai-env-permission-mode",
  "ai-env-api-key-source",
  "ai-env-cli-version",
] as const;

export const checkKindKeys = {
  "toss-connection": "check.toss-connection",
  "claude-install": "check.claude-install",
  "claude-login": "check.claude-login",
  "ai-environment": "check.ai-environment",
  "ai-limit": "check.ai-limit",
  "web-model": "check.web-model",
  "order-prerequisite": "check.order-prerequisite",
  "order-reconciliation": "check.order-reconciliation",
} as const;

export const checkKindCodes = [
  "toss-connection",
  "claude-install",
  "claude-login",
  "ai-environment",
  "ai-limit",
  "web-model",
  "order-prerequisite",
  "order-reconciliation",
] as const;

export const checkDetailKeys = {
  healthy: "detail.healthy",
  "toss-key-invalid": "detail.toss-key-invalid",
  "toss-key-permission": "detail.toss-key-permission",
  "toss-account-missing": "detail.toss-account-missing",
  "ip-not-allowed": "detail.ip-not-allowed",
  "toss-key-shared": "detail.toss-key-shared",
  "toss-needs-keys": "detail.toss-needs-keys",
  "claude-missing": "detail.claude-missing",
  "claude-signed-out": "detail.claude-signed-out",
  "ai-env-tools": "detail.ai-env-tools",
  "ai-env-mcp-servers": "detail.ai-env-mcp-servers",
  "ai-env-plugins": "detail.ai-env-plugins",
  "ai-env-skills": "detail.ai-env-skills",
  "ai-env-slash-commands": "detail.ai-env-slash-commands",
  "ai-env-permission-mode": "detail.ai-env-permission-mode",
  "ai-env-api-key-source": "detail.ai-env-api-key-source",
  "ai-env-cli-version": "detail.ai-env-cli-version",
  "ai-limit-waiting": "detail.ai-limit-waiting",
  "web-model-blocked": "detail.web-model-blocked",
  "web-model-retrying": "detail.web-model-retrying",
  "order-risk-notice": "detail.order-risk-notice",
  "order-exchange-setting": "detail.order-exchange-setting",
  "order-dollar-shortage": "detail.order-dollar-shortage",
  "order-reconciliation-mismatched": "detail.order-reconciliation-mismatched",
  "order-reconciliation-incomplete": "detail.order-reconciliation-incomplete",
  "order-reconciliation-failed": "detail.order-reconciliation-failed",
} as const;

export const checkDetailCodes = [
  "healthy",
  "toss-key-invalid",
  "toss-key-permission",
  "toss-account-missing",
  "ip-not-allowed",
  "toss-key-shared",
  "toss-needs-keys",
  "claude-missing",
  "claude-signed-out",
  "ai-env-tools",
  "ai-env-mcp-servers",
  "ai-env-plugins",
  "ai-env-skills",
  "ai-env-slash-commands",
  "ai-env-permission-mode",
  "ai-env-api-key-source",
  "ai-env-cli-version",
  "ai-limit-waiting",
  "web-model-blocked",
  "web-model-retrying",
  "order-risk-notice",
  "order-exchange-setting",
  "order-dollar-shortage",
  "order-reconciliation-mismatched",
  "order-reconciliation-incomplete",
  "order-reconciliation-failed",
] as const;

export const reconciliationIssueKeys = {
  "accepted-but-missing": "reconciliation.accepted-but-missing",
  "content-mismatch": "reconciliation.content-mismatch",
  "unknown-without-broker-order": "reconciliation.unknown-without-broker-order",
} as const;

export const reconciliationIssueCodes = [
  "accepted-but-missing",
  "content-mismatch",
  "unknown-without-broker-order",
] as const;

export const aiTaskKeys = {
  chat: "task.chat",
  "morning-briefing": "task.morning-briefing",
  "intraday-monitoring": "task.intraday-monitoring",
  "closing-review": "task.closing-review",
  "us-market-check": "task.us-market-check",
  estimate: "task.estimate",
  "deep-research": "task.deep-research",
  "candidate-discovery": "task.candidate-discovery",
  "weekly-review": "task.weekly-review",
  "news-classification": "task.news-classification",
  "news-summary": "task.news-summary",
  "web-collection": "task.web-collection",
  "thesis-review": "task.thesis-review",
  "claim-verification": "task.claim-verification",
  "paired-comparison": "task.paired-comparison",
} as const;

export const aiTaskCodes = [
  "chat",
  "morning-briefing",
  "intraday-monitoring",
  "closing-review",
  "us-market-check",
  "estimate",
  "deep-research",
  "candidate-discovery",
  "weekly-review",
  "news-classification",
  "news-summary",
  "web-collection",
  "thesis-review",
  "claim-verification",
  "paired-comparison",
] as const;

export const parseDropExtraSourceKeys = {
  "toss-broker": "parseDropSource.toss-broker",
  "ai-analysis": "parseDropSource.ai-analysis",
} as const;

export const parseDropSourceCodes = [
  ...sourceCodes,
  "toss-broker",
  "ai-analysis",
] as const;

export const parseDropStageKeys = {
  "dart-fundamentals": "parseDropStage.dart-fundamentals",
  "sec-fundamentals": "parseDropStage.sec-fundamentals",
  "quant-inputs": "parseDropStage.quant-inputs",
  "research-inputs": "parseDropStage.research-inputs",
  disclosures: "parseDropStage.disclosures",
  news: "parseDropStage.news",
  "market-candles": "parseDropStage.market-candles",
  "order-history": "parseDropStage.order-history",
  "ai-output-verification": "parseDropStage.ai-output-verification",
} as const;

export const parseDropStageCodes = [
  "dart-fundamentals",
  "sec-fundamentals",
  "quant-inputs",
  "research-inputs",
  "disclosures",
  "news",
  "market-candles",
  "order-history",
  "ai-output-verification",
] as const;

export const parseDropReasonKeys = {
  "unmapped-account-label": "parseDropReason.unmapped-account-label",
  "unparseable-amount": "parseDropReason.unparseable-amount",
  "currency-or-period-mismatch": "parseDropReason.currency-or-period-mismatch",
  "invalid-row-timestamp": "parseDropReason.invalid-row-timestamp",
  "unlinked-issuer": "parseDropReason.unlinked-issuer",
  "missing-required-field": "parseDropReason.missing-required-field",
  "claim-verification-rejected": "parseDropReason.claim-verification-rejected",
  "partial-batch-dropped": "parseDropReason.partial-batch-dropped",
} as const;

export const parseDropReasonCodes = [
  "unmapped-account-label",
  "unparseable-amount",
  "currency-or-period-mismatch",
  "invalid-row-timestamp",
  "unlinked-issuer",
  "missing-required-field",
  "claim-verification-rejected",
  "partial-batch-dropped",
] as const;
