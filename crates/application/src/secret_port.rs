use crate::{SecretValue, SystemPortError, WriteCompleted};
use std::future::Future;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKey {
    TossClientId,
    TossClientSecret,
    TossAccessToken,
    DatabaseEncryptionKey,
    AuditHmacKey,
    DartApiKey,
    FredApiKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheckOutcome {
    Confirmed,
    KeyRejected,
    QuotaExceeded,
    RateLimited,
    IpBlocked,
    AccountAction,
    Unreachable,
    ServiceTrouble,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionalMacroSecret {
    BokEcosApiKey,
}

pub trait OptionalSecretStore: Send + Sync {
    fn load_optional(
        &self,
        key: OptionalMacroSecret,
    ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send;
    fn store_optional(
        &self,
        key: OptionalMacroSecret,
        value: SecretValue,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
    fn remove_optional(
        &self,
        key: OptionalMacroSecret,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
}

pub trait SecretStore: Send + Sync {
    fn load(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<Option<SecretValue>, SystemPortError>> + Send;
    fn store(
        &self,
        key: SecretKey,
        value: SecretValue,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
    fn remove(
        &self,
        key: SecretKey,
    ) -> impl Future<Output = Result<WriteCompleted, SystemPortError>> + Send;
}
