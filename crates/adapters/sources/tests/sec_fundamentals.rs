#[cfg(test)]
mod tests {
    use std::future::{Future, ready};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use std::time::Duration;

    use application::{
        Clock, DataAvailability, FinancialSource, FinancialUnit, Fundamentals, FundamentalsReading,
        read_annual_fundamentals,
    };
    use domain::{
        Amount, AmountInput, CalendarDate, CalendarYear, DayNumber, MonthNumber, Nanosecond,
        OffsetSeconds, Symbol, Timestamp, UnixSeconds,
    };
    use sources::{
        ContactUserAgent, SecFundamentalsClient, SourceEndpoint, SourceHttpClient, SourceWait,
        parse_sec_company_facts,
    };
    use testkit::serve_sequence;

    struct AutoClock(AtomicU64);

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let secs = 1_796_000_000_i64.saturating_add(
                i64::try_from(
                    self.0
                        .load(Ordering::SeqCst)
                        .checked_div(1_000_000_000)
                        .expect("div"),
                )
                .expect("sec"),
            );
            Timestamp::from_parts(
                UnixSeconds::new(secs),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("ts")
        }
    }

    impl SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("nanos");
            self.0.fetch_add(delta, Ordering::SeqCst);
            Box::pin(ready(()))
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
    }

    fn make_client(port: u16, contact: Option<ContactUserAgent>) -> Arc<SourceHttpClient> {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let shared: Arc<dyn Clock> = Arc::<AutoClock>::clone(&clock);
        Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("endpoint"),
                shared,
                clock,
                contact,
            )
            .expect("client"),
        )
    }

    fn json_response(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn amount(text: &str) -> Amount {
        Amount::parse(&AmountInput::new(text)).expect("amount")
    }

    fn now_2026() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(0),
        )
        .expect("now")
    }

    const TICKERS_JSON: &str = r#"{
        "0": {"cik_str": 1045810, "ticker": "NVDA", "title": "NVIDIA CORP"},
        "1": {"cik_str": 320193, "ticker": "AAPL", "title": "Apple Inc."},
        "2": {"cik_str": 1067983, "ticker": "BRK-B", "title": "BERKSHIRE HATHAWAY INC"}
    }"#;

    const NVDA_FACTS_JSON: &str = r#"{
        "cik": 1045810,
        "facts": {
            "dei": {
                "EntityCommonStockSharesOutstanding": {
                    "units": {
                        "shares": [
                            {"end": "2025-02-21", "val": 24400000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"end": "2024-02-16", "val": 24600000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                }
            },
            "us-gaap": {
                "RevenueFromContractWithCustomerExcludingAssessedTax": {
                    "units": {
                        "USD": [
                            {"start": "2024-01-29", "end": "2025-01-26", "val": 130497000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"start": "2023-01-30", "end": "2024-01-28", "val": 60922000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"},
                            {"start": "2024-10-28", "end": "2025-01-26", "val": 39331000000, "fy": 2025, "fp": "Q4", "form": "10-K", "filed": "2025-02-26"}
                        ]
                    }
                },
                "OperatingIncomeLoss": {
                    "units": {
                        "USD": [
                            {"start": "2024-01-29", "end": "2025-01-26", "val": 81453000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"start": "2023-01-30", "end": "2024-01-28", "val": 32972000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "NetIncomeLoss": {
                    "units": {
                        "USD": [
                            {"start": "2024-01-29", "end": "2025-01-26", "val": 72880000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"start": "2023-01-30", "end": "2024-01-28", "val": 29760000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "Assets": {
                    "units": {
                        "USD": [
                            {"end": "2025-01-26", "val": 111601000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"end": "2024-01-28", "val": 65728000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "StockholdersEquity": {
                    "units": {
                        "USD": [
                            {"end": "2025-01-26", "val": 79327000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"end": "2024-01-28", "val": 42978000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "CashAndCashEquivalentsAtCarryingValue": {
                    "units": {
                        "USD": [
                            {"end": "2025-01-26", "val": 8589000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"end": "2024-01-28", "val": 7280000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "MarketableSecuritiesCurrent": {
                    "units": {
                        "USD": [
                            {"end": "2025-01-26", "val": 34621000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"end": "2024-01-28", "val": 18704000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "LongTermDebtNoncurrent": {
                    "units": {
                        "USD": [
                            {"end": "2025-01-26", "val": 8463000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"end": "2024-01-28", "val": 8459000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "NetCashProvidedByUsedInOperatingActivities": {
                    "units": {
                        "USD": [
                            {"start": "2024-01-29", "end": "2025-01-26", "val": 64089000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"start": "2023-01-30", "end": "2024-01-28", "val": 28090000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                },
                "PaymentsToAcquirePropertyPlantAndEquipment": {
                    "units": {
                        "USD": [
                            {"start": "2024-01-29", "end": "2025-01-26", "val": 3236000000, "fy": 2025, "fp": "FY", "form": "10-K", "filed": "2025-02-26"},
                            {"start": "2023-01-30", "end": "2024-01-28", "val": 1069000000, "fy": 2024, "fp": "FY", "form": "10-K", "filed": "2024-02-21"}
                        ]
                    }
                }
            }
        }
    }"#;

    #[test]
    fn sec_companyfacts_parses_non_december_fiscal_years_and_caches_single_fetch() {
        let parsed = parse_sec_company_facts(NVDA_FACTS_JSON.as_bytes()).expect("parse");
        let fy25 = parsed.get(&2025_i32).expect("2025");
        assert_eq!(fy25.revenue, amount("130497000000"));
        assert_eq!(fy25.cash_and_short_inv, amount("43210000000"));
        assert_eq!(fy25.total_debt, amount("8463000000"));
        assert_eq!(fy25.shares_outstanding, Some(amount("24400000000")));

        let server = serve_sequence(vec![
            json_response(TICKERS_JSON),
            json_response(NVDA_FACTS_JSON),
        ])
        .expect("server");
        let contact = ContactUserAgent::try_new("StockCopilot test@example.com").expect("ua");
        let client = SecFundamentalsClient::new(make_client(server.port(), Some(contact)));
        let nvda = Symbol::try_new("NVDA").expect("NVDA");
        runtime().block_on(async {
            let FundamentalsReading::Ready(annual) =
                read_annual_fundamentals(&client, &nvda, now_2026()).await
            else {
                panic!("미국 연간 재무 수집 성공 기대");
            };
            assert_eq!(*annual.fiscal_year.as_i32(), 2025_i32);
            assert_eq!(annual.latest.revenue, amount("130497000000"));
            assert_eq!(annual.previous.revenue, amount("60922000000"));
            assert_eq!(annual.shares_outstanding, amount("24400000000"));
            let period = CalendarDate::from_parts(
                CalendarYear::new(2025),
                MonthNumber::new(12),
                DayNumber::new(31),
            )
            .expect("date");
            let DataAvailability::Available(fact) =
                client.share_count(&nvda, period).await.expect("shares")
            else {
                panic!("주식수 캐시 히트 기대");
            };
            assert_eq!(fact.unit(), FinancialUnit::Count);
            assert_eq!(fact.source(), FinancialSource::SecEdgar);
        });
        let calls = server.finish().expect("finish");
        assert_eq!(calls.len(), 2_usize);
        let facts_calls = calls
            .iter()
            .filter(|req| String::from_utf8_lossy(req).contains("companyfacts/CIK0001045810.json"))
            .count();
        assert_eq!(facts_calls, 1_usize);
    }

    #[test]
    fn sec_fundamentals_returns_not_configured_without_contact_user_agent() {
        let server = serve_sequence(Vec::new()).expect("server");
        let client = SecFundamentalsClient::new(make_client(server.port(), None));
        let aapl = Symbol::try_new("AAPL").expect("AAPL");
        let period = CalendarDate::from_parts(
            CalendarYear::new(2025),
            MonthNumber::new(12),
            DayNumber::new(31),
        )
        .expect("date");
        runtime().block_on(async {
            assert_eq!(
                client.statements(&aapl, period).await.expect("res"),
                DataAvailability::NotConfigured
            );
            assert_eq!(
                client.share_count(&aapl, period).await.expect("res"),
                DataAvailability::NotConfigured
            );
        });
        assert_eq!(server.finish().expect("finish").len(), 0_usize);
    }
}
