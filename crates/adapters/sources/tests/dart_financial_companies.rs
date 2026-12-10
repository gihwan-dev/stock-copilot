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

    type SampleRow = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    );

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
        rows: &'static [SampleRow],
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

    fn statement_body(rows: &[SampleRow], codes: Codes) -> String {
        let list: Vec<String> = rows
            .iter()
            .map(|(section, code, name, current, prior)| {
                let kept_code = match codes {
                    Codes::Kept => *code,
                    Codes::Dropped => "",
                };
                format!(
                    r#"{{"sj_div":"{section}","account_id":"{kept_code}","account_nm":"{name}","thstrm_amount":"{current}","frmtrm_amount":"{prior}","currency":"KRW"}}"#
                )
            })
            .collect();
        format!(r#"{{"status":"000","list":[{}]}}"#, list.join(","))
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

    fn read_consolidated(sample: &Sample, rows: &[SampleRow], codes: Codes) -> Reading {
        read_with(
            sample.symbol,
            vec![
                json_http(&statement_body(rows, codes)),
                json_http(sample.shares),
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
        let reading = read_consolidated(sample, sample.rows, codes);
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
                    json_http(&statement_body(KAKAO_BANK_SEPARATE, codes)),
                    json_http(NO_DATA),
                    json_http(KAKAO_BANK_SEPARATE_SHARES),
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
        rows: &[SampleRow],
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
            let (coded, coded_layout) = general_reading(sample, sample.rows, Codes::Kept);
            let (named, named_layout) = general_reading(sample, sample.rows, Codes::Dropped);
            assert_eq!(coded_layout, StatementLayout::General, "{}", sample.symbol);
            assert_eq!(named_layout, StatementLayout::General, "{}", sample.symbol);
            assert_eq!(coded, named, "{}", sample.symbol);
            assert_general_anchor(&anchor, &coded);
        }
    }

    #[test]
    fn an_uncoded_payment_company_with_an_added_fee_line_stays_general() {
        let [_, _, _, pay] = GENERAL_ANCHORS;
        let mut rows = pay.sample.rows.to_vec();
        rows.push(("CIS", "", "수수료수익", "610000000000", "540000000000"));
        let (named, layout) = general_reading(&pay.sample, &rows, Codes::Dropped);
        assert_eq!(layout, StatementLayout::General);
        assert_general_anchor(&pay, &named);
    }

    const KB_FINANCIAL: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금 및 예치금",
            "34776877000000",
            "29869111000000",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "797923033000000",
            "757845532000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "60829989000000",
            "59815181000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업주주지분",
            "59048211000000",
            "57888952000000",
        ),
        (
            "BS",
            "ifrs-full_TreasuryShares",
            "자기주식",
            "1901538000000",
            "1236060000000",
        ),
        (
            "BS",
            "ifrs-full_BondsIssued",
            "사채",
            "80049270000000",
            "76171257000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "462397026000000",
            "435687897000000",
        ),
        (
            "BS",
            "ifrs-full_InsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "56790030000000",
            "55863701000000",
        ),
        (
            "CIS",
            "dart_InsuranceRevenueExpense",
            "보험서비스결과",
            "1303373000000",
            "1649761000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceRevenue",
            "보험수익",
            "11651881000000",
            "11017155000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "영업외손익",
            "-334565000000",
            "-1060014000000",
        ),
        (
            "CIS",
            "-표준계정코드 미사용-",
            "기타영업외손익",
            "-361417000000",
            "-1043130000000",
        ),
        (
            "CIS",
            "-표준계정코드 미사용-",
            "신용손실충당금 반영전 영업이익",
            "10880589000000",
            "10089547000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업주주지분총포괄손익",
            "4878528000000",
            "3419852000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncomeExpense",
            "순수수료손익",
            "4098287000000",
            "3849627000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "5773521000000",
            "5481843000000",
        ),
        (
            "CIS",
            "ifrs-full_InterestRevenueExpense",
            "순이자손익",
            "13073093000000",
            "12826714000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "29156100000000",
            "30491385000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "5840715000000",
            "5028606000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업주주지분순이익",
            "5833162000000",
            "5078221000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "8517711000000",
            "8045261000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말 현금 및 현금성자산",
            "29020564000000",
            "24608867000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "333440000000",
            "337178000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로부터의 현금흐름",
            "4226378000000",
            "4020186000000",
        ),
        (
            "CF",
            "dart_AdjustmentsForIncreaseDecreaseInInsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "13387533000000",
            "11807838000000",
        ),
        (
            "CF",
            "ifrs-full_AdjustmentsForIncreaseDecreaseInDepositsFromCustomers",
            "예수부채",
            "23150126000000",
            "23821056000000",
        ),
        (
            "CF",
            "ifrs-full_InsuranceServiceResult",
            "보험계약관련손익",
            "10823339000000",
            "10922966000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "5840715000000",
            "5028606000000",
        ),
    ];
    const KB_FINANCIAL_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "381,462,103", "distb_stock_co": "358,587,722"}, {"se": "우선주", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "381,462,103", "distb_stock_co": "358,587,722"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const SHINHAN: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금 및 상각후원가측정예치금",
            "39742605000000",
            "40525712000000",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "786013485000000",
            "739764256000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "60372324000000",
            "58821033000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "57959272000000",
            "56053756000000",
        ),
        (
            "BS",
            "ifrs-full_BondsIssued",
            "사채",
            "92991422000000",
            "93765854000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "447648971000000",
            "422781045000000",
        ),
        (
            "BS",
            "ifrs-full_InsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "50471303000000",
            "51124629000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "기타영업외손익",
            "-315573000000",
            "-405756000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "4320358000000",
            "3702863000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncomeExpense",
            "순수수료손익",
            "2921211000000",
            "2714874000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "4564323000000",
            "4295366000000",
        ),
        (
            "CIS",
            "ifrs-full_ImpairmentLossImpairmentGainAndReversalOfImpairmentLossDeterminedInAccordanceWithIFRS9",
            "신용손실충당금 전입액",
            "2002965000000",
            "2013274000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceServiceResult",
            "순보험손익",
            "1055727000000",
            "983166000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceRevenue",
            "보험수익",
            "3364322000000",
            "3116553000000",
        ),
        (
            "CIS",
            "ifrs-full_InterestRevenueExpense",
            "순이자손익",
            "11694456000000",
            "11402302000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "27988801000000",
            "29209338000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "5084519000000",
            "4558170000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "4971561000000",
            "4450177000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "7023357000000",
            "6458670000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말의 현금 및 현금성자산",
            "35295123000000",
            "35247543000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "258659000000",
            "263836000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동순현금흐름",
            "9730881000000",
            "4626299000000",
        ),
        (
            "CF",
            "dart_AdjustmentsForIncreaseDecreaseInInsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "-409819000000",
            "-916060000000",
        ),
        (
            "CF",
            "ifrs-full_AdjustmentsForIncreaseDecreaseInDepositsFromCustomers",
            "예수부채",
            "24093267000000",
            "38873523000000",
        ),
        (
            "CF",
            "dart_AdjustmentsForNonOperatingIncomeExpense",
            "기타영업외손익",
            "-265392000000",
            "-323593000000",
        ),
        (
            "CF",
            "ifrs-full_InsuranceServiceResult",
            "순보험손익",
            "1055727000000",
            "983166000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "5084519000000",
            "4558170000000",
        ),
    ];
    const SHINHAN_SHARES: &str = r#"{"status": "000", "list": [{"se": "의결권 있는\n보통주", "istc_totqy": "485,494,934", "distb_stock_co": "477,157,399"}, {"se": "의결권 없는\n우선주", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "485,494,934", "distb_stock_co": "477,157,399"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "주7)"}]}"#;
    const SAMSUNG_LIFE: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "350685701000000",
            "312218844000000",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "4537833000000",
            "4177972000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "64835318000000",
            "38102682000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업지분",
            "62724296000000",
            "36097438000000",
        ),
        (
            "BS",
            "ifrs-full_InsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "202007098000000",
            "203097476000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "2177176000000",
            "2030986000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "8406565000000",
            "8460953000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "영업외손익",
            "415876000000",
            "313915000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 총포괄손익",
            "27434788000000",
            "-13410642000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceServiceResult",
            "보험서비스결과",
            "981030000000",
            "536631000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceRevenue",
            "일반보험서비스수익",
            "9718551000000",
            "9011262000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익(손실)",
            "2451515000000",
            "2260255000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 당기순이익(손실)",
            "2302837000000",
            "2106839000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "2580469000000",
            "2499751000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "4537833000000",
            "4177972000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "36441000000",
            "24855000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로부터의 현금흐름",
            "5256261000000",
            "4999558000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익(손실)",
            "2451515000000",
            "2260255000000",
        ),
    ];
    const SAMSUNG_LIFE_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "200,000,000", "distb_stock_co": "179,574,779"}, {"se": "우선주", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "200,000,000", "distb_stock_co": "179,574,779"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const SAMSUNG_FIRE: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금및예치금",
            "3417890771409",
            "3107104185506",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "96450389944868",
            "87269492540789",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "21292379956314",
            "15602214746140",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업지분",
            "21257792584430",
            "15567056119567",
        ),
        (
            "BS",
            "ifrs-full_InsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "49049916676666",
            "51787661054843",
        ),
        (
            "CIS",
            "dart_AdditionalImpairmentLossesOfFinancialAssets",
            "신용손실충당금전입액",
            "102076454141",
            "148821986569",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "2371311653539",
            "2251532693274",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 연결당기총포괄손익",
            "6497736422070",
            "135223838108",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceServiceResult",
            "보험손익",
            "1483034088528",
            "1818315960226",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceRevenue",
            "보험수익",
            "18639982044735",
            "17276463586462",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "2020287132255",
            "2076797712983",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 연결당기순이익",
            "2018286152118",
            "2073571536369",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "2659143002144",
            "2649596688033",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말의 현금및현금성자산",
            "2019803576966",
            "1543023515165",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "46175024427",
            "59807154184",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로 인한 현금흐름",
            "3413166155628",
            "3127018161730",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "2020287132255",
            "2076797712983",
        ),
    ];
    const SAMSUNG_FIRE_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "46,011,155", "distb_stock_co": "39,828,296"}, {"se": "우선주", "istc_totqy": "3,099,510", "distb_stock_co": "2,681,220"}, {"se": "합계", "istc_totqy": "49,110,665", "distb_stock_co": "42,509,516"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const MIRAE_ASSET: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "150283930000000",
            "137176998000000",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "1698057000000",
            "1932473000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "13478203000000",
            "12263708000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배주주지분",
            "13303614000000",
            "12100353000000",
        ),
        (
            "BS",
            "ifrs-full_BondsIssued",
            "발행사채",
            "9756730000000",
            "7744289000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "17887144000000",
            "12229684000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "영업외손익",
            "164248000000",
            "36382000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업의 소유주지분",
            "1411060000000",
            "1252560000000",
        ),
        (
            "CIS",
            "dart_AdditionalImpairmentLossesOfFinancialAssets",
            "신용손실충당금전입액",
            "58769000000",
            "47689000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "1582916000000",
            "925470000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업의 소유주지분",
            "1569530000000",
            "921609000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "1915104000000",
            "1188076000000",
        ),
        (
            "CIS",
            "ifrs-full_Revenue",
            "영업수익",
            "29283028000000",
            "22242327000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "1951371000000",
            "1308008000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "6283561000000",
            "5805279000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "1698057000000",
            "1932473000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "44782000000",
            "26886000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로 인한 현금흐름",
            "-6860961000000",
            "-10250279000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "1582916000000",
            "925470000000",
        ),
    ];
    const MIRAE_ASSET_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주\n(미래에셋증권)", "istc_totqy": "567,085,734", "distb_stock_co": "436,049,860"}, {"se": "1우선주\n(미래에셋증권우)", "istc_totqy": "14,075,750", "distb_stock_co": "9,855,790"}, {"se": "2우선주\n(미래에셋증권2우B)", "istc_totqy": "136,678,482", "distb_stock_co": "135,678,482"}, {"se": "합계", "istc_totqy": "717,839,966", "distb_stock_co": "581,584,132"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const SAMSUNG_CARD: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금및예치금",
            "977754000000",
            "1080937000000",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "32174782000000",
            "29494083000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "8863284000000",
            "8486181000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배주주지분",
            "8863284000000",
            "8486181000000",
        ),
        (
            "BS",
            "ifrs-full_BondsIssued",
            "사채",
            "18053189000000",
            "15619335000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "영업외손익",
            "4322000000",
            "2589000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncomeExpense",
            "순수수료손익",
            "847087000000",
            "850488000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "1813781000000",
            "1752340000000",
        ),
        (
            "CIS",
            "ifrs-full_ImpairmentLossImpairmentGainAndReversalOfImpairmentLossDeterminedInAccordanceWithIFRS9",
            "신용손실충당금 전입액",
            "721491000000",
            "690366000000",
        ),
        (
            "CIS",
            "ifrs-full_InterestRevenueExpense",
            "순이자손익",
            "1431929000000",
            "1429967000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "2028939000000",
            "1943450000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "645923000000",
            "664593000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "853695000000",
            "885421000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말현금및현금성자산",
            "814369000000",
            "514227000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "12055000000",
            "6220000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동순현금흐름",
            "-1575026000000",
            "-837748000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "645923000000",
            "664593000000",
        ),
    ];
    const SAMSUNG_CARD_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "115,858,891", "distb_stock_co": "106,710,695"}, {"se": "우선주", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "115,858,891", "distb_stock_co": "106,710,695"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const IBK: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금및예치금",
            "24258895000000",
            "18083041000000",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "500692621000000",
            "472219838000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "36856024000000",
            "34231091000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업 주주지분",
            "36454735000000",
            "33946719000000",
        ),
        (
            "BS",
            "ifrs-full_BondsIssued",
            "사채",
            "203390126000000",
            "193150753000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "168162978000000",
            "158255737000000",
        ),
        (
            "BS",
            "ifrs-full_InsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "7959268000000",
            "7853354000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "영업외손익",
            "9007000000",
            "-26584000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업주주지분 총포괄이익",
            "3148466000000",
            "3063188000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncomeExpense",
            "순수수료손익",
            "431629000000",
            "472055000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "840672000000",
            "863661000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceServiceResult",
            "보험손익",
            "52376000000",
            "29554000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceRevenue",
            "보험수익",
            "117072000000",
            "93466000000",
        ),
        (
            "CIS",
            "ifrs-full_InterestRevenueExpense",
            "순이자손익",
            "7749425000000",
            "7891889000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "17764200000000",
            "18954860000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "2718868000000",
            "2654338000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업주주지분 당기순이익",
            "2711103000000",
            "2644524000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "3655589000000",
            "3594087000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말의 현금 및 현금성자산",
            "22143108000000",
            "16494623000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동순현금흐름",
            "-3022146000000",
            "-19717432000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "2718868000000",
            "2654338000000",
        ),
    ];
    const IBK_SHARES: &str = r#"{"status": "000", "list": [{"se": "의결권 있는 보통주", "istc_totqy": "797,425,869", "distb_stock_co": "797,425,867"}, {"se": "의결권 없는 우선주", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "797,425,869", "distb_stock_co": "797,425,867"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const KOREA_INVESTMENT: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금및예치금",
            "13794085000000",
            "11178132000000",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "136161928000000",
            "109220199000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "12099491000000",
            "9734549000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업주주지분",
            "12010273000000",
            "9650757000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "19809117000000",
            "16138927000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업주주지분총포괄손익",
            "2100807000000",
            "1432212000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "2024352000000",
            "1045869000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업주주지분순손익",
            "2020435000000",
            "1039738000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "2345329000000",
            "1199724000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncomeExpense",
            "순수수료손익",
            "1562245000000",
            "1224875000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "수수료수익",
            "1903313000000",
            "1497827000000",
        ),
        (
            "CIS",
            "ifrs-full_InterestRevenueExpense",
            "순이자손익",
            "1591326000000",
            "1255267000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "4035777000000",
            "3736051000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말현금및현금성자산",
            "3286045000000",
            "3148921000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "15666000000",
            "40453000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동순현금흐름",
            "-7607218000000",
            "-7773511000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "2024352000000",
            "1045869000000",
        ),
    ];
    const KOREA_INVESTMENT_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "55,725,992", "distb_stock_co": "52,738,513"}, {"se": "1종 종류주식", "istc_totqy": "5,858,251", "distb_stock_co": "5,658,251"}, {"se": "합계", "istc_totqy": "61,584,243", "distb_stock_co": "58,396,764"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const HANWHA_LIFE: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "178534378000000",
            "160146432000000",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "3103115000000",
            "2438417000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "16623385000000",
            "14300715000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배주주지분",
            "13875234000000",
            "11817571000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "6537807000000",
            "2057983000000",
        ),
        (
            "BS",
            "ifrs-full_InsuranceContractsIssuedThatAreLiabilities",
            "보험계약부채",
            "113103080000000",
            "113097218000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "4280514000000",
            "3639773000000",
        ),
        (
            "CIS",
            "dart_NonOperatingProfitLoss",
            "영업외손익",
            "-14770000000",
            "76023000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업의 소유주",
            "306026000000",
            "-1776869000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceServiceResult",
            "보험손익",
            "623876000000",
            "834723000000",
        ),
        (
            "CIS",
            "ifrs-full_InsuranceRevenue",
            "보험수익",
            "11509483000000",
            "10565133000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익(손실)",
            "836319000000",
            "866001000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 당기순이익(손실)",
            "641310000000",
            "737254000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "영업이익",
            "1147250000000",
            "1096965000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "3103115000000",
            "2438417000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "188100000000",
            "205573000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동순현금흐름",
            "4377244000000",
            "5428575000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "당기순이익(손실)",
            "836319000000",
            "866001000000",
        ),
    ];
    const HANWHA_LIFE_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "868,530,000", "distb_stock_co": "751,390,250"}, {"se": "우선주", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "868,530,000", "distb_stock_co": "751,390,250"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const KAKAO_BANK_SEPARATE: &[SampleRow] = &[
        (
            "BS",
            "dart_CashAndDuefromBanks",
            "현금및예치금",
            "2113379000000",
            "1855353000000",
        ),
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "76409775000000",
            "62805282000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "6749866000000",
            "6540131000000",
        ),
        (
            "BS",
            "ifrs-full_DepositsFromCustomers",
            "예수부채",
            "68323578000000",
            "54971042000000",
        ),
        (
            "CIS",
            "ifrs-full_FeeAndCommissionIncome",
            "2. 수수료수익",
            "310459000000",
            "301780000000",
        ),
        (
            "CIS",
            "ifrs-full_ImpairmentLossImpairmentGainAndReversalOfImpairmentLossDeterminedInAccordanceWithIFRS9",
            "Ⅲ. 금융자산신용손실충당금전입액",
            "243814000000",
            "270530000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "IX. 당기순이익",
            "480280000000",
            "440065000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossFromOperatingActivities",
            "IV. 영업이익",
            "649371000000",
            "606880000000",
        ),
        (
            "CIS",
            "ifrs-full_Revenue",
            "I. 영업수익",
            "3086291000000",
            "2945621000000",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "1. 이자수익",
            "2456860000000",
            "2399865000000",
        ),
        (
            "CF",
            "ifrs-full_CashAndCashEquivalents",
            "기말 현금및현금성자산",
            "2091153000000",
            "1853945000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "60912000000",
            "26845000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로 인한 현금흐름",
            "6005765000000",
            "841356000000",
        ),
        (
            "CF",
            "ifrs-full_AdjustmentsForIncreaseDecreaseInDepositsFromCustomers",
            "예수부채",
            "13341713000000",
            "7828200000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "IX. 당기순이익",
            "480280000000",
            "440065000000",
        ),
    ];
    const KAKAO_BANK_SEPARATE_SHARES: &str = r#"{"status": "000", "list": [{"se": "의결권 있는 주식", "istc_totqy": "477,011,437", "distb_stock_co": "476,479,103"}, {"se": "의결권 없는 주식", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "477,011,437", "distb_stock_co": "476,479,103"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const HYUNDAI_MOTOR: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "368844849000000",
            "339798429000000",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "18360566000000",
            "19014944000000",
        ),
        (
            "BS",
            "ifrs-full_ShorttermDepositsNotClassifiedAsCashEquivalents",
            "단기금융상품",
            "5857507000000",
            "8473108000000",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "127648237000000",
            "120275933000000",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업소유주지분",
            "115446507000000",
            "109103398000000",
        ),
        (
            "BS",
            "ifrs-full_CurrentPortionOfLongtermBorrowings",
            "유동성장기부채",
            "33761025000000",
            "26742213000000",
        ),
        (
            "BS",
            "ifrs-full_ShorttermBorrowings",
            "단기차입금",
            "10388351000000",
            "9327139000000",
        ),
        (
            "BS",
            "ifrs-full_NoncurrentPortionOfNoncurrentBondsIssued",
            "사채",
            "106900459000000",
            "96134463000000",
        ),
        (
            "BS",
            "ifrs-full_NoncurrentPortionOfNoncurrentLoansReceived",
            "장기차입금",
            "24340003000000",
            "24285545000000",
        ),
        (
            "IS",
            "dart_OperatingIncomeLoss",
            "영업이익",
            "11467851000000",
            "14239592000000",
        ),
        (
            "IS",
            "ifrs-full_CostOfSales",
            "매출원가",
            "152037636000000",
            "139481946000000",
        ),
        (
            "IS",
            "ifrs-full_GrossProfit",
            "매출총이익",
            "34216836000000",
            "35749207000000",
        ),
        (
            "IS",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "10364775000000",
            "13229908000000",
        ),
        (
            "IS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업소유주지분",
            "9445987000000",
            "12526691000000",
        ),
        (
            "IS",
            "ifrs-full_Revenue",
            "매출액",
            "186254472000000",
            "175231153000000",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업소유주지분",
            "10190976000000",
            "17100442000000",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "10364775000000",
            "13229908000000",
        ),
        (
            "CF",
            "dart_CashAndCashEquivalentsAtEndOfPeriodCf",
            "기말현금및현금성자산",
            "18360566000000",
            "19014944000000",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "8366764000000",
            "8061333000000",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로 인한 현금흐름",
            "-5991270000000",
            "-5661641000000",
        ),
        (
            "CF",
            "ifrs-full_ProfitLoss",
            "연결당기순이익",
            "10364775000000",
            "13229908000000",
        ),
    ];
    const HYUNDAI_MOTOR_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "204,757,766", "distb_stock_co": "203,109,208"}, {"se": "우선주", "istc_totqy": "60,632,342", "distb_stock_co": "59,543,064"}, {"se": "합계", "istc_totqy": "265,390,108", "distb_stock_co": "262,652,272"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const KAKAO: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "27783524545811",
            "25773028304462",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "6373784263399",
            "6169765509848",
        ),
        (
            "BS",
            "ifrs-full_ShorttermDepositsNotClassifiedAsCashEquivalents",
            "단기금융상품",
            "1959571956511",
            "1431649205537",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "15224922016050",
            "13942894159737",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 자본",
            "11276217552488",
            "10141299899346",
        ),
        (
            "BS",
            "-표준계정코드 미사용-",
            "보험계약부채",
            "17095461337",
            "7344370807",
        ),
        (
            "BS",
            "ifrs-full_CurrentBorrowingsAndCurrentPortionOfNoncurrentBorrowings",
            "단기차입금",
            "1144217904147",
            "1887236311440",
        ),
        (
            "BS",
            "ifrs-full_CurrentDepositsFromCustomers",
            "예수부채",
            "2285858619566",
            "1624683556390",
        ),
        (
            "BS",
            "ifrs-full_LongtermBorrowings",
            "장기차입금",
            "990548440314",
            "327869949985",
        ),
        (
            "CIS",
            "dart_OperatingIncomeLoss",
            "영업이익",
            "732036535379",
            "495277757353",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "1323712772293",
            "387288981100",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익(손실)",
            "517959587282",
            "-161870567171",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "491491558183",
            "55277416537",
        ),
        (
            "CIS",
            "ifrs-full_Revenue",
            "영업수익",
            "8099147815086",
            "7864033326475",
        ),
        (
            "CF",
            "dart_CashAndCashEquivalentsAtEndOfPeriodCf",
            "기말현금및현금성자산",
            "6373784263399",
            "6169765509848",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "479169184734",
            "379616319229",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동으로 인한 현금흐름",
            "1404762595727",
            "1250459006332",
        ),
    ];
    const KAKAO_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "442,495,220", "distb_stock_co": "440,054,497"}, {"se": "합계", "istc_totqy": "442,495,220", "distb_stock_co": "440,054,497"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const NAVER: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "41084496327318",
            "38167876036020",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "5984018799741",
            "4195524637851",
        ),
        (
            "BS",
            "ifrs-full_ShorttermDepositsNotClassifiedAsCashEquivalents",
            "단기금융상품",
            "2336927834770",
            "2859768247306",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "28953013365595",
            "27000911848337",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업의 소유주에게 귀속되는 자본",
            "27581956984245",
            "25459903574291",
        ),
        (
            "BS",
            "-표준계정코드 미사용-",
            "유동성장기차입금",
            "0",
            "200000000000",
        ),
        (
            "BS",
            "ifrs-full_ShorttermBorrowings",
            "단기차입금",
            "132159574017",
            "135389909719",
        ),
        (
            "BS",
            "ifrs-full_NoncurrentPortionOfNoncurrentBondsIssued",
            "사채",
            "382248922805",
            "2007288715797",
        ),
        (
            "BS",
            "ifrs-full_NoncurrentPortionOfNoncurrentLoansReceived",
            "장기차입금",
            "874112668001",
            "863059968000",
        ),
        (
            "CIS",
            "dart_OperatingIncomeLoss",
            "영업이익",
            "2208138388720",
            "1979263438827",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "2087444273750",
            "2561162590080",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순이익",
            "1818746310015",
            "1931976372953",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "1953214734956",
            "1923237257015",
        ),
        (
            "CIS",
            "ifrs-full_Revenue",
            "영업수익",
            "12035007218975",
            "10737719264647",
        ),
        (
            "CIS",
            "ifrs-full_RevenueFromInterest",
            "이자수익",
            "222501659173",
            "173555227088",
        ),
        (
            "CF",
            "dart_CashAndCashEquivalentsAtEndOfPeriodCf",
            "기말현금및현금성자산",
            "5984018799741",
            "4195524637851",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "1234693161100",
            "553997155009",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동현금흐름",
            "3095806604677",
            "2589874337746",
        ),
    ];
    const NAVER_SHARES: &str = r#"{"status": "000", "list": [{"se": "보통주", "istc_totqy": "156,852,638", "distb_stock_co": "149,579,777"}, {"se": "합계", "istc_totqy": "156,852,638", "distb_stock_co": "149,579,777"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
    const KAKAO_PAY: &[SampleRow] = &[
        (
            "BS",
            "ifrs-full_Assets",
            "자산총계",
            "5339580904646",
            "4414712217433",
        ),
        (
            "BS",
            "ifrs-full_CashAndCashEquivalents",
            "현금및현금성자산",
            "1631491473258",
            "1564242229556",
        ),
        (
            "BS",
            "ifrs-full_ShorttermDepositsNotClassifiedAsCashEquivalents",
            "단기금융상품",
            "822350000000",
            "801450300398",
        ),
        (
            "BS",
            "ifrs-full_Equity",
            "자본총계",
            "1950906550511",
            "1910808471743",
        ),
        (
            "BS",
            "ifrs-full_EquityAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "1900416647054",
            "1861202678487",
        ),
        (
            "BS",
            "-표준계정코드 미사용-",
            "보험계약부채",
            "17095461337",
            "7344370807",
        ),
        (
            "BS",
            "ifrs-full_CurrentDepositsFromCustomers",
            "예수부채",
            "1685020428017",
            "1041179664429",
        ),
        (
            "BS",
            "ifrs-full_ShorttermBorrowings",
            "단기차입금",
            "38914909706",
            "0",
        ),
        (
            "CIS",
            "dart_OperatingIncomeLoss",
            "영업이익(손실)",
            "50366676830",
            "-57486477377",
        ),
        (
            "CIS",
            "ifrs-full_ComprehensiveIncomeAttributableToOwnersOfParent",
            "지배기업 소유주지분",
            "43440967870",
            "-16155924703",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLoss",
            "당기순손익",
            "55690896351",
            "-21537569693",
        ),
        (
            "CIS",
            "ifrs-full_ProfitLossAttributableToOwnersOfParent",
            "지배기업소유주지분",
            "45239190490",
            "-13717997285",
        ),
        (
            "CIS",
            "ifrs-full_Revenue",
            "영업수익",
            "958371073361",
            "766235159395",
        ),
        (
            "CF",
            "dart_CashAndCashEquivalentsAtEndOfPeriodCf",
            "기말 현금및현금성자산",
            "1631491473258",
            "1564242229556",
        ),
        (
            "CF",
            "ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities",
            "유형자산의 취득",
            "15328577797",
            "8792719652",
        ),
        (
            "CF",
            "ifrs-full_CashFlowsFromUsedInOperatingActivities",
            "영업활동현금흐름",
            "118619005514",
            "127031956693",
        ),
    ];
    const KAKAO_PAY_SHARES: &str = r#"{"status": "000", "list": [{"se": "의결권 있는 주식", "istc_totqy": "135,145,150", "distb_stock_co": "135,145,150"}, {"se": "의결권 없는 주식", "istc_totqy": "-", "distb_stock_co": "-"}, {"se": "합계", "istc_totqy": "135,145,150", "distb_stock_co": "135,145,150"}, {"se": "비고", "istc_totqy": "-", "distb_stock_co": "-"}]}"#;
}
