use crate::SystemPortError;
use domain::{AccountId, Portfolio, SyncRecord};
use std::future::Future;

pub trait ReceivedPortfolios: Send + Sync {
    fn latest_received(
        &self,
        account: &AccountId,
    ) -> impl Future<Output = Result<Option<SyncRecord<Portfolio>>, SystemPortError>> + Send;
}
