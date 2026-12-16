mod dashboard;
mod dashboard_checks;
mod dashboard_views;
mod endpoint;
mod http;
mod load;
mod outgoing;
mod pace;
mod pages;
mod properties;
mod rows;
mod run_log;
mod schema;
mod sink;
mod tables;
mod wire;

pub use dashboard::{
    DASHBOARD_TITLE, MAX_SUMMARY_LINE_CHARS, MAX_SUMMARY_LINES, PageMade, SUMMARY_MARK,
    SummaryLines, SummaryLinesError,
};
pub use dashboard_views::{VIEW_NAMES, ViewCounts};
pub use endpoint::{EndpointError, NotionEndpoint};
pub use http::{
    BuildError, MAX_RETRY_AFTER, NOTION_VERSION, NotionToken, RATE_LIMIT_RETRIES, SERVER_RETRIES,
    TokenError, VIEWS_NOTION_VERSION,
};
pub use outgoing::{OutgoingText, TextShape, code_shape, label_shape, outgoing_texts};
pub use pace::{PaceClock, REQUEST_INTERVAL, RequestPacer};
pub use properties::{MAX_SELECT_CHARS, MAX_SIGNIFICANT_DIGITS, MAX_TEXT_CHARS};
pub use schema::{
    CASH_PROPERTY, KEY_PROPERTY, LEGACY_CASH_PROPERTY, LEGACY_TRADE_TIME_PROPERTY,
    LEGACY_WEIGHT_PROPERTY, TRADE_TIME_PROPERTY, WEIGHT_PROPERTY, column_names, column_schema,
};
pub use sink::{DashboardPrepared, NotionPageId, NotionPages, NotionSink, PageIdError, PagesError};
pub use wire::MAX_LIST_PAGES;
