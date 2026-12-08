#[cfg(test)]
mod tests {
    use domain::{
        CommonShare, Currency, DisplayInstrumentName, InstrumentId, KoreanMasterDetail,
        LiquidationTrading, ListingStatus, MasterCode, MasterInstrument, MasterInstrumentRow,
        MasterSecurityType, Nanosecond, NxtTrading, OffsetSeconds, Symbol, Timestamp,
        TradingSuspension, UnixSeconds, korean_preferred_parent_map, preferred_issuer_stems,
        resolve_korean_parent_common_share,
    };

    const BASE_SECONDS: i64 = 1_794_441_600;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_parts(
            UnixSeconds::new(seconds),
            Nanosecond::new(0_u32),
            OffsetSeconds::new(0_i32),
        )
        .expect("시각")
    }

    fn sym(code: &str) -> Symbol {
        Symbol::try_new(code).expect("종목코드")
    }

    fn stems(name: &str) -> Vec<String> {
        let display = DisplayInstrumentName::try_new(name).expect("종목명");
        preferred_issuer_stems(&display)
            .into_iter()
            .map(|stem| stem.as_str().to_owned())
            .collect()
    }

    #[derive(Clone, Copy)]
    struct StockSpec<'a> {
        id: &'a str,
        symbol: &'a str,
        name: &'a str,
        common_share: CommonShare,
        security_type: &'a str,
        listing_status: ListingStatus,
    }

    fn kr_stock(spec: StockSpec<'_>) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: sym(spec.symbol),
            instrument_id: InstrumentId::try_new(spec.id).expect("식별자"),
            name: DisplayInstrumentName::try_new(spec.name).expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new(spec.security_type).expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: spec.listing_status,
            common_share: spec.common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(BASE_SECONDS),
        })
        .expect("종목")
    }

    fn kr_common(id: &str, symbol: &str, name: &str) -> MasterInstrument {
        kr_stock(StockSpec {
            id,
            symbol,
            name,
            common_share: CommonShare::Common,
            security_type: "STOCK",
            listing_status: ListingStatus::Active,
        })
    }

    fn kr_preferred(id: &str, symbol: &str, name: &str) -> MasterInstrument {
        kr_stock(StockSpec {
            id,
            symbol,
            name,
            common_share: CommonShare::Other,
            security_type: "STOCK",
            listing_status: ListingStatus::Active,
        })
    }

    fn us_non_common(id: &str, symbol: &str, name: &str) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("NYSE").expect("시장"),
            symbol: sym(symbol),
            instrument_id: InstrumentId::try_new(id).expect("식별자"),
            name: DisplayInstrumentName::try_new(name).expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Usd,
            listing_status: ListingStatus::Active,
            common_share: CommonShare::Other,
            korean_detail: None,
            observed_at: at(BASE_SECONDS),
        })
        .expect("미국종목")
    }

    #[test]
    fn domain_preferred_share_resolver_maps_korean_preferred_shares_to_parent_common() {
        assert_eq!(stems("현대차2우B"), vec!["현대차2", "현대차"]);
        assert_eq!(stems("현대차2우b"), vec!["현대차2", "현대차"]);
        assert_eq!(stems("CJ4우(전환)"), vec!["cj4", "cj"]);
        assert_eq!(stems("대신증권우(신형)"), vec!["대신증권"]);
        assert_eq!(stems("삼성물산우(구형)"), vec!["삼성물산"]);
        assert_eq!(stems("CJ제일제당 우"), vec!["cj제일제당"]);
        assert_eq!(stems("한화1우"), vec!["한화1", "한화"]);
        assert_eq!(stems("한화9우"), vec!["한화9", "한화"]);
        assert_eq!(stems("한화0우"), vec!["한화0"]);
        assert_eq!(stems("SK우"), vec!["sk"]);
        assert_eq!(stems("가2우"), vec!["가2"]);
        assert_eq!(stems("가우"), Vec::<String>::new());
        assert_eq!(stems("현대차B"), Vec::<String>::new());

        let instruments = vec![
            kr_common("kr-hmc", "005380", "현대차"),
            kr_preferred("kr-hmc-p2", "005387", "현대차2우B"),
            kr_common("kr-cj", "001040", "CJ"),
            kr_preferred("kr-cj-p4", "00104K", "CJ4우(전환)"),
            kr_common("kr-sk", "034730", "SK"),
            kr_preferred("kr-sk-p", "03473K", "SK우"),
            kr_common("kr-lgc", "051910", "LG 화학"),
            kr_preferred("kr-lgc-p", "051915", "lg화학우"),
            kr_preferred("kr-hmc-free", "999995", "현대차우"),
        ];
        let map = korean_preferred_parent_map(&instruments);
        assert_eq!(map.get(&sym("005387")), Some(&sym("005380")));
        assert_eq!(map.get(&sym("00104K")), Some(&sym("001040")));
        assert_eq!(map.get(&sym("03473K")), Some(&sym("034730")));
        assert_eq!(map.get(&sym("051915")), Some(&sym("051910")));
        assert_eq!(map.get(&sym("999995")), Some(&sym("005380")));
        assert_eq!(map.get(&sym("005380")), None);
        assert_eq!(
            resolve_korean_parent_common_share(&instruments[1], &instruments)
                .map(|item| &item.row().symbol),
            Some(&sym("005380"))
        );
    }

    #[test]
    fn domain_preferred_share_resolver_rejects_ambiguous_short_and_conflicting_candidates() {
        let short_four_char_prefix = kr_preferred("kr-short-bad", "034745", "SK우");
        let short_one_char = kr_preferred("kr-one-char", "123455", "가우");
        let non_preferred_name = kr_preferred("kr-no-suffix", "234565", "현대차B");
        let duplicate_free_pref = kr_preferred("kr-dup-free", "888885", "중복사우");
        let duplicate_same_prefix = kr_preferred("kr-dup-prefix", "444445", "쌍둥이우");
        let conflicting_prefix = kr_preferred("kr-conflict", "777775", "다른회사우");

        let instruments = vec![
            kr_common("kr-sk", "034730", "SK"),
            kr_common("kr-one", "123450", "가"),
            kr_common("kr-dup-1", "111110", "중복사"),
            kr_common("kr-dup-2", "222220", "중복사"),
            kr_common("kr-twin-1", "444440", "쌍둥이"),
            kr_common("kr-twin-2", "444441", "쌍둥이"),
            kr_common("kr-owner", "777770", "본래회사"),
            kr_common("kr-other", "555550", "다른회사"),
            short_four_char_prefix.clone(),
            short_one_char.clone(),
            non_preferred_name.clone(),
            duplicate_free_pref.clone(),
            duplicate_same_prefix.clone(),
            conflicting_prefix.clone(),
        ];

        for rejected in [
            &short_four_char_prefix,
            &short_one_char,
            &non_preferred_name,
            &duplicate_free_pref,
            &duplicate_same_prefix,
            &conflicting_prefix,
        ] {
            assert_eq!(
                resolve_korean_parent_common_share(rejected, &instruments),
                None
            );
        }
    }

    #[test]
    fn domain_preferred_share_resolver_rejects_missing_delisted_self_and_non_kr_stock_cases() {
        let missing_parent = kr_preferred("kr-missing", "345675", "없는회사우");
        let etf_other = kr_stock(StockSpec {
            id: "kr-etf",
            symbol: "005389",
            name: "현대차우",
            common_share: CommonShare::Other,
            security_type: "ETF",
            listing_status: ListingStatus::Active,
        });
        let delisted_pref = kr_preferred("kr-delist-p", "666665", "폐지사우");
        let self_symbol_pref = kr_preferred("kr-self-p", "555555", "자기자신우");
        let us_pref = us_non_common("us-brk", "BRKB", "버크셔우");

        let instruments = vec![
            kr_common("kr-hmc", "005380", "현대차"),
            kr_common("kr-self-c", "555555", "자기자신"),
            kr_stock(StockSpec {
                id: "kr-delist",
                symbol: "666660",
                name: "폐지사",
                common_share: CommonShare::Common,
                security_type: "STOCK",
                listing_status: ListingStatus::Delisted,
            }),
            kr_stock(StockSpec {
                id: "kr-etf-common",
                symbol: "345670",
                name: "없는회사",
                common_share: CommonShare::Common,
                security_type: "ETF",
                listing_status: ListingStatus::Active,
            }),
            missing_parent.clone(),
            etf_other.clone(),
            delisted_pref.clone(),
            self_symbol_pref.clone(),
            us_pref.clone(),
        ];

        for rejected in [
            &missing_parent,
            &etf_other,
            &delisted_pref,
            &self_symbol_pref,
            &us_pref,
        ] {
            assert_eq!(
                resolve_korean_parent_common_share(rejected, &instruments),
                None
            );
        }
    }
}
