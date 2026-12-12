#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StreamLineBytes(usize);

impl StreamLineBytes {
    pub const AI_CLI_LIMIT: Self = Self(65_536_usize);

    #[must_use]
    pub const fn new(value: usize) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_usize(&self) -> &usize {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamFailureKind {
    LineTooLong,
    MalformedJson,
    EmptyLine,
    UnexpectedShape,
    FieldTooLong,
    InvalidValue,
    OutOfOrder,
    IsolationRegressed,
    PreflightMismatch,
    MissingReply,
    TurnFailed(TurnFailure),
    ProcessEnded(ProcessEnd),
    IdleTimeout,
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFailure {
    Authentication,
    Billing,
    UsageLimit,
    Overloaded,
    InvalidRequest,
    ServerError,
    MaxTurns,
    ExecutionError,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessExitCode(i32);

impl ProcessExitCode {
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_i32(&self) -> &i32 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessSignalNumber(i32);

impl ProcessSignalNumber {
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_i32(&self) -> &i32 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessEnd {
    Code(ProcessExitCode),
    Signal(ProcessSignalNumber),
    KilledAfterGrace,
    StatusUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFailure {
    kind: StreamFailureKind,
    line_bytes: Option<StreamLineBytes>,
}

impl StreamFailure {
    #[must_use]
    pub const fn new(kind: StreamFailureKind) -> Self {
        Self {
            kind,
            line_bytes: None,
        }
    }

    #[must_use]
    pub const fn with_line_bytes(self, bytes: StreamLineBytes) -> Self {
        Self {
            kind: self.kind,
            line_bytes: Some(bytes),
        }
    }

    #[must_use]
    pub const fn kind(&self) -> StreamFailureKind {
        self.kind
    }

    #[must_use]
    pub const fn line_bytes(&self) -> Option<StreamLineBytes> {
        self.line_bytes
    }
}
