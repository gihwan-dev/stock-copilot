use std::future::{Future, ready};
use std::sync::{Arc, PoisonError, RwLock};

use application::{
    Clock, InstrumentIdIssuer, InstrumentMappingRepository, InstrumentMasterAuthority,
    InstrumentMasterObservation, InstrumentMasterSession, MappingStoreError, MasterNotReady,
    SecretValue, SystemFailure, SystemPort, SystemPortError,
};
use broker_toss::{TokenError, TokenRenewal};
use domain::{
    InstrumentId, InstrumentMappingError, InstrumentMappingRecord, InstrumentSource,
    IssuedInstrumentId, KnownMarket, MappingAssignment, Timestamp,
};

use crate::notion::WallClock;

pub(crate) const fn market_word(market: KnownMarket) -> &'static str {
    match market {
        KnownMarket::Kr => "KR",
        KnownMarket::Us => "US",
    }
}

pub(crate) fn collect_instrument_id(market: &str, symbol: &str) -> Option<InstrumentId> {
    InstrumentId::try_new(&format!("toss-{market}-{symbol}")).ok()
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CollectAuthority;

#[derive(Debug, Clone, Copy)]
pub(crate) struct CollectSession;

#[derive(Debug, Clone, Copy)]
pub(crate) struct CollectIssuer;

impl InstrumentMasterAuthority for CollectAuthority {
    type Session<'a> = CollectSession;

    fn begin(
        &self,
        _market: KnownMarket,
    ) -> impl Future<Output = Result<CollectSession, MasterNotReady>> + Send {
        ready(Ok(CollectSession))
    }
}

impl InstrumentMasterSession for CollectSession {
    fn verify_observation(
        &self,
        _observations: &[InstrumentMasterObservation],
    ) -> impl Future<Output = Result<(), MasterNotReady>> + Send {
        ready(Ok(()))
    }
}

fn uncertain() -> MappingStoreError {
    MappingStoreError::Mapping(InstrumentMappingError::IdentityUncertain)
}

impl InstrumentMappingRepository for CollectSession {
    fn resolve(
        &self,
        source: &InstrumentSource,
    ) -> impl Future<Output = Result<InstrumentId, MappingStoreError>> + Send {
        ready(
            collect_instrument_id(market_word(source.market()), source.symbol().as_str())
                .ok_or_else(uncertain),
        )
    }

    fn lookup(
        &self,
        _source: &InstrumentSource,
    ) -> impl Future<Output = Result<InstrumentMappingRecord, MappingStoreError>> + Send {
        ready(Err(uncertain()))
    }

    fn for_id(
        &self,
        _id: &InstrumentId,
    ) -> impl Future<Output = Result<Vec<InstrumentMappingRecord>, MappingStoreError>> + Send {
        ready(Ok(Vec::new()))
    }

    fn ensure(
        &self,
        _source: &InstrumentSource,
        _candidate: IssuedInstrumentId,
    ) -> impl Future<Output = Result<MappingAssignment, MappingStoreError>> + Send {
        ready(Err(uncertain()))
    }

    fn retire(
        &self,
        _source: &InstrumentSource,
    ) -> impl Future<Output = Result<InstrumentId, MappingStoreError>> + Send {
        ready(Err(MappingStoreError::Mapping(
            InstrumentMappingError::Retired,
        )))
    }
}

impl InstrumentIdIssuer for CollectIssuer {
    fn issue(&self) -> impl Future<Output = Result<IssuedInstrumentId, SystemPortError>> + Send {
        ready(Err(SystemPortError::new(
            SystemPort::Repository,
            SystemFailure::InvalidData,
        )))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct QuietRenewal;

impl TokenRenewal for QuietRenewal {
    fn close(&self) -> impl Future<Output = Result<(), TokenError>> + Send {
        ready(Ok(()))
    }

    fn reconnect(
        &self,
        _token: &SecretValue,
    ) -> impl Future<Output = Result<(), TokenError>> + Send {
        ready(Ok(()))
    }

    fn resubscribe(&self) -> impl Future<Output = Result<(), TokenError>> + Send {
        ready(Ok(()))
    }

    fn reconcile_orders(
        &self,
        _token: &SecretValue,
    ) -> impl Future<Output = Result<(), TokenError>> + Send {
        ready(Ok(()))
    }
}

struct Latest {
    wall: Arc<dyn WallClock>,
    last: RwLock<Timestamp>,
}

#[derive(Clone)]
pub(crate) struct LiveClock(Arc<Latest>);

impl std::fmt::Debug for LiveClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveClock")
    }
}

impl LiveClock {
    pub(crate) fn new(wall: Arc<dyn WallClock>, started: Timestamp) -> Self {
        Self(Arc::new(Latest {
            wall,
            last: RwLock::new(started),
        }))
    }
}

impl Clock for LiveClock {
    fn now(&self) -> Timestamp {
        let mut last = match self.0.last.write() {
            Ok(guard) => guard,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        };
        if let Ok(read) = self.0.wall.read()
            && read > *last
        {
            *last = read;
        }
        *last
    }
}
