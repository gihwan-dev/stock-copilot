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

    fn kr_stock(id: &str, symbol: &str, name: &str, common_share: CommonShare) -> MasterInstrument {
        MasterInstrument::try_new(MasterInstrumentRow {
            listing_market: MasterCode::try_new("KOSPI").expect("시장"),
            symbol: sym(symbol),
            instrument_id: InstrumentId::try_new(id).expect("식별자"),
            name: DisplayInstrumentName::try_new(name).expect("종목명"),
            security_type: MasterSecurityType::from_code(
                MasterCode::try_new("STOCK").expect("유형"),
            ),
            currency: Currency::Krw,
            listing_status: ListingStatus::Active,
            common_share,
            korean_detail: Some(KoreanMasterDetail {
                liquidation: LiquidationTrading::Regular,
                krx: TradingSuspension::Clear,
                nxt: NxtTrading::Unsupported,
            }),
            observed_at: at(BASE_SECONDS),
        })
        .expect("종목")
    }

    #[test]
    fn domain_preferred_share_resolver_maps_korean_preferred_shares_to_parent_common() {
        assert_eq!(stems("현대차2우B"), vec!["현대차2", "현대차"]);
        assert_eq!(stems("CJ4우(전환)"), vec!["cj4", "cj"]);
        assert_eq!(stems("CJ제일제당 우"), vec!["cj제일제당"]);
        assert_eq!(stems("가우"), Vec::<String>::new());
        assert_eq!(stems("현대차B"), Vec::<String>::new());

        let instruments = vec![
            kr_stock("kr-hmc", "005380", "현대차", CommonShare::Common),
            kr_stock("kr-hmc-p2", "005387", "현대차2우B", CommonShare::Other),
            kr_stock("kr-cj", "001040", "CJ", CommonShare::Common),
            kr_stock("kr-cj-p4", "00104K", "CJ4우(전환)", CommonShare::Other),
        ];
        let map = korean_preferred_parent_map(&instruments);
        assert_eq!(map.get(&sym("005387")), Some(&sym("005380")));
        assert_eq!(map.get(&sym("00104K")), Some(&sym("001040")));
        assert_eq!(map.get(&sym("005380")), None);
        assert_eq!(
            resolve_korean_parent_common_share(&instruments[1], &instruments)
                .map(|item| &item.row().symbol),
            Some(&sym("005380"))
        );
    }
}
