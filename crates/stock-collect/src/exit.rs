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
}

impl CollectExit {
    #[must_use]
    pub const fn status(self) -> ExitStatusCode {
        ExitStatusCode::new(match self {
            Self::Success => 0,
            Self::UsageError => 2,
            Self::RequiredEnvMissing => 3,
            Self::OutputFailed => 4,
        })
    }
}

impl From<CollectExit> for std::process::ExitCode {
    fn from(exit: CollectExit) -> Self {
        Self::from(exit.status().as_u8())
    }
}
