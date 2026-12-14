fn main() {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let id = std::env::var("STOCK_COLLECT_TOSS_CLIENT_ID");
    let secret = std::env::var("STOCK_COLLECT_TOSS_CLIENT_SECRET");
    let dart = std::env::var("STOCK_COLLECT_DART_API_KEY");
    let fred = std::env::var("STOCK_COLLECT_FRED_API_KEY");
    let notion = std::env::var("STOCK_COLLECT_NOTION_TOKEN");
    core::hint::black_box((arguments, id, secret, dart, fred, notion));
}
