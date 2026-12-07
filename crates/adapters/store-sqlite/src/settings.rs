use crate::estimates::codec::{
    Decoder, Encoder, invalid, put_appetite, put_ratio, take_appetite, take_ratio,
};
use crate::signals::context_codec::{
    put_hours_permission, put_investor_profile, take_hours_permission, take_investor_profile,
};
use crate::{Database, sql::order_rate as rate_sql, sql::settings as sql};
use application::{SettingsRepository, SystemPortError, WriteCompleted};
use domain::{
    HourlyOrderLimit, InvestorProfile, OrderCount, OrderPermission, ProfileWeight,
    ProposalLifetime, RiskSettings, SavedMarketOrderSetting, SpanSeconds, WeightCaps,
};
use rusqlite::{Connection, OptionalExtension, Transaction};

const PROFILE: &str = "investor_profile";
const RISK: &str = "risk_settings";
const TOSS_SPEC: &str = "toss_spec_hash";
const CURRENT_VERSION: i64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TossSpecHash(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TossSpecHashError {
    InvalidFormat,
}

impl TossSpecHash {
    pub fn try_new(value: &str) -> Result<Self, TossSpecHashError> {
        if value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Ok(Self(value.to_owned()))
        } else {
            Err(TossSpecHashError::InvalidFormat)
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug)]
pub struct SettingsStore<'database> {
    database: &'database Database,
}

impl<'database> SettingsStore<'database> {
    #[must_use]
    pub const fn new(database: &'database Database) -> Self {
        Self { database }
    }

    pub async fn store_toss_spec_hash(
        &self,
        hash: &TossSpecHash,
    ) -> Result<WriteCompleted, SystemPortError> {
        let payload = hash.as_str().to_owned();
        self.database
            .write(move |transaction| put(transaction, TOSS_SPEC, &payload))
            .await
    }

    pub async fn toss_spec_hash(&self) -> Result<Option<TossSpecHash>, SystemPortError> {
        self.database
            .read(|connection| {
                read_current(connection, TOSS_SPEC)?
                    .map(|payload| TossSpecHash::try_new(&payload).map_err(invalid))
                    .transpose()
            })
            .await
    }
}

fn put(
    transaction: &Transaction<'_>,
    name: &str,
    payload: &str,
) -> rusqlite::Result<WriteCompleted> {
    match transaction.execute(
        sql::UPSERT,
        rusqlite::params![name, CURRENT_VERSION, payload],
    )? {
        1 => Ok(WriteCompleted),
        _ => Err(invalid(())),
    }
}

fn upgrade(version: i64, payload: String) -> rusqlite::Result<String> {
    match version {
        CURRENT_VERSION => Ok(payload),
        _ => Err(invalid(())),
    }
}

fn read_current(connection: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    let stored: Option<(i64, String)> = connection
        .query_row(sql::FIND, [name], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    stored
        .map(|(version, payload)| upgrade(version, payload))
        .transpose()
}

fn encode_profile(profile: &InvestorProfile) -> String {
    let mut out = Encoder::new();
    put_investor_profile(&mut out, profile);
    out.finish()
}

fn decode_profile(payload: &str) -> rusqlite::Result<InvestorProfile> {
    let mut input = Decoder::new(payload);
    let profile = take_investor_profile(&mut input)?;
    input.finish()?;
    Ok(profile)
}

const fn order_tag(permission: OrderPermission) -> &'static str {
    match permission {
        OrderPermission::Disabled => "disabled",
        OrderPermission::Enabled => "enabled",
    }
}

const fn market_tag(setting: SavedMarketOrderSetting) -> &'static str {
    match setting {
        SavedMarketOrderSetting::Disabled => "disabled",
        SavedMarketOrderSetting::Enabled => "enabled",
    }
}

fn encode_risk(settings: RiskSettings) -> String {
    let mut out = Encoder::new();
    out.push(order_tag(settings.orders()));
    out.push(market_tag(settings.market_orders()));
    put_hours_permission(&mut out, settings.hours());
    put_ratio(&mut out, settings.weight_caps().instrument_cap().as_ratio());
    put_ratio(
        &mut out,
        settings.weight_caps().instrument_warning().as_ratio(),
    );
    put_ratio(&mut out, settings.weight_caps().sector_cap().as_ratio());
    put_appetite(&mut out, settings.risk_appetite());
    if settings.proposal_lifetime() != ProposalLifetime::default()
        || settings.hourly_order_limit() != HourlyOrderLimit::default()
    {
        out.push_u64(*settings.proposal_lifetime().as_seconds().as_u64());
        out.push_u32(*settings.hourly_order_limit().limit().as_u32());
    }
    out.finish()
}

fn take_weight(input: &mut Decoder<'_>) -> rusqlite::Result<ProfileWeight> {
    ProfileWeight::try_new(take_ratio(input)?).map_err(invalid)
}

fn decode_risk(payload: &str) -> rusqlite::Result<RiskSettings> {
    let mut input = Decoder::new(payload);
    let orders = match input.next()? {
        "disabled" => OrderPermission::Disabled,
        "enabled" => OrderPermission::Enabled,
        _ => return Err(invalid(())),
    };
    let market = match input.next()? {
        "disabled" => SavedMarketOrderSetting::Disabled,
        "enabled" => SavedMarketOrderSetting::Enabled,
        _ => return Err(invalid(())),
    };
    let hours = take_hours_permission(&mut input)?;
    let caps = WeightCaps::try_new(
        take_weight(&mut input)?,
        take_weight(&mut input)?,
        take_weight(&mut input)?,
    )
    .map_err(invalid)?;
    let appetite = take_appetite(&mut input)?;
    let lifetime = if input.is_finished() {
        ProposalLifetime::default()
    } else {
        ProposalLifetime::try_new(SpanSeconds::new(input.next_u64()?)).map_err(invalid)?
    };
    let hourly_limit = if input.is_finished() {
        HourlyOrderLimit::default()
    } else {
        HourlyOrderLimit::try_new(OrderCount::new(input.next_u32()?)).map_err(invalid)?
    };
    input.finish()?;
    Ok(RiskSettings::new(orders, market, hours, caps, appetite)
        .with_proposal_lifetime(lifetime)
        .with_hourly_order_limit(hourly_limit))
}

fn stored_profile(connection: &Connection) -> rusqlite::Result<Option<InvestorProfile>> {
    read_current(connection, PROFILE)?
        .map(|payload| decode_profile(&payload))
        .transpose()
}

fn stored_hourly_limit(connection: &Connection) -> rusqlite::Result<Option<HourlyOrderLimit>> {
    connection
        .query_row(rate_sql::LIMIT, [], |row| row.get::<_, i64>(0))
        .optional()?
        .map(|raw| {
            let count = u32::try_from(raw).map_err(invalid)?;
            HourlyOrderLimit::try_new(OrderCount::new(count)).map_err(invalid)
        })
        .transpose()
}

fn stored_risk(connection: &Connection) -> rusqlite::Result<Option<RiskSettings>> {
    let Some(payload) = read_current(connection, RISK)? else {
        return Ok(None);
    };
    let decoded = decode_risk(&payload)?;
    let synced = match stored_hourly_limit(connection)? {
        Some(limit) => decoded.with_hourly_order_limit(limit),
        None => decoded,
    };
    Ok(Some(synced))
}

fn risk_with_profile(previous: Option<RiskSettings>, profile: &InvestorProfile) -> RiskSettings {
    RiskSettings::new(
        previous.map_or(OrderPermission::Disabled, RiskSettings::orders),
        previous.map_or(
            SavedMarketOrderSetting::Disabled,
            RiskSettings::market_orders,
        ),
        profile.hours_permission().state(),
        profile.weight_caps(),
        profile.risk_appetite(),
    )
    .with_proposal_lifetime(
        previous.map_or_else(ProposalLifetime::default, RiskSettings::proposal_lifetime),
    )
    .with_hourly_order_limit(
        previous.map_or_else(HourlyOrderLimit::default, RiskSettings::hourly_order_limit),
    )
}

fn profile_with_risk(
    previous: Option<&InvestorProfile>,
    settings: RiskSettings,
) -> rusqlite::Result<InvestorProfile> {
    let fallback = InvestorProfile::default();
    let base = previous.unwrap_or(&fallback);
    let mut saved = base.saved_state();
    saved.hours_permission = settings.hours();
    saved.risk_appetite = settings.risk_appetite();
    saved.instrument_cap = settings.weight_caps().instrument_cap().as_ratio();
    saved.instrument_warning = settings.weight_caps().instrument_warning().as_ratio();
    saved.sector_cap = settings.weight_caps().sector_cap().as_ratio();
    InvestorProfile::restore_from_saved_state(saved)
        .map(|restored| restored.with_exclusions(base.exclusions().clone()))
        .map_err(invalid)
}

fn write_profile(
    transaction: &Transaction<'_>,
    profile: &InvestorProfile,
) -> rusqlite::Result<WriteCompleted> {
    let risk = risk_with_profile(stored_risk(transaction)?, profile);
    put(transaction, RISK, &encode_risk(risk))?;
    put(transaction, PROFILE, &encode_profile(profile))
}

fn write_risk(
    transaction: &Transaction<'_>,
    settings: RiskSettings,
) -> rusqlite::Result<WriteCompleted> {
    let profile = profile_with_risk(stored_profile(transaction)?.as_ref(), settings)?;
    put(transaction, PROFILE, &encode_profile(&profile))?;
    put(transaction, RISK, &encode_risk(settings))?;
    if settings.hourly_order_limit() != HourlyOrderLimit::default()
        || stored_hourly_limit(transaction)?.is_some()
    {
        let raw = i64::from(*settings.hourly_order_limit().limit().as_u32());
        match transaction.execute(rate_sql::UPSERT_LIMIT, [raw])? {
            1 => Ok(WriteCompleted),
            _ => Err(invalid(())),
        }
    } else {
        Ok(WriteCompleted)
    }
}

impl SettingsRepository for SettingsStore<'_> {
    async fn store_profile(
        &self,
        profile: &InvestorProfile,
    ) -> Result<WriteCompleted, SystemPortError> {
        let owned = profile.clone();
        self.database
            .write(move |transaction| write_profile(transaction, &owned))
            .await
    }

    async fn profile(&self) -> Result<Option<InvestorProfile>, SystemPortError> {
        self.database.read(stored_profile).await
    }

    async fn store_risk_settings(
        &self,
        settings: &RiskSettings,
    ) -> Result<WriteCompleted, SystemPortError> {
        let owned = *settings;
        self.database
            .write(move |transaction| write_risk(transaction, owned))
            .await
    }

    async fn risk_settings(&self) -> Result<Option<RiskSettings>, SystemPortError> {
        self.database.read(stored_risk).await
    }
}
