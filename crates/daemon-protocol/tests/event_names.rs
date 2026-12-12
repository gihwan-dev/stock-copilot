#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use daemon_protocol::WireEvent;

    fn wire_name(event: WireEvent) -> String {
        serde_json::to_value(event)
            .expect("serialize")
            .as_str()
            .expect("string name")
            .to_owned()
    }

    #[test]
    fn wire_event_names_are_fixed_at_the_45_ui_events() {
        let expected = [
            "PortfolioSyncRecorded",
            "TransactionsSyncRecorded",
            "PriceUpdated",
            "PriceMoved",
            "DisclosureArrived",
            "NewsActivityIncreased",
            "ProposalCreated",
            "ProposalExpired",
            "ProposalApproved",
            "ProposalRejected",
            "ProposalSkipped",
            "OrderSubmitted",
            "OrderOutcomeUnknown",
            "BrokerConnectionChanged",
            "SettingsChanged",
            "PolicyChanged",
            "OrderSwitchChanged",
            "WatchlistChanged",
            "ThesisUpdated",
            "SelfCheckChanged",
            "MarketSessionChanged",
            "SignalRaised",
            "SignalCleared",
            "EstimateSubmitted",
            "EstimateResolved",
            "ValuationSnapshotTaken",
            "OrderRejected",
            "OrderOutcomeResolved",
            "OrderFilled",
            "OrderCancelled",
            "OrderModified",
            "CollectionFinished",
            "NewsClusterGrew",
            "AiBudgetChanged",
            "AccountSelectionChanged",
            "StoredDataChanged",
            "FxRateUpdated",
            "DisclosureTriggerRecorded",
            "SourceStatusChanged",
            "AiJobFinished",
            "BriefingFinished",
            "AiCommandApplied",
            "AiApprovalRequested",
            "ShowDataStatus",
            "JobActivityChanged",
        ];
        let names: Vec<String> = WireEvent::ALL.into_iter().map(wire_name).collect();
        assert_eq!(names, expected, "WireEvent names and order");
        let unique: BTreeSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), 45, "45 distinct events");
    }
}
