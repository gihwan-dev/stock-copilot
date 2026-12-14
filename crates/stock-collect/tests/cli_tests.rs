#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use application::SecretValue;
    use stock_collect::cli::{CliArgument, CliError, Command, parse_args};
    use stock_collect::env::{CollectEnvVar, EnvReading, EnvSource};
    use stock_collect::exit::CollectExit;
    use stock_collect::run;

    const ID_MARKER: &str = "qzxjMARKERtossid0001vkwp";
    const SECRET_MARKER: &str = "hgfdMARKERtosssecret00002mnbv";
    const DART_MARKER: &str = "ploiMARKERdart000000000003ytre";
    const FRED_MARKER: &str = "wsxcMARKERfred0000000000000004edcr";
    const NOTION_MARKER: &str = "rfvbMARKERnotion00000000000000005tgby";

    struct CountingEnv {
        values: [Option<&'static str>; 5],
        reads: AtomicUsize,
    }

    impl CountingEnv {
        const fn with(values: [Option<&'static str>; 5]) -> Self {
            Self {
                values,
                reads: AtomicUsize::new(0),
            }
        }

        const fn full() -> Self {
            Self::with([
                Some(ID_MARKER),
                Some(SECRET_MARKER),
                Some(DART_MARKER),
                Some(FRED_MARKER),
                Some(NOTION_MARKER),
            ])
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    const fn slot(variable: CollectEnvVar) -> usize {
        match variable {
            CollectEnvVar::TossClientId => 0,
            CollectEnvVar::TossClientSecret => 1,
            CollectEnvVar::DartApiKey => 2,
            CollectEnvVar::FredApiKey => 3,
            CollectEnvVar::NotionToken => 4,
        }
    }

    impl EnvSource for CountingEnv {
        fn read(&self, variable: CollectEnvVar) -> EnvReading {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.values
                .get(slot(variable))
                .copied()
                .flatten()
                .map_or(EnvReading::Unset, |text| {
                    EnvReading::Set(SecretValue::new(text.as_bytes().to_vec()))
                })
        }
    }

    struct Outcome {
        exit: CollectExit,
        stdout: String,
        stderr: String,
    }

    fn arguments(words: &[&str]) -> Vec<CliArgument> {
        words
            .iter()
            .map(|word| CliArgument::new(OsString::from(word)))
            .collect()
    }

    fn execute(words: &[&str], env: &CountingEnv) -> Outcome {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = run(&arguments(words), env, &mut stdout, &mut stderr);
        Outcome {
            exit,
            stdout: String::from_utf8(stdout).expect("stdout utf-8"),
            stderr: String::from_utf8(stderr).expect("stderr utf-8"),
        }
    }

    fn assert_no_marker(outcome: &Outcome) {
        for marker in [
            ID_MARKER,
            SECRET_MARKER,
            DART_MARKER,
            FRED_MARKER,
            NOTION_MARKER,
        ] {
            let head = marker.get(..4).expect("marker head");
            let tail = marker
                .get(marker.len().saturating_sub(4)..)
                .expect("marker tail");
            for text in [&outcome.stdout, &outcome.stderr] {
                assert!(!text.contains(marker), "marker leaked: {text}");
                assert!(!text.contains(head), "marker head leaked: {text}");
                assert!(!text.contains(tail), "marker tail leaked: {text}");
                assert!(
                    !text.contains(&marker.len().to_string()),
                    "marker length leaked: {text}"
                );
            }
        }
    }

    #[test]
    fn no_arguments_and_help_print_korean_usage_and_exit_zero_without_reading_env() {
        for words in [&[][..], &["--help"], &["-h"], &["help"]] {
            let env = CountingEnv::full();
            let outcome = execute(words, &env);
            assert_eq!(outcome.exit, CollectExit::Success, "{words:?}");
            assert_eq!(outcome.exit.status().as_u8(), 0, "{words:?}");
            assert!(outcome.stdout.contains("사용법"), "{}", outcome.stdout);
            assert!(outcome.stdout.contains("stock-collect check-env"));
            assert!(outcome.stdout.contains("STOCK_COLLECT_TOSS_CLIENT_ID"));
            assert!(outcome.stdout.contains("STOCK_COLLECT_TOSS_CLIENT_SECRET"));
            assert!(outcome.stdout.contains("STOCK_COLLECT_NOTION_TOKEN"));
            assert!(outcome.stdout.contains("secret run"));
            assert_eq!(outcome.stderr, "");
            assert_eq!(env.reads(), 0, "{words:?}");
            assert_no_marker(&outcome);
        }
    }

    #[test]
    fn parse_maps_help_forms_and_check_env() {
        assert_eq!(parse_args(&arguments(&[])), Ok(Command::Usage));
        assert_eq!(parse_args(&arguments(&["--help"])), Ok(Command::Usage));
        assert_eq!(parse_args(&arguments(&["-h"])), Ok(Command::Usage));
        assert_eq!(parse_args(&arguments(&["help"])), Ok(Command::Usage));
        assert_eq!(
            parse_args(&arguments(&["check-env"])),
            Ok(Command::CheckEnv)
        );
        assert_eq!(
            parse_args(&arguments(&["check-env", "--help"])),
            Ok(Command::Usage)
        );
    }

    #[test]
    fn check_env_reports_presence_lines_and_succeeds_when_all_set() {
        let env = CountingEnv::full();
        let outcome = execute(&["check-env"], &env);
        assert_eq!(outcome.exit, CollectExit::Success);
        assert_eq!(outcome.exit.status().as_u8(), 0);
        for line in [
            "STOCK_COLLECT_TOSS_CLIENT_ID (필수): 있음",
            "STOCK_COLLECT_TOSS_CLIENT_SECRET (필수): 있음",
            "STOCK_COLLECT_DART_API_KEY (선택): 있음",
            "STOCK_COLLECT_FRED_API_KEY (선택): 있음",
            "STOCK_COLLECT_NOTION_TOKEN (2단계부터 필수): 있음",
        ] {
            assert!(
                outcome.stdout.lines().any(|actual| actual.trim() == line),
                "missing line {line}:\n{}",
                outcome.stdout
            );
        }
        assert_eq!(outcome.stderr, "");
        assert_no_marker(&outcome);
    }

    #[test]
    fn check_env_output_depends_only_on_presence_not_on_values() {
        let first = execute(&["check-env"], &CountingEnv::full());
        let second = execute(
            &["check-env"],
            &CountingEnv::with([
                Some("a"),
                Some("other-secret-of-a-very-different-length-1234567890"),
                Some("d"),
                Some("ffffffffffffffffffffffffffffffffffffffffffffffffffff"),
                Some("n"),
            ]),
        );
        assert_eq!(first.exit, second.exit);
        assert_eq!(first.stdout, second.stdout);
        assert_eq!(first.stderr, second.stderr);
        let missing_first = execute(
            &["check-env"],
            &CountingEnv::with([Some(ID_MARKER), None, None, Some(FRED_MARKER), None]),
        );
        let missing_second = execute(
            &["check-env"],
            &CountingEnv::with([Some("x"), None, None, Some("y"), None]),
        );
        assert_eq!(missing_first.exit, missing_second.exit);
        assert_eq!(missing_first.stdout, missing_second.stdout);
        assert_eq!(missing_first.stderr, missing_second.stderr);
        assert_no_marker(&missing_first);
    }

    #[test]
    fn check_env_fails_with_dedicated_code_when_a_required_value_is_missing() {
        for values in [
            [None, Some(SECRET_MARKER), None, None, None],
            [Some(ID_MARKER), None, None, None, None],
            [
                None,
                None,
                Some(DART_MARKER),
                Some(FRED_MARKER),
                Some(NOTION_MARKER),
            ],
        ] {
            let outcome = execute(&["check-env"], &CountingEnv::with(values));
            assert_eq!(outcome.exit, CollectExit::RequiredEnvMissing);
            let code = outcome.exit.status().as_u8();
            assert_ne!(code, 0);
            assert_ne!(code, CollectExit::UsageError.status().as_u8());
            assert_ne!(code, CollectExit::OutputFailed.status().as_u8());
            assert_ne!(outcome.stderr, "");
            assert_no_marker(&outcome);
        }
        let outcome = execute(
            &["check-env"],
            &CountingEnv::with([None, Some(SECRET_MARKER), Some(DART_MARKER), None, None]),
        );
        assert!(
            outcome
                .stdout
                .lines()
                .any(|line| line.trim() == "STOCK_COLLECT_TOSS_CLIENT_ID (필수): 없음"),
            "{}",
            outcome.stdout
        );
        assert!(
            outcome
                .stdout
                .lines()
                .any(|line| line.trim() == "STOCK_COLLECT_FRED_API_KEY (선택): 없음"),
            "{}",
            outcome.stdout
        );
        assert!(outcome.stderr.contains("STOCK_COLLECT_TOSS_CLIENT_ID"));
        assert!(!outcome.stderr.contains("STOCK_COLLECT_TOSS_CLIENT_SECRET"));
    }

    #[test]
    fn optional_and_stage_two_values_do_not_fail_check_env() {
        let outcome = execute(
            &["check-env"],
            &CountingEnv::with([Some(ID_MARKER), Some(SECRET_MARKER), None, None, None]),
        );
        assert_eq!(outcome.exit, CollectExit::Success);
        for line in [
            "STOCK_COLLECT_DART_API_KEY (선택): 없음",
            "STOCK_COLLECT_FRED_API_KEY (선택): 없음",
            "STOCK_COLLECT_NOTION_TOKEN (2단계부터 필수): 없음",
        ] {
            assert!(
                outcome.stdout.lines().any(|actual| actual.trim() == line),
                "missing line {line}:\n{}",
                outcome.stdout
            );
        }
    }

    #[test]
    fn empty_and_whitespace_only_values_count_as_absent() {
        for blank in ["", " ", "\t", "\n", " \t \r\n ", "\u{3000}"] {
            let outcome = execute(
                &["check-env"],
                &CountingEnv::with([Some(blank), Some(SECRET_MARKER), None, None, None]),
            );
            assert_eq!(outcome.exit, CollectExit::RequiredEnvMissing, "{blank:?}");
            assert!(
                outcome
                    .stdout
                    .lines()
                    .any(|line| line.trim() == "STOCK_COLLECT_TOSS_CLIENT_ID (필수): 없음"),
                "{blank:?}: {}",
                outcome.stdout
            );
        }
    }

    #[test]
    fn secret_like_options_are_rejected_without_echo_or_env_reads() {
        let attempts: [&[&str]; 16] = [
            &["--client-secret", SECRET_MARKER],
            &[&format!("--client-secret={SECRET_MARKER}")],
            &["--client-id", ID_MARKER],
            &[&format!("--toss-client-id={ID_MARKER}")],
            &["--client_id", ID_MARKER],
            &["--CLIENT-SECRET", SECRET_MARKER],
            &["--token", NOTION_MARKER],
            &[&format!("--notion-token={NOTION_MARKER}")],
            &["--key", DART_MARKER],
            &[&format!("--dart-api-key={DART_MARKER}")],
            &["--password", SECRET_MARKER],
            &["--secret"],
            &["-k", DART_MARKER],
            &["check-env", "--token", NOTION_MARKER],
            &["check-env", &format!("--fred_api_key={FRED_MARKER}")],
            &["help", "--api-key", DART_MARKER],
        ];
        let owned: Vec<Vec<String>> = attempts
            .iter()
            .map(|words| words.iter().map(|word| String::from(*word)).collect())
            .collect();
        for words in &owned {
            let borrowed: Vec<&str> = words.iter().map(String::as_str).collect();
            assert_eq!(
                parse_args(&arguments(&borrowed)),
                Err(CliError::ForbiddenSecretOption),
                "{borrowed:?}"
            );
            let env = CountingEnv::full();
            let outcome = execute(&borrowed, &env);
            assert_eq!(outcome.exit, CollectExit::UsageError, "{borrowed:?}");
            assert_ne!(outcome.exit.status().as_u8(), 0);
            assert_eq!(outcome.stdout, "");
            assert_ne!(outcome.stderr, "");
            assert_eq!(env.reads(), 0, "{borrowed:?}");
            assert_no_marker(&outcome);
        }
    }

    #[test]
    fn unknown_commands_options_and_extra_arguments_are_rejected() {
        let cases: [(&[&str], CliError); 7] = [
            (&["collect"], CliError::UnknownCommand),
            (&[ID_MARKER], CliError::UnknownCommand),
            (&["--verbose"], CliError::UnknownOption),
            (&["check-env", "--verbose"], CliError::UnknownOption),
            (&["check-env", "extra"], CliError::UnexpectedArgument),
            (&["check-env", SECRET_MARKER], CliError::UnexpectedArgument),
            (&["--help", "check-env"], CliError::UnexpectedArgument),
        ];
        for (words, expected) in cases {
            assert_eq!(parse_args(&arguments(words)), Err(expected), "{words:?}");
            let env = CountingEnv::full();
            let outcome = execute(words, &env);
            assert_eq!(outcome.exit, CollectExit::UsageError, "{words:?}");
            assert_eq!(outcome.stdout, "");
            assert_ne!(outcome.stderr, "");
            assert_eq!(env.reads(), 0);
            assert_no_marker(&outcome);
        }
    }

    #[test]
    fn non_utf8_arguments_are_rejected() {
        let raw = vec![CliArgument::new(OsString::from_vec(vec![0x66, 0xff, 0x6f]))];
        assert_eq!(parse_args(&raw), Err(CliError::NonUtf8Argument));
        let env = CountingEnv::full();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = run(&raw, &env, &mut stdout, &mut stderr);
        assert_eq!(exit, CollectExit::UsageError);
        assert_eq!(stdout, Vec::<u8>::new());
        assert_ne!(stderr, Vec::<u8>::new());
        assert_eq!(env.reads(), 0);
    }

    #[test]
    fn exit_codes_are_distinct() {
        let codes = [
            CollectExit::Success,
            CollectExit::UsageError,
            CollectExit::RequiredEnvMissing,
            CollectExit::OutputFailed,
        ]
        .map(|exit| exit.status().as_u8());
        let distinct: std::collections::BTreeSet<u8> = codes.into_iter().collect();
        assert_eq!(distinct.len(), codes.len(), "{codes:?}");
        assert_eq!(codes.first(), Some(&0));
    }

    #[test]
    fn variable_names_match_the_documented_environment_names() {
        assert_eq!(
            CollectEnvVar::ALL.map(|variable| variable.to_string()),
            [
                "STOCK_COLLECT_TOSS_CLIENT_ID",
                "STOCK_COLLECT_TOSS_CLIENT_SECRET",
                "STOCK_COLLECT_DART_API_KEY",
                "STOCK_COLLECT_FRED_API_KEY",
                "STOCK_COLLECT_NOTION_TOKEN",
            ]
        );
    }

    struct FailingWriter;

    impl std::io::Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("closed"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("closed"))
        }
    }

    #[test]
    fn stdout_failures_become_output_failed() {
        for words in [&["--help"][..], &["check-env"]] {
            let env = CountingEnv::full();
            let mut stderr = Vec::new();
            let exit = run(&arguments(words), &env, &mut FailingWriter, &mut stderr);
            assert_eq!(exit, CollectExit::OutputFailed, "{words:?}");
            let text = String::from_utf8(stderr).expect("utf-8");
            assert!(!text.contains(ID_MARKER));
        }
    }
}
