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
