#[cfg(test)]
mod tests {
    use domain::{DisclosureRevision, UntrustedText, disclosure_revision};

    fn revision(title: &str) -> DisclosureRevision {
        disclosure_revision(&UntrustedText::try_new(title).expect("제목"))
    }

    #[test]
    fn a_correction_tag_counts_only_where_the_report_name_starts() {
        for title in [
            "[유][정정]매매거래정지",
            "(유가)삼성전자 - [기재정정]단일판매ㆍ공급계약체결",
            "[코]에코프로비엠 [첨부정정]유상증자결정",
        ] {
            assert_eq!(revision(title), DisclosureRevision::Correction, "{title}");
        }
        for title in [
            "삼성전자 - 투자설명서 [정정] 요청에 따른 안내",
            "[유]삼성전자 주주총회 안내 [정정] 요청",
            "유상증자결정 [기재정정]",
            "삼성전자 - 기타경영사항(자율공시) [첨부정정] 안내",
        ] {
            assert_eq!(revision(title), DisclosureRevision::Original, "{title}");
        }
    }
}
