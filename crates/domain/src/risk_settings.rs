use crate::{
    HourlyOrderLimit, HoursPermissionState, ProposalLifetime, RiskAppetite,
    SavedMarketOrderSetting, WeightCaps,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderPermission {
    Disabled,
    Enabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiskSettings {
    orders: OrderPermission,
    market_orders: SavedMarketOrderSetting,
    hours: HoursPermissionState,
    weight_caps: WeightCaps,
    risk_appetite: RiskAppetite,
    proposal_lifetime: ProposalLifetime,
    hourly_order_limit: HourlyOrderLimit,
}

impl RiskSettings {
    #[must_use]
    pub const fn new(
        orders: OrderPermission,
        market_orders: SavedMarketOrderSetting,
        hours: HoursPermissionState,
        weight_caps: WeightCaps,
        risk_appetite: RiskAppetite,
    ) -> Self {
        Self {
            orders,
            market_orders,
            hours,
            weight_caps,
            risk_appetite,
            proposal_lifetime: ProposalLifetime::default_lifetime(),
            hourly_order_limit: HourlyOrderLimit::default_limit(),
        }
    }
    #[must_use]
    pub const fn with_proposal_lifetime(mut self, proposal_lifetime: ProposalLifetime) -> Self {
        self.proposal_lifetime = proposal_lifetime;
        self
    }
    #[must_use]
    pub const fn with_hourly_order_limit(mut self, hourly_order_limit: HourlyOrderLimit) -> Self {
        self.hourly_order_limit = hourly_order_limit;
        self
    }
    #[must_use]
    pub const fn orders(self) -> OrderPermission {
        self.orders
    }
    #[must_use]
    pub const fn market_orders(self) -> SavedMarketOrderSetting {
        self.market_orders
    }
    #[must_use]
    pub const fn hours(self) -> HoursPermissionState {
        self.hours
    }
    #[must_use]
    pub const fn weight_caps(self) -> WeightCaps {
        self.weight_caps
    }
    #[must_use]
    pub const fn risk_appetite(self) -> RiskAppetite {
        self.risk_appetite
    }
    #[must_use]
    pub const fn proposal_lifetime(self) -> ProposalLifetime {
        self.proposal_lifetime
    }
    #[must_use]
    pub const fn hourly_order_limit(self) -> HourlyOrderLimit {
        self.hourly_order_limit
    }
}
