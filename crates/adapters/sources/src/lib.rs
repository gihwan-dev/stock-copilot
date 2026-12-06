mod article_reader;
mod dart_corp_map;
mod dart_corporate;
mod dart_disclosures;
mod dart_fundamentals;
mod ecos_series;
mod endpoint;
mod google_news;
mod headers;
mod http;
mod key_check;
mod kind_disclosures;
mod news_rss;
mod public_ip;
mod rate_limiter;
mod registry;
mod rss;
mod sec_xbrl;
mod stock_matching;
mod tracked_disclosures;
mod tracked_news;
mod us_macro;
mod us_sources;

pub use article_reader::{ArticleReadError, ArticleReader};
pub use dart_corp_map::{
    DartCorpCodeMap, DartCorpMapClient, DartCorpReconciliation, DartCorpRecord,
    DartMatchFailureReason, MatchedDartInstrument, UnmatchedDartInstrument, extract_corp_code_xml,
    parse_corp_code_xml,
};
pub use dart_corporate::{
    DartCorporateEndpoint, build_dart_corporate_action_url, parse_dart_convertible_bond_json,
    parse_dart_rights_offering_json, parse_dart_treasury_stock_json,
};
pub use dart_disclosures::{
    DartAmendmentKind, DartCorpClass, DartCorpCode, DartCorrectionGroupKey, DartCorrectionStatus,
    DartDisclosureClient, DartDisclosureEntry, DartDisclosureFeed, DartDisclosurePage,
    group_dart_amendments, parse_correction_info,
};
pub use dart_fundamentals::{
    DartFundamentalsClient, DartReportCode, DartStatementScope, build_dart_fundamentals_url,
    parse_dart_financial_statements,
};
pub use ecos_series::{
    EcosObservation, EcosSeriesSpec, build_ecos_statistic_url, parse_ecos_observations_json,
    redact_ecos_path_key,
};
pub use endpoint::SourceEndpoint;
pub use google_news::{
    GOOGLE_NEWS_RETENTION_SECONDS, GoogleNewsDisplayItem, GoogleNewsFeed, GoogleNewsPruneResult,
    GoogleNewsRetentionStatus, build_google_news_search_url, google_news_retention_status,
    prune_expired_google_news,
};
pub use headers::{
    BROWSER_USER_AGENT, ConditionalValidators, ContactUserAgent, STANDARD_USER_AGENT,
    ValidatorHeader,
};
pub use http::{
    SourceCredential, SourceFetch, SourceFetchOutcome, SourceHttpClient, SourceHttpError,
    SourcePayload, classify_transport, http_error_to_information, http_status_to_error,
    outcome_to_attempt,
};
pub use key_check::{check_dart_key, check_fred_key};
pub use kind_disclosures::{
    CorpCodeCandidate, CorpCodeResolution, CorpNameCodeResolver, DartFallbackCoverage,
    DartRssClient, DomesticDisclosureBatch, DomesticDisclosureCollector, DomesticDisclosureRoute,
    KindCorpMatchFailureReason, KindCorpResolutionReport, KindDisclosureClient,
    KindDisclosureEntry, KindDisclosureFeed, KindFetchWindow, KindMarket, KindParseReport,
    KindRejection, MatchedKindDisclosure, ReceiptCorrespondence, UnmatchedKindDisclosure,
    escape_url, explain_kind_rss, kind_dart_receipt_correspondence, link_shape,
    normalize_corp_name, parse_kind_rss,
};
pub use news_rss::{PressMacroSource, RssNewsFeed};
pub use public_ip::{PublicIpAddress, PublicIpClient, PublicIpEndpoint, PublicIpError};
pub use rate_limiter::{SourceWait, TokioSourceWait};
pub use registry::{
    AiReadSettingPolicy, CredentialRequirement, HostAllowance, HttpDataSource, RateLimitBucket,
    SourceRegistry, SourceSpec,
};
pub use rss::{
    ParsedFeedItem, collapse_whitespace, feed_body_shape, parse_feed, parse_feed_timestamp,
    strip_html_tags,
};
pub use sec_xbrl::{
    XbrlDurationBucket, XbrlPeriodFact, build_sec_companyfacts_url, derive_sec_q4_from_facts,
    parse_sec_flow_concept_facts, parse_sec_form4_xml,
};
pub use stock_matching::{
    MatchDictionaryEntry, MatchNameAmbiguity, MatchNameKind, StockMatcher, TitleMatch,
};
pub use tracked_disclosures::{
    ContactFuture, DartKeySource, DartLatestFeed, MAX_DART_PAGES, SecClientParts, SecContactSource,
    SecTrackedFeed, SecretFuture, kst_date, sec_contact_header,
};
pub use tracked_news::{
    MAX_GOOGLE_SEARCHES, MAX_ITEMS_PER_TARGET, MAX_TRACKED_TARGETS, NewsLinkHints,
    TRACKED_RECENCY_SECONDS, TargetedHeadlines, TrackedNewsFeed, TrackedSearch, TrackedTargets,
    google_query, is_recent, with_alias_searches,
};
pub use us_macro::{
    FredSeries, TreasuryTenor, UsMacroClient, build_fred_observations_url,
    build_treasury_yield_url, parse_fred_observations_json, parse_treasury_yield_xml,
};
pub use us_sources::{
    SecCik, SecCompanyTickerRecord, SecEdgarClient, SecEdgarCurrentAtomFeed,
    SecEdgarSubmissionsFeed, SecFilingEntry, SecTickerCikMap, YahooFinanceFeed,
    build_sec_current_atom_url, build_yahoo_headline_url, parse_company_submissions_json,
    parse_company_tickers_json, parse_sec_current_atom,
};
