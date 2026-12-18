use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use application::SinkTarget;

use crate::env::CollectEnvVar;
use crate::toss_lock::AppStopConfirmation;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionInitOptions {
    pub target: SinkTarget,
    pub config: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionLoadOptions {
    pub target: SinkTarget,
    pub config: Option<PathBuf>,
    pub input: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionLoadFromOptions {
    pub target: SinkTarget,
    pub config: Option<PathBuf>,
    pub folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOptions {
    pub target: SinkTarget,
    pub config: Option<PathBuf>,
    pub toss_dir: Option<PathBuf>,
    pub feeds_dir: Option<PathBuf>,
    pub app_stopped: AppStopConfirmation,
    pub report: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportOptions {
    pub report: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TossOptions {
    pub out_dir: Option<PathBuf>,
    pub app_stopped: AppStopConfirmation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedsOptions {
    pub out_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Usage,
    CheckEnv,
    NotionInit(NotionInitOptions),
    NotionLoad(NotionLoadOptions),
    NotionLoadFrom(NotionLoadFromOptions),
    Toss(TossOptions),
    Feeds(FeedsOptions),
    Sync(SyncOptions),
    Report(ReportOptions),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliError {
    UnknownCommand,
    UnknownOption,
    UnexpectedArgument,
    ForbiddenSecretOption,
    NonUtf8Argument,
    MissingValue,
    DuplicateOption,
    InvalidTarget,
    MissingTarget,
    MissingInput,
    ConflictingInput,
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
            Self::MissingValue => "선택지 뒤에 값이 없습니다. `stock-collect --help`를 확인하세요.",
            Self::DuplicateOption => "같은 선택지를 두 번 줄 수 없습니다.",
            Self::InvalidTarget => "--target에는 data 또는 test만 줄 수 있습니다.",
            Self::MissingTarget => "--target data 또는 --target test가 필요합니다.",
            Self::MissingInput => {
                "notion-load에는 --input <파일.jsonl> 또는 --from <폴더>가 필요합니다."
            }
            Self::ConflictingInput => "--input과 --from은 함께 줄 수 없습니다.",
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

#[derive(Debug, Default)]
struct NotionWords<'words> {
    target: Option<&'words str>,
    config: Option<&'words str>,
    input: Option<&'words str>,
    from: Option<&'words str>,
}

fn put<'words>(slot: &mut Option<&'words str>, value: &'words str) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(CliError::DuplicateOption);
    }
    *slot = Some(value);
    Ok(())
}

fn notion_words<'words>(
    rest: &[&'words str],
    accepts_input: InputOption,
) -> Result<NotionWords<'words>, CliError> {
    let mut words = NotionWords::default();
    let mut index = 0_usize;
    while let Some(word) = rest.get(index).copied() {
        let (name, inline) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        let value = if let Some(given) = inline {
            given
        } else {
            index = index.saturating_add(1);
            rest.get(index).copied().ok_or(CliError::MissingValue)?
        };
        match (name, accepts_input) {
            ("--target", _) => put(&mut words.target, value)?,
            ("--config", _) => put(&mut words.config, value)?,
            ("--input", InputOption::Accepted) => put(&mut words.input, value)?,
            ("--from", InputOption::Accepted) => put(&mut words.from, value)?,
            (other, _) if other.starts_with('-') => return Err(CliError::UnknownOption),
            (_, _) => return Err(CliError::UnexpectedArgument),
        }
        index = index.saturating_add(1);
    }
    Ok(words)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputOption {
    Accepted,
    Refused,
}

fn target(word: Option<&str>) -> Result<SinkTarget, CliError> {
    match word {
        Some("data") => Ok(SinkTarget::Data),
        Some("test") => Ok(SinkTarget::Test),
        Some(_) => Err(CliError::InvalidTarget),
        None => Err(CliError::MissingTarget),
    }
}

fn path(word: Option<&str>) -> Option<PathBuf> {
    word.map(PathBuf::from)
}

fn notion_init(rest: &[&str]) -> Result<Command, CliError> {
    if let [single] = rest
        && ["-h", "--help"].contains(single)
    {
        return Ok(Command::Usage);
    }
    let words = notion_words(rest, InputOption::Refused)?;
    Ok(Command::NotionInit(NotionInitOptions {
        target: target(words.target)?,
        config: path(words.config),
    }))
}

fn notion_load(rest: &[&str]) -> Result<Command, CliError> {
    if let [single] = rest
        && ["-h", "--help"].contains(single)
    {
        return Ok(Command::Usage);
    }
    let words = notion_words(rest, InputOption::Accepted)?;
    let target = target(words.target)?;
    let config = path(words.config);
    match (path(words.input), path(words.from)) {
        (Some(input), None) => Ok(Command::NotionLoad(NotionLoadOptions {
            target,
            config,
            input,
        })),
        (None, Some(folder)) => Ok(Command::NotionLoadFrom(NotionLoadFromOptions {
            target,
            config,
            folder,
        })),
        (Some(_), Some(_)) => Err(CliError::ConflictingInput),
        (None, None) => Err(CliError::MissingInput),
    }
}

#[derive(Debug, Default)]
struct SyncWords<'words> {
    target: Option<&'words str>,
    config: Option<&'words str>,
    toss_dir: Option<&'words str>,
    feeds_dir: Option<&'words str>,
    report: Option<&'words str>,
}

fn sync(rest: &[&str]) -> Result<Command, CliError> {
    if let [single] = rest
        && ["-h", "--help"].contains(single)
    {
        return Ok(Command::Usage);
    }
    let mut words = SyncWords::default();
    let mut app_stopped = AppStopConfirmation::NotProvided;
    let mut index = 0_usize;
    while let Some(word) = rest.get(index).copied() {
        if word == "--app-stopped" {
            app_stopped = match app_stopped {
                AppStopConfirmation::NotProvided => AppStopConfirmation::Confirmed,
                AppStopConfirmation::Confirmed => return Err(CliError::DuplicateOption),
            };
            index = index.saturating_add(1);
            continue;
        }
        let (name, inline) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        let slot = match name {
            "--target" => &mut words.target,
            "--config" => &mut words.config,
            "--toss-dir" => &mut words.toss_dir,
            "--feeds-dir" => &mut words.feeds_dir,
            "--report" => &mut words.report,
            other if other.starts_with('-') => return Err(CliError::UnknownOption),
            _ => return Err(CliError::UnexpectedArgument),
        };
        let value = if let Some(given) = inline {
            given
        } else {
            index = index.saturating_add(1);
            rest.get(index).copied().ok_or(CliError::MissingValue)?
        };
        put(slot, value)?;
        index = index.saturating_add(1);
    }
    Ok(Command::Sync(SyncOptions {
        target: target(words.target)?,
        config: path(words.config),
        toss_dir: path(words.toss_dir),
        feeds_dir: path(words.feeds_dir),
        app_stopped,
        report: path(words.report),
    }))
}

fn report(rest: &[&str]) -> Result<Command, CliError> {
    if let [single] = rest
        && ["-h", "--help"].contains(single)
    {
        return Ok(Command::Usage);
    }
    let mut chosen = None;
    let mut index = 0_usize;
    while let Some(word) = rest.get(index).copied() {
        let (name, inline) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        match name {
            "--report" => {}
            other if other.starts_with('-') => return Err(CliError::UnknownOption),
            _ => return Err(CliError::UnexpectedArgument),
        }
        let value = if let Some(given) = inline {
            given
        } else {
            index = index.saturating_add(1);
            rest.get(index).copied().ok_or(CliError::MissingValue)?
        };
        put(&mut chosen, value)?;
        index = index.saturating_add(1);
    }
    Ok(Command::Report(ReportOptions {
        report: path(chosen),
    }))
}

fn toss(rest: &[&str]) -> Result<Command, CliError> {
    if let [single] = rest
        && ["-h", "--help"].contains(single)
    {
        return Ok(Command::Usage);
    }
    let mut out_dir = None;
    let mut app_stopped = AppStopConfirmation::NotProvided;
    let mut index = 0_usize;
    while let Some(word) = rest.get(index).copied() {
        if word == "--app-stopped" {
            app_stopped = match app_stopped {
                AppStopConfirmation::NotProvided => AppStopConfirmation::Confirmed,
                AppStopConfirmation::Confirmed => return Err(CliError::DuplicateOption),
            };
            index = index.saturating_add(1);
            continue;
        }
        let (name, inline) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        let value = if let Some(given) = inline {
            given
        } else {
            index = index.saturating_add(1);
            rest.get(index).copied().ok_or(CliError::MissingValue)?
        };
        match name {
            "--out-dir" => put(&mut out_dir, value)?,
            other if other.starts_with('-') => return Err(CliError::UnknownOption),
            _ => return Err(CliError::UnexpectedArgument),
        }
        index = index.saturating_add(1);
    }
    Ok(Command::Toss(TossOptions {
        out_dir: path(out_dir),
        app_stopped,
    }))
}

fn feeds(rest: &[&str]) -> Result<Command, CliError> {
    if let [single] = rest
        && ["-h", "--help"].contains(single)
    {
        return Ok(Command::Usage);
    }
    let mut out_dir = None;
    let mut index = 0_usize;
    while let Some(word) = rest.get(index).copied() {
        let (name, inline) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        match name {
            "--out-dir" => {}
            other if other.starts_with('-') => return Err(CliError::UnknownOption),
            _ => return Err(CliError::UnexpectedArgument),
        }
        let value = if let Some(given) = inline {
            given
        } else {
            index = index.saturating_add(1);
            rest.get(index).copied().ok_or(CliError::MissingValue)?
        };
        put(&mut out_dir, value)?;
        index = index.saturating_add(1);
    }
    Ok(Command::Feeds(FeedsOptions {
        out_dir: path(out_dir),
    }))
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
            (None, _) if *head == "notion-init" => notion_init(rest),
            (None, _) if *head == "notion-load" => notion_load(rest),
            (None, _) if *head == "toss" => toss(rest),
            (None, _) if *head == "feeds" => feeds(rest),
            (None, _) if *head == "sync" => sync(rest),
            (None, _) if *head == "report" => report(rest),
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
  stock-collect notion-init --target data|test [--config <경로>]
  stock-collect notion-load --target data|test --input <파일.jsonl> [--config <경로>]
  stock-collect notion-load --target data|test --from <폴더> [--config <경로>]
  stock-collect toss [--out-dir <폴더>] [--app-stopped]
  stock-collect feeds [--out-dir <폴더>]
  stock-collect sync --target data|test [--toss-dir <폴더>] [--feeds-dir <폴더>] [--config <경로>] [--app-stopped] [--report <경로>]
  stock-collect report [--report <경로>]

설명:
  인자 없이 실행하거나 --help로 실행하면 환경 변수와 네트워크에 닿지 않고 이 안내만 출력합니다.
  check-env는 필요한 환경 변수가 있는지 없는지만 알려 줍니다. 값은 출력하지 않습니다.
  notion-init은 설정 파일의 상위 페이지 아래에 노션 DB 8개 중 없는 것만 만들고, 거래 내역의 예전 열 이름(체결 시각)은 결제 처리 시각으로 바꿉니다.
  notion-load는 JSONL 레코드를 고유 키로 노션 DB에 적재하고 실행 기록을 한 행 남깁니다.
  notion-load --from은 toss·feeds 출력 폴더에서 노션에 넣는 파일(현재 보유, 보유 스냅샷, 거래 내역, 거래 취소, 일봉, 공시, 뉴스)을 그대로 읽어 한 번에 적재합니다.
  toss는 토스 조회 API로 보유 종목, 계좌, 거래 내역, 보유 종목 일봉, 종목 마스터, 시장 달력을 모아 소스마다 JSONL 파일로 씁니다.
  toss의 기본 출력 폴더는 ~/.local/state/stock-collect/toss이고, 앱·toss-smoke와 같은 토큰 잠금 파일을 잡은 동안에만 토스에 요청합니다.
  잠금 파일로 앱이 꺼진 것을 확인할 수 없으면, 앱을 완전히 끈 뒤 실행마다 --app-stopped를 붙여야 토스에 요청합니다.
  feeds는 앱과 같은 공시(KIND·DART)·언론사 뉴스 RSS·거시 지표(FRED·미 재무부 금리)를 모아 공시·뉴스·거시 JSONL 파일로 씁니다. 공시·뉴스 파일은 notion-load에 그대로 넣을 수 있습니다.
  feeds의 기본 출력 폴더는 ~/.local/state/stock-collect/feeds이고, 이미 쓴 항목은 다시 쓰지 않습니다. DART·FRED 키가 없으면 그 소스만 건너뜁니다(DART는 키 없이 받는 DART RSS로 대신 모읍니다).
  sync는 한 번의 실행으로 toss, feeds, 노션 적재를 차례로 합니다. 토스에서 받은 실제 계좌번호를 메모리에만 두고, 노션에 보낼 글자(키 포함)에 그 번호가 보이면 그 레코드를 보내지 않고 실패로 알립니다.
  sync는 토스 키와 노션 토큰이 모두 있어야 시작합니다. 한 단계가 실패해도 다음 단계는 계속하고, 계좌번호를 확인하지 못하면 노션에는 보내지 않습니다.
  sync는 끝날 때 소스별·노션 DB별 건수와 실패 사유를 담은 실행 보고(JSON)를 ~/.local/state/stock-collect/last_sync.json(또는 --report 경로)에 씁니다. 금액·계좌번호·토큰은 넣지 않습니다.
  report는 환경 변수와 네트워크에 닿지 않고 마지막 실행 보고를 검사해 표준 출력에 냅니다.
  설정 파일 기본 위치는 ~/.config/stock-collect/config.toml이고 [notion] 아래 data_page, test_page를 적습니다.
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
