#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitStatusCode(u8);

impl ExitStatusCode {
    #[must_use]
    pub const fn new(value: u8) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectExit {
    Success,
    UsageError,
    RequiredEnvMissing,
    OutputFailed,
    NotionTokenMissing,
    ConfigInvalid,
    InputInvalid,
    NotionFailed,
    LoadPartiallyFailed,
    RuntimeUnavailable,
    ClockUnavailable,
    TossKeysMissing,
    TossLockUnavailable,
    TossFailed,
    FeedsFailed,
    ReportMissing,
}

impl CollectExit {
    #[must_use]
    pub const fn status(self) -> ExitStatusCode {
        ExitStatusCode::new(match self {
            Self::Success => 0,
            Self::UsageError => 2,
            Self::RequiredEnvMissing => 3,
            Self::OutputFailed => 4,
            Self::NotionTokenMissing | Self::TossKeysMissing => 5,
            Self::ConfigInvalid => 6,
            Self::InputInvalid => 7,
            Self::NotionFailed => 8,
            Self::LoadPartiallyFailed => 9,
            Self::RuntimeUnavailable => 10,
            Self::ClockUnavailable => 11,
            Self::TossLockUnavailable => 12,
            Self::TossFailed => 13,
            Self::FeedsFailed => 14,
            Self::ReportMissing => 15,
        })
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Success => "Success",
            Self::UsageError => "UsageError",
            Self::RequiredEnvMissing => "RequiredEnvMissing",
            Self::OutputFailed => "OutputFailed",
            Self::NotionTokenMissing => "NotionTokenMissing",
            Self::ConfigInvalid => "ConfigInvalid",
            Self::InputInvalid => "InputInvalid",
            Self::NotionFailed => "NotionFailed",
            Self::LoadPartiallyFailed => "LoadPartiallyFailed",
            Self::RuntimeUnavailable => "RuntimeUnavailable",
            Self::ClockUnavailable => "ClockUnavailable",
            Self::TossKeysMissing => "TossKeysMissing",
            Self::TossLockUnavailable => "TossLockUnavailable",
            Self::TossFailed => "TossFailed",
            Self::FeedsFailed => "FeedsFailed",
            Self::ReportMissing => "ReportMissing",
        }
    }

    #[must_use]
    pub const fn meaning(self) -> &'static str {
        match self {
            Self::Success => "성공했습니다.",
            Self::UsageError => "명령줄 사용법이 틀렸습니다.",
            Self::RequiredEnvMissing => "필요한 환경 변수가 없습니다.",
            Self::OutputFailed => "결과를 표준 출력이나 출력 폴더에 기록하지 못했습니다.",
            Self::NotionTokenMissing => "노션 토큰 환경 변수가 없습니다.",
            Self::ConfigInvalid => "설정 파일이나 출력 폴더 위치가 틀렸습니다.",
            Self::InputInvalid => "입력 파일을 읽지 못했거나 형식이 틀렸습니다.",
            Self::NotionFailed => "노션 요청이 실패했습니다.",
            Self::LoadPartiallyFailed => "한 단계 이상에서 일부가 실패했습니다.",
            Self::RuntimeUnavailable => "실행 환경을 준비하지 못했습니다.",
            Self::ClockUnavailable => "시스템 시계를 읽지 못했습니다.",
            Self::TossKeysMissing => "토스 키 환경 변수가 없습니다.",
            Self::TossLockUnavailable => {
                "앱이 꺼진 것을 확인하지 못해 토스에 요청하지 않았습니다(토큰 잠금 확인 불가)."
            }
            Self::TossFailed => "토스 수집이 모든 소스에서 실패했습니다.",
            Self::FeedsFailed => "공시·뉴스·거시 수집이 모든 소스에서 실패했습니다.",
            Self::ReportMissing => "마지막 실행 보고 파일이 없습니다.",
        }
    }
}

impl From<CollectExit> for std::process::ExitCode {
    fn from(exit: CollectExit) -> Self {
        Self::from(exit.status().as_u8())
    }
}
