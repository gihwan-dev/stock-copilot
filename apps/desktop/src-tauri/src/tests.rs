use tauri::test::{mock_builder, mock_context, noop_assets};

use crate::build_app;
mod app_menu;
mod autostart;
mod briefing_retry;
mod collector;
mod collector_plan;
mod database;
mod e2e_smoke;
mod exit;
mod ipc_contract;
mod key_provision;
mod lifecycle;
mod menu_bar;
mod notifier;
mod order_path;
mod process_cleanup;
mod residency;
mod responsiveness;
mod restart;
mod scheduled_research_wiring;
mod scheduling;
mod silent_drop_corpus;
mod startup;
mod startup_persistence;
mod valuation_backfill;

pub(crate) mod support;

#[test]
fn build_app_builds_empty_app_on_mock_runtime() {
    build_app(
        mock_builder(),
        support::ports(),
        mock_context(noop_assets()),
    )
    .expect("mock runtime builds empty app");
}
