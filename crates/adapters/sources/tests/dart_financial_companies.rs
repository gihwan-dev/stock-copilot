#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use application::{
        AnnualFundamentals, Clock, DiagnosticEvent, DiagnosticsSink, ExplainedFundamentals,
        ParseDropReason, SecretValue, read_annual_fundamentals_explained,
    };
    use domain::{
        Amount, AmountInput, AnnualFinancials, CalendarDate, CalendarYear, DayNumber, MonthNumber,
        Nanosecond, OffsetSeconds, StatementLayout, Symbol, Timestamp, UnixSeconds, UntrustedText,
    };
    use sources::{
        DartCorpCode, DartCorpCodeMap, DartCorpRecord, DartFundamentalsClient, SourceEndpoint,
        SourceHttpClient, SourceWait,
    };
    use testkit::serve_sequence;

    struct AutoClock(AtomicU64);

    impl Clock for AutoClock {
        fn now(&self) -> Timestamp {
            let elapsed = self.0.load(Ordering::SeqCst).div_euclid(1_000_000_000_u64);
            Timestamp::from_parts(
                UnixSeconds::new(
                    1_796_000_000_i64.saturating_add(i64::try_from(elapsed).expect("초")),
                ),
                Nanosecond::new(0),
                OffsetSeconds::new(0),
            )
            .expect("시각")
        }
    }

    impl SourceWait for AutoClock {
        fn wait(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            let delta = u64::try_from(duration.as_nanos()).expect("나노초");
            self.0.fetch_add(delta, Ordering::SeqCst);
            Box::pin(std::future::ready(()))
        }
    }

    #[derive(Default)]
    struct CaptureSink(RwLock<Vec<DiagnosticEvent>>);

    impl DiagnosticsSink for CaptureSink {
        fn record(&self, event: &DiagnosticEvent) {
            self.0.write().expect("잠금").push(event.clone());
        }
    }

    #[derive(Clone, Copy)]
    enum Codes {
        Kept,
        Dropped,
    }

    struct Sample {
        symbol: &'static str,
        rows: &'static str,
        shares: &'static str,
        common_shares: &'static str,
    }

    #[derive(Clone, Copy)]
    struct Expected {
        latest: [&'static str; 4],
        previous: [&'static str; 4],
    }

    struct Reading {
        explained: ExplainedFundamentals,
        wires: Vec<String>,
        unmapped: usize,
    }

    const NO_DATA: &str = r#"{"status":"013","message":"조회된 데이타가 없습니다."}"#;

    fn now() -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(1_796_000_000),
            Nanosecond::new(0),
            OffsetSeconds::new(32_400),
        )
        .expect("시각")
    }

    fn date(year: i32, month: u8, day: u8) -> CalendarDate {
        CalendarDate::from_parts(
            CalendarYear::new(year),
            MonthNumber::new(month),
            DayNumber::new(day),
        )
        .expect("날짜")
    }

    fn amount(raw: &str) -> Amount {
        Amount::parse(&AmountInput::new(raw)).expect("금액")
    }

    fn json_http(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn statement_body(rows: &str, codes: Codes) -> String {
        match codes {
            Codes::Kept => rows.to_owned(),
            Codes::Dropped => {
                let mut body: serde_json::Value = serde_json::from_str(rows).expect("응답");
                for row in body["list"].as_array_mut().expect("목록") {
                    row["account_id"] = serde_json::Value::String(String::new());
                }
                body.to_string()
            }
        }
    }

    fn client(port: u16, symbol: &str, sink: &Arc<CaptureSink>) -> DartFundamentalsClient {
        let clock = Arc::new(AutoClock(AtomicU64::new(0)));
        let clock_ref: Arc<dyn Clock> = Arc::<AutoClock>::clone(&clock);
        let wait_ref: Arc<dyn SourceWait> = Arc::<AutoClock>::clone(&clock);
        let shared_sink: Arc<dyn DiagnosticsSink> = Arc::<CaptureSink>::clone(sink);
        let http = Arc::new(
            SourceHttpClient::new(
                SourceEndpoint::local(port).expect("로컬"),
                clock_ref,
                wait_ref,
                None,
            )
            .expect("클라이언트")
            .with_diagnostics(shared_sink),
        );
        DartFundamentalsClient::new(
            http,
            Some(Arc::new(SecretValue::new(b"dart-key".to_vec()))),
            Arc::new(DartCorpCodeMap::from_records(
                vec![DartCorpRecord {
                    corp_code: DartCorpCode::try_new("00688996").expect("법인코드"),
                    corp_name: UntrustedText::try_new("표본 법인").expect("기업명"),
                    corp_eng_name: None,
                    stock_code: Some(Symbol::try_new(symbol).expect("종목")),
                    modify_date: date(2025, 1, 1),
                }],
                0,
            )),
        )
    }

    fn unmapped_count(sink: &CaptureSink) -> usize {
        sink.0
            .read()
            .expect("잠금")
            .iter()
            .filter(|event| {
                if let DiagnosticEvent::ParseDrop(drop) = event {
                    drop.reason == ParseDropReason::UnmappedAccountLabel
                } else {
                    false
                }
            })
            .count()
    }

    fn read_with(symbol: &str, replies: Vec<Vec<u8>>) -> Reading {
        let server = serve_sequence(replies).expect("서버");
        let sink = Arc::new(CaptureSink::default());
        let dart = client(server.port(), symbol, &sink);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("런타임");
        let explained = runtime.block_on(read_annual_fundamentals_explained(
            &dart,
            &Symbol::try_new(symbol).expect("종목"),
            now(),
            None,
        ));
        let wires = server
            .finish()
            .expect("종료")
            .iter()
            .map(|call| String::from_utf8_lossy(call).into_owned())
            .collect();
        Reading {
            explained,
            wires,
            unmapped: unmapped_count(&sink),
        }
    }

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(std::path::Path::new("tests/fixtures/dart_financial").join(name))
            .expect("시험 자료")
    }

    fn read_consolidated(sample: &Sample, rows: &str, codes: Codes) -> Reading {
        read_with(
            sample.symbol,
            vec![
                json_http(&statement_body(rows, codes)),
                json_http(&fixture(sample.shares)),
            ],
        )
    }

    fn financial_year(values: [&str; 4]) -> AnnualFinancials {
        let [total_assets, equity, net_income, operating_income] = values;
        let zero = amount("0");
        AnnualFinancials {
            revenue: zero,
            operating_income: amount(operating_income),
            net_income: amount(net_income),
            total_assets: amount(total_assets),
            equity: amount(equity),
            cash_and_short_inv: zero,
            total_debt: zero,
            operating_cash_flow: zero,
            capital_expenditure: zero,
        }
    }

    fn ready(reading: Reading, symbol: &str) -> (AnnualFundamentals, StatementLayout) {
        let ExplainedFundamentals::Ready(found, layout) = reading.explained else {
            panic!("{symbol}: 채점 입력을 읽어야 한다");
        };
        (*found, layout)
    }

    fn assert_financial_reading(sample: &Sample, codes: Codes, expected: &Expected) {
        let reading = read_consolidated(sample, &fixture(sample.rows), codes);
        let symbol = sample.symbol;
        assert_eq!(reading.wires.len(), 2_usize, "{symbol}");
        assert_eq!(reading.unmapped, 0_usize, "{symbol}");
        let (found, layout) = ready(reading, symbol);
        assert_eq!(layout, StatementLayout::Financial, "{symbol}");
        assert_eq!(found.fiscal_year, CalendarYear::new(2025), "{symbol}");
        assert_eq!(found.latest, financial_year(expected.latest), "{symbol}");
        assert_eq!(
            found.previous,
            financial_year(expected.previous),
            "{symbol}"
        );
        assert_eq!(
            found.shares_outstanding,
            amount(sample.common_shares),
            "{symbol}"
        );
    }

    const KB: Sample = Sample {
        symbol: "105560",
        rows: KB_FINANCIAL,
        shares: KB_FINANCIAL_SHARES,
        common_shares: "358587722",
    };
    const SHINHAN_GROUP: Sample = Sample {
        symbol: "055550",
        rows: SHINHAN,
        shares: SHINHAN_SHARES,
        common_shares: "477157399",
    };
    const LIFE: Sample = Sample {
        symbol: "032830",
        rows: SAMSUNG_LIFE,
        shares: SAMSUNG_LIFE_SHARES,
        common_shares: "179574779",
    };
    const FIRE: Sample = Sample {
        symbol: "000810",
        rows: SAMSUNG_FIRE,
        shares: SAMSUNG_FIRE_SHARES,
        common_shares: "39828296",
    };
    const SECURITIES: Sample = Sample {
        symbol: "006800",
        rows: MIRAE_ASSET,
        shares: MIRAE_ASSET_SHARES,
        common_shares: "436049860",
    };
    const CARD: Sample = Sample {
        symbol: "029780",
        rows: SAMSUNG_CARD,
        shares: SAMSUNG_CARD_SHARES,
        common_shares: "106710695",
    };
    const STATE_BANK: Sample = Sample {
        symbol: "024110",
        rows: IBK,
        shares: IBK_SHARES,
        common_shares: "797425867",
    };
    const HOLDING: Sample = Sample {
        symbol: "071050",
        rows: KOREA_INVESTMENT,
        shares: KOREA_INVESTMENT_SHARES,
        common_shares: "52738513",
    };
    const INSURER: Sample = Sample {
        symbol: "088350",
        rows: HANWHA_LIFE,
        shares: HANWHA_LIFE_SHARES,
        common_shares: "751390250",
    };

    const CODED_EXPECTATIONS: [(&Sample, Expected); 9] = [
        (
            &KB,
            Expected {
                latest: [
                    "797923033000000",
                    "59048211000000",
                    "5833162000000",
                    "8517711000000",
                ],
                previous: [
                    "757845532000000",
                    "57888952000000",
                    "5078221000000",
                    "8045261000000",
                ],
            },
        ),
        (
            &SHINHAN_GROUP,
            Expected {
                latest: [
                    "786013485000000",
                    "57959272000000",
                    "4971561000000",
                    "7023357000000",
                ],
                previous: [
                    "739764256000000",
                    "56053756000000",
                    "4450177000000",
                    "6458670000000",
                ],
            },
        ),
        (
            &LIFE,
            Expected {
                latest: [
                    "350685701000000",
                    "62724296000000",
                    "2302837000000",
                    "2580469000000",
                ],
                previous: [
                    "312218844000000",
                    "36097438000000",
                    "2106839000000",
                    "2499751000000",
                ],
            },
        ),
        (
            &FIRE,
            Expected {
                latest: [
                    "96450389944868",
                    "21257792584430",
                    "2018286152118",
                    "2659143002144",
                ],
                previous: [
                    "87269492540789",
                    "15567056119567",
                    "2073571536369",
                    "2649596688033",
                ],
            },
        ),
        (
            &SECURITIES,
            Expected {
                latest: [
                    "150283930000000",
                    "13303614000000",
                    "1569530000000",
                    "1915104000000",
                ],
                previous: [
                    "137176998000000",
                    "12100353000000",
                    "921609000000",
                    "1188076000000",
                ],
            },
        ),
        (
            &CARD,
            Expected {
                latest: [
                    "32174782000000",
                    "8863284000000",
                    "645923000000",
                    "853695000000",
                ],
                previous: [
                    "29494083000000",
                    "8486181000000",
                    "664593000000",
                    "885421000000",
                ],
            },
        ),
        (
            &STATE_BANK,
            Expected {
                latest: [
                    "500692621000000",
                    "36454735000000",
                    "2711103000000",
                    "3655589000000",
                ],
                previous: [
                    "472219838000000",
                    "33946719000000",
                    "2644524000000",
                    "3594087000000",
                ],
            },
        ),
        (
            &HOLDING,
            Expected {
                latest: [
                    "136161928000000",
                    "12010273000000",
                    "2020435000000",
                    "2345329000000",
                ],
                previous: [
                    "109220199000000",
                    "9650757000000",
                    "1039738000000",
                    "1199724000000",
                ],
            },
        ),
        (
            &INSURER,
            Expected {
                latest: [
                    "178534378000000",
                    "13875234000000",
                    "641310000000",
                    "1147250000000",
                ],
                previous: [
                    "160146432000000",
                    "11817571000000",
                    "737254000000",
                    "1096965000000",
                ],
            },
        ),
    ];

    #[test]
    fn nine_financial_issuers_read_owner_profit_equity_assets_operating_profit_and_common_shares() {
        for (sample, expected) in CODED_EXPECTATIONS {
            assert_financial_reading(sample, Codes::Kept, &expected);
        }
    }

    #[test]
    fn cached_statements_without_standard_codes_still_read_as_the_financial_format() {
        let mut by_name = CODED_EXPECTATIONS;
        for (sample, expected) in &mut by_name {
            if sample.symbol == "055550" {
                expected.latest[2] = "5084519000000";
                expected.previous[2] = "4558170000000";
            }
            if sample.symbol == "006800" {
                expected.latest[2] = "1582916000000";
                expected.previous[2] = "925470000000";
            }
        }
        for (sample, expected) in by_name {
            assert_financial_reading(sample, Codes::Dropped, &expected);
        }
    }

    #[test]
    fn a_bank_without_consolidated_statements_reads_its_separate_statements_as_financial() {
        for codes in [Codes::Kept, Codes::Dropped] {
            let reading = read_with(
                "323410",
                vec![
                    json_http(NO_DATA),
                    json_http(&statement_body(&fixture(KAKAO_BANK_SEPARATE), codes)),
                    json_http(NO_DATA),
                    json_http(&fixture(KAKAO_BANK_SEPARATE_SHARES)),
                ],
            );
            let wires = reading.wires.clone();
            assert_eq!(wires.len(), 4_usize);
            assert!(wires[0].contains("bsns_year=2025&reprt_code=11011&fs_div=CFS"));
            assert!(wires[1].contains("bsns_year=2025&reprt_code=11011&fs_div=OFS"));
            assert!(wires[2].contains("bsns_year=2024&reprt_code=11011&fs_div=CFS"));
            assert!(wires[3].contains("stockTotqySttus"));
            let (found, layout) = ready(reading, "323410");
            assert_eq!(layout, StatementLayout::Financial);
            assert_eq!(
                found.latest,
                financial_year([
                    "76409775000000",
                    "6749866000000",
                    "480280000000",
                    "649371000000"
                ])
            );
            assert_eq!(
                found.previous,
                financial_year([
                    "62805282000000",
                    "6540131000000",
                    "440065000000",
                    "606880000000"
                ])
            );
            assert_eq!(found.shares_outstanding, amount("476479103"));
        }
    }

    struct GeneralAnchor {
        sample: Sample,
        latest: [&'static str; 6],
    }

    const GENERAL_ANCHORS: [GeneralAnchor; 4] = [
        GeneralAnchor {
            sample: Sample {
                symbol: "005380",
                rows: HYUNDAI_MOTOR,
                shares: HYUNDAI_MOTOR_SHARES,
                common_shares: "203109208",
            },
            latest: [
                "186254472000000",
                "11467851000000",
                "10364775000000",
                "368844849000000",
                "115446507000000",
                "-5991270000000",
            ],
        },
        GeneralAnchor {
            sample: Sample {
                symbol: "035720",
                rows: KAKAO,
                shares: KAKAO_SHARES,
                common_shares: "440054497",
            },
            latest: [
                "8099147815086",
                "732036535379",
                "517959587282",
                "27783524545811",
                "11276217552488",
                "1404762595727",
            ],
        },
        GeneralAnchor {
            sample: Sample {
                symbol: "035420",
                rows: NAVER,
                shares: NAVER_SHARES,
                common_shares: "149579777",
            },
            latest: [
                "12035007218975",
                "2208138388720",
                "1818746310015",
                "41084496327318",
                "27581956984245",
                "3095806604677",
            ],
        },
        GeneralAnchor {
            sample: Sample {
                symbol: "377300",
                rows: KAKAO_PAY,
                shares: KAKAO_PAY_SHARES,
                common_shares: "135145150",
            },
            latest: [
                "958371073361",
                "50366676830",
                "55690896351",
                "5339580904646",
                "1900416647054",
                "118619005514",
            ],
        },
    ];

    fn general_reading(
        sample: &Sample,
        rows: &str,
        codes: Codes,
    ) -> (AnnualFundamentals, StatementLayout) {
        let reading = read_consolidated(sample, rows, codes);
        assert_eq!(reading.wires.len(), 2_usize, "{}", sample.symbol);
        ready(reading, sample.symbol)
    }

    fn assert_general_anchor(anchor: &GeneralAnchor, found: &AnnualFundamentals) {
        let symbol = anchor.sample.symbol;
        let [revenue, operating, net, assets, equity, cash_flow] = anchor.latest;
        assert_eq!(found.latest.revenue, amount(revenue), "{symbol}");
        assert_eq!(found.latest.operating_income, amount(operating), "{symbol}");
        assert_eq!(found.latest.net_income, amount(net), "{symbol}");
        assert_eq!(found.latest.total_assets, amount(assets), "{symbol}");
        assert_eq!(found.latest.equity, amount(equity), "{symbol}");
        assert_eq!(
            found.latest.operating_cash_flow,
            amount(cash_flow),
            "{symbol}"
        );
        assert_eq!(
            found.shares_outstanding,
            amount(anchor.sample.common_shares),
            "{symbol}"
        );
    }

    #[test]
    fn general_companies_with_financial_subsidiaries_keep_the_unchanged_general_reading() {
        for anchor in GENERAL_ANCHORS {
            let sample = &anchor.sample;
            let (coded, coded_layout) = general_reading(sample, &fixture(sample.rows), Codes::Kept);
            let (named, named_layout) =
                general_reading(sample, &fixture(sample.rows), Codes::Dropped);
            assert_eq!(coded_layout, StatementLayout::General, "{}", sample.symbol);
            assert_eq!(named_layout, StatementLayout::General, "{}", sample.symbol);
            assert_eq!(coded, named, "{}", sample.symbol);
            assert_general_anchor(&anchor, &coded);
        }
    }

    #[test]
    fn an_uncoded_payment_company_with_an_added_fee_line_stays_general() {
        let [_, _, _, pay] = GENERAL_ANCHORS;
        let mut body: serde_json::Value =
            serde_json::from_str(&fixture(pay.sample.rows)).expect("응답");
        body["list"]
            .as_array_mut()
            .expect("목록")
            .push(serde_json::json!({
                "sj_div": "CIS",
                "account_id": "",
                "account_nm": "수수료수익",
                "thstrm_amount": "610000000000",
                "frmtrm_amount": "540000000000",
                "currency": "KRW"
            }));
        let rows = body.to_string();
        let (named, layout) = general_reading(&pay.sample, &rows, Codes::Dropped);
        assert_eq!(layout, StatementLayout::General);
        assert_general_anchor(&pay, &named);
    }

    const KB_FINANCIAL: &str = "acnt-105560.json";
    const KB_FINANCIAL_SHARES: &str = "shares-105560.json";
    const SHINHAN: &str = "acnt-055550.json";
    const SHINHAN_SHARES: &str = "shares-055550.json";
    const SAMSUNG_LIFE: &str = "acnt-032830.json";
    const SAMSUNG_LIFE_SHARES: &str = "shares-032830.json";
    const SAMSUNG_FIRE: &str = "acnt-000810.json";
    const SAMSUNG_FIRE_SHARES: &str = "shares-000810.json";
    const MIRAE_ASSET: &str = "acnt-006800.json";
    const MIRAE_ASSET_SHARES: &str = "shares-006800.json";
    const SAMSUNG_CARD: &str = "acnt-029780.json";
    const SAMSUNG_CARD_SHARES: &str = "shares-029780.json";
    const IBK: &str = "acnt-024110.json";
    const IBK_SHARES: &str = "shares-024110.json";
    const KOREA_INVESTMENT: &str = "acnt-071050.json";
    const KOREA_INVESTMENT_SHARES: &str = "shares-071050.json";
    const HANWHA_LIFE: &str = "acnt-088350.json";
    const HANWHA_LIFE_SHARES: &str = "shares-088350.json";
    const KAKAO_BANK_SEPARATE: &str = "acnt-323410.json";
    const KAKAO_BANK_SEPARATE_SHARES: &str = "shares-323410.json";
    const HYUNDAI_MOTOR: &str = "acnt-005380.json";
    const HYUNDAI_MOTOR_SHARES: &str = "shares-005380.json";
    const KAKAO: &str = "acnt-035720.json";
    const KAKAO_SHARES: &str = "shares-035720.json";
    const NAVER: &str = "acnt-035420.json";
    const NAVER_SHARES: &str = "shares-035420.json";
    const KAKAO_PAY: &str = "acnt-377300.json";
    const KAKAO_PAY_SHARES: &str = "shares-377300.json";
}
