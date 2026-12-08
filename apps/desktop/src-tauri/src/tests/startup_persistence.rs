use super::support::ports;
use crate::{
    database::DatabaseStatus,
    ipc::{dashboard_research::DashboardReader, state::ScreenState},
    lifecycle::Lifecycle,
    product_events::UiEventSlot,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tauri::Manager;
use tauri::test::{mock_builder, mock_context, noop_assets};
use testkit_ports::memory::MemoryReply;

fn verify_ready_without_database(handle: &tauri::AppHandle<tauri::test::MockRuntime>) {
    assert_eq!(
        *handle.state::<DatabaseStatus>(),
        DatabaseStatus::NotConfigured
    );
    assert!(handle.try_state::<ScreenState>().is_some());
    assert!(handle.try_state::<DashboardReader>().is_some());
    tauri::async_runtime::block_on(handle.state::<Lifecycle>().shutdown());
    handle
        .get_webview_window("main")
        .expect("주 창")
        .close()
        .expect("창 닫기");
}

#[test]
fn build_app_registers_screen_state_and_dashboard_reader_during_setup() {
    let test_ports = ports();
    test_ports
        .secrets
        .script_load()
        .push(MemoryReply::Return(Ok(None)));
    test_ports
        .settings
        .script_profile()
        .push(MemoryReply::Return(Ok(None)));
    test_ports
        .settings
        .script_risk_settings()
        .push(MemoryReply::Return(Ok(None)));
    test_ports
        .broker_read
        .script_accounts()
        .push(Ok(domain::BrokerAccountRows::try_new(vec![]).expect("계좌")));
    let ui_events = Arc::new(UiEventSlot::<tauri::test::MockRuntime>::default());

    let mut context = mock_context(noop_assets());
    context
        .config_mut()
        .app
        .windows
        .push(tauri::utils::config::WindowConfig::default());

    let app = crate::build_app(
        mock_builder().manage(Arc::clone(&ui_events)),
        test_ports,
        context,
    )
    .expect("조립");

    let checked = Arc::new(AtomicBool::new(false));
    let checked_in_run = Arc::clone(&checked);
    let code = app.run_return(move |handle, event| match event {
        tauri::RunEvent::Ready => {
            verify_ready_without_database(handle);
            checked_in_run.store(true, Ordering::SeqCst);
        }
        tauri::RunEvent::ExitRequested { .. } => {
            assert!(
                handle
                    .state::<Lifecycle>()
                    .outcome()
                    .try_lock()
                    .expect("종료")
                    .is_some()
            );
        }
        tauri::RunEvent::Exit
        | tauri::RunEvent::WindowEvent { .. }
        | tauri::RunEvent::WebviewEvent { .. }
        | tauri::RunEvent::Resumed
        | tauri::RunEvent::MainEventsCleared
        | tauri::RunEvent::Opened { .. }
        | tauri::RunEvent::MenuEvent(_)
        | tauri::RunEvent::Reopen { .. }
        | _ => {}
    });
    assert_eq!(code, 0_i32);
    assert!(checked.load(Ordering::SeqCst));
}
