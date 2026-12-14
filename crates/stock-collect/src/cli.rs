use std::ffi::OsString;
use std::fmt;

use crate::env::CollectEnvVar;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgument(OsString);

impl CliArgument {
    #[must_use]
    pub const fn new(value: OsString) -> Self {
        Self(value)
    }

    fn word(&self) -> Result<&str, CliError> {
        self.0.to_str().ok_or(CliError::NonUtf8Argument)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Usage,
    CheckEnv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliError {
    UnknownCommand,
    UnknownOption,
    UnexpectedArgument,
    ForbiddenSecretOption,
    NonUtf8Argument,
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownCommand => {
                "알 수 없는 하위 명령입니다. `stock-collect --help`를 확인하세요."
            }
            Self::UnknownOption => "알 수 없는 선택지입니다. `stock-collect --help`를 확인하세요.",
            Self::UnexpectedArgument => {
                "허용되지 않은 인자가 있습니다. `stock-collect --help`를 확인하세요."
            }
            Self::ForbiddenSecretOption => {
                "비밀값은 명령줄 인자로 받지 않습니다. 키체인에 넣은 값을 `secret run <이름>=<환경변수> -- stock-collect …`로 환경 변수에만 넘기세요."
            }
            Self::NonUtf8Argument => "UTF-8로 해석할 수 없는 명령줄 인자가 있습니다.",
        })
    }
}

const SECRET_OPTION_WORDS: [&str; 8] = [
    "secret",
    "token",
    "key",
    "client-id",
    "clientid",
    "password",
    "passwd",
    "credential",
];

const SECRET_SHORT_OPTIONS: [char; 4] = ['k', 's', 't', 'p'];

fn forbidden_secret_option(word: &str) -> Option<CliError> {
    let long = word.strip_prefix("--");
    let short = word.strip_prefix('-').filter(|_rest| long.is_none());
    let short_hit = short
        .and_then(|rest| rest.chars().next())
        .filter(|letter| SECRET_SHORT_OPTIONS.contains(&letter.to_ascii_lowercase()));
    let long_hit = long
        .map(|rest| {
            rest.split_once('=')
                .map_or(rest, |(name, _value)| name)
                .to_lowercase()
                .replace('_', "-")
        })
        .filter(|name| {
            SECRET_OPTION_WORDS
                .iter()
                .any(|needle| name.contains(needle))
        });
    short_hit
        .map(|_letter| CliError::ForbiddenSecretOption)
        .or_else(|| long_hit.map(|_name| CliError::ForbiddenSecretOption))
}

fn help_word(word: &str) -> Option<Command> {
    ["-h", "--help", "help"]
        .contains(&word)
        .then_some(Command::Usage)
}

fn check_env_options(rest: &[&str]) -> Result<Command, CliError> {
    match rest {
        [] => Ok(Command::CheckEnv),
        [single] if ["-h", "--help"].contains(single) => Ok(Command::Usage),
        [first, ..] if first.starts_with('-') => Err(CliError::UnknownOption),
        [_first, ..] => Err(CliError::UnexpectedArgument),
    }
}

pub fn parse_args(arguments: &[CliArgument]) -> Result<Command, CliError> {
    let words = arguments
        .iter()
        .map(CliArgument::word)
        .collect::<Result<Vec<&str>, CliError>>()?;
    if let Some(error) = words.iter().find_map(|word| forbidden_secret_option(word)) {
        return Err(error);
    }
    match words.as_slice() {
        [] => Ok(Command::Usage),
        [head, rest @ ..] => match (help_word(head), rest) {
            (Some(command), []) => Ok(command),
            (Some(_command), [_first, ..]) => Err(CliError::UnexpectedArgument),
            (None, _) if *head == "check-env" => check_env_options(rest),
            (None, _) if head.starts_with('-') => Err(CliError::UnknownOption),
            (None, _) => Err(CliError::UnknownCommand),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage;

impl fmt::Display for Usage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "\
사용법:
  stock-collect
  stock-collect --help
  stock-collect check-env

설명:
  인자 없이 실행하거나 --help로 실행하면 환경 변수와 네트워크에 닿지 않고 이 안내만 출력합니다.
  check-env는 필요한 환경 변수가 있는지 없는지만 알려 줍니다. 값은 출력하지 않습니다.
  비밀값은 명령줄 인자로 받지 않습니다. 맥 키체인에 넣은 값을 secret run으로 이 명령에만 넘깁니다.

환경 변수:
",
        )?;
        for variable in CollectEnvVar::ALL {
            writeln!(
                f,
                "  {variable} ({}) — 키체인 이름 {}",
                variable.requirement(),
                variable.keychain_name()
            )?;
        }
        f.write_str(
            "
실행 예:
  secret run <키체인 이름>=<환경 변수> -- stock-collect check-env",
        )
    }
}
