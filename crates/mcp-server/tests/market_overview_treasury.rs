#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use application::{
        AiRunId, MarketOverviewToolView, OverviewItem, OverviewToolLine, OverviewUnit, ToolName,
        ValueProvenance,
    };
    use domain::{Nanosecond, NumericInput, OffsetSeconds, Ratio, Timestamp, UnixSeconds};
    use mcp_server::{ToolInvocation, ToolRegistry, make_cursor_store, register_market_tools};
    use serde_json::{Map, Value, json};
    use testkit_ports::SteppedClock;
    use testkit_ports::tool_read_fakes::FixedMarketToolReads;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(32_400_i32),
        )
        .expect("ts")
    }

    fn ratio(raw: &str) -> Ratio {
        Ratio::parse(&NumericInput::try_new(raw).expect("input")).expect("ratio")
    }

    fn treasury_line(item: OverviewItem, value: &str, change: &str) -> OverviewToolLine {
        OverviewToolLine {
            item,
            unit: OverviewUnit::YieldPercent,
            value: ratio(value),
            change_rate: Some(ratio(change)),
            provenance: ValueProvenance::Official,
            collected_at: at(1_764_000_100_i64),
        }
    }

    fn invoke_overview(view: MarketOverviewToolView) -> Value {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let reads = Arc::new(FixedMarketToolReads::default().with_overview(Ok(Some(view))));
            let cursors = make_cursor_store(Arc::new(SteppedClock::new(at(1_764_000_000_i64))));
            let mut registry = ToolRegistry::new();
            register_market_tools(&mut registry, &reads, &cursors).expect("register");
            let name = ToolName::try_new("get_market_overview").expect("name");
            let (_spec, tool) = registry.get(&name).expect("tool");
            let run_id = AiRunId::try_new("run-treasury").expect("run");
            let args = Map::new();
            tool.invoke(ToolInvocation {
                run_id: &run_id,
                arguments: &args,
            })
            .await
            .expect("ok")
        })
    }

    #[test]
    fn overview_emits_official_us_treasury_yields_and_clears_not_provided_when_present() {
        let view = MarketOverviewToolView {
            lines: vec![
                OverviewToolLine {
                    item: OverviewItem::Kospi,
                    unit: OverviewUnit::IndexPoints,
                    value: ratio("2600.0"),
                    change_rate: Some(ratio("0.01")),
                    provenance: ValueProvenance::Official,
                    collected_at: at(1_764_000_100_i64),
                },
                treasury_line(OverviewItem::UsTreasury2Y, "4.15", "0.0122"),
                treasury_line(OverviewItem::UsTreasury10Y, "4.42", "-0.0045"),
            ],
            sessions: Vec::new(),
        };
        let output = invoke_overview(view);
        assert_eq!(output["not_provided"], json!([]));
        let pairs: Vec<(&Value, &Value, &Value)> = output["indicators"]
            .as_array()
            .expect("indicators")
            .iter()
            .map(|line| (&line["item"], &line["unit"], &line["provenance"]))
            .collect();
        assert!(pairs.contains(&(
            &json!("us_treasury_2y"),
            &json!("yield_percent"),
            &json!("official")
        )));
        assert!(pairs.contains(&(
            &json!("us_treasury_10y"),
            &json!("yield_percent"),
            &json!("official")
        )));
    }
}
