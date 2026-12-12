#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;

    use daemon_protocol::{CommandId, CommandScope, ConnectionToken, TokenFormatError};
    use subtle::ConstantTimeEq;

    fn workspace_root() -> PathBuf {
        let exe = testkit::test_executable().expect("test executable");
        exe.ancestors()
            .find(|dir| {
                dir.join("apps/desktop/src-tauri/ipc/commands.txt")
                    .is_file()
            })
            .expect("workspace root with commands.txt")
            .to_path_buf()
    }

    fn wire_name<T: serde::Serialize>(value: &T) -> String {
        serde_json::to_value(value)
            .expect("serialize")
            .as_str()
            .expect("string name")
            .to_owned()
    }

    #[test]
    fn command_ids_match_commands_txt_one_to_one() {
        let text =
            fs::read_to_string(workspace_root().join("apps/desktop/src-tauri/ipc/commands.txt"))
                .expect("commands.txt");
        let listed: BTreeSet<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        let ids: BTreeSet<String> = CommandId::ALL.iter().map(wire_name).collect();
        assert_eq!(ids.len(), CommandId::ALL.len(), "no duplicate ids in ALL");
        assert_eq!(ids, listed, "CommandId names equal commands.txt");
        for name in &listed {
            let parsed: CommandId =
                serde_json::from_value(serde_json::Value::String(name.clone())).expect("parse");
            assert!(CommandId::ALL.contains(&parsed), "{name} is in ALL");
        }
    }

    #[test]
    fn screen_only_commands_are_the_named_five_and_order_approval_goes_to_daemon() {
        let screen: BTreeSet<String> = CommandId::ALL
            .iter()
            .filter(|id| id.scope() == CommandScope::ScreenOnly)
            .map(wire_name)
            .collect();
        let expected: BTreeSet<String> = [
            "app_version",
            "copy_text",
            "get_update_status",
            "open_external",
            "restart_to_update",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(screen, expected, "screen-only commands");
        assert_eq!(
            CommandId::RequestOrderApproval.scope(),
            CommandScope::Daemon,
            "order approval request is handled by the daemon"
        );
    }

    fn constant_time<T: ConstantTimeEq>(left: &T, right: &T) -> bool {
        bool::from(left.ct_eq(right))
    }

    #[test]
    fn token_comparison_goes_through_subtle_constant_time_eq() {
        let first = ConnectionToken::from_bytes([3; 32]);
        let second = ConnectionToken::from_bytes([4; 32]);
        assert!(constant_time(&first, &first.clone()), "subtle says equal");
        assert!(!constant_time(&first, &second), "subtle says different");

        let source =
            fs::read_to_string(workspace_root().join("crates/daemon-protocol/src/token.rs"))
                .expect("token.rs");
        let compact: String = source.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            compact.contains(
                "impl ConstantTimeEq for ConnectionToken { fn ct_eq(&self, other: &Self) -> Choice { self.0.ct_eq(&other.0) } }"
            ),
            "ct_eq compares the raw bytes with subtle"
        );
        assert!(
            compact.contains(
                "impl PartialEq for ConnectionToken { fn eq(&self, other: &Self) -> bool { bool::from(self.ct_eq(other)) } }"
            ),
            "== delegates to ct_eq"
        );
        assert!(
            compact.contains("if bool::from(self.ct_eq(presented)) { TokenCheck::Matched }"),
            "check delegates to ct_eq"
        );
        let lines: Vec<&str> = source.lines().collect();
        let token_struct = lines
            .iter()
            .position(|line| line.starts_with("pub struct ConnectionToken"))
            .expect("struct line");
        assert_eq!(
            lines[token_struct - 1],
            "#[derive(Clone)]",
            "ConnectionToken derives no comparison trait"
        );
    }

    #[test]
    fn token_hex_is_lowercase_64_chars_and_debug_is_redacted() {
        let mut bytes = [0_u8; 32];
        bytes[0] = 0xab;
        bytes[31] = 0x0f;
        let token = ConnectionToken::from_bytes(bytes);
        let hex = token.to_hex();
        assert_eq!(hex.len(), 64, "64 chars");
        assert!(
            hex.starts_with("ab00") && hex.ends_with("000f"),
            "big nibble first: {hex}"
        );
        assert_eq!(
            ConnectionToken::parse_hex(&hex),
            Ok(token.clone()),
            "round trip"
        );
        assert_eq!(
            format!("{token:?}"),
            "ConnectionToken(<redacted>)",
            "redacted"
        );
        assert_eq!(
            ConnectionToken::parse_hex(&hex.to_uppercase()),
            Err(TokenFormatError::NotLowercaseHex),
            "uppercase"
        );
        assert_eq!(
            ConnectionToken::parse_hex(&format!("{}g", hex.get(..63).expect("prefix"))),
            Err(TokenFormatError::NotLowercaseHex),
            "non hex"
        );
        assert_eq!(
            ConnectionToken::parse_hex(hex.get(..62).expect("prefix")),
            Err(TokenFormatError::WrongLength),
            "short"
        );
        assert_eq!(
            ConnectionToken::parse_hex(&format!("{hex}0")),
            Err(TokenFormatError::WrongLength),
            "long"
        );
        let multibyte = format!("{}é", hex.get(..62).expect("prefix"));
        assert_eq!(multibyte.len(), 64, "64 bytes but 63 chars");
        assert_eq!(
            ConnectionToken::parse_hex(&multibyte),
            Err(TokenFormatError::NotLowercaseHex),
            "multibyte char"
        );
    }
}
