use super::is_initialize_result;

#[test]
fn initialize_result_requires_id_zero_and_clean_result_without_sandbox_or_data() {
    assert!(
        is_initialize_result(r#"{"jsonrpc":"2.0","id":0,"result":{"userAgent":"codex/1.0"}}"#),
        "clean id=0 initialize result should match"
    );
    assert!(
        !is_initialize_result(r#"{"jsonrpc":"2.0","id":1,"result":{"userAgent":"codex/1.0"}}"#),
        "non-zero id must not match initialize result"
    );
    assert!(
        !is_initialize_result(
            r#"{"jsonrpc":"2.0","id":0,"result":{"sandbox":{"type":"readOnly"}}}"#
        ),
        "sandbox key alone must disqualify initialize result"
    );
    assert!(
        !is_initialize_result(r#"{"jsonrpc":"2.0","id":0,"result":{"data":[]}}"#),
        "data key alone must disqualify initialize result"
    );
    assert!(
        !is_initialize_result(r#"{"jsonrpc":"2.0","id":0}"#),
        "missing result object must not match"
    );
}
