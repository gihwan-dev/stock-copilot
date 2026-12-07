#[cfg(test)]
mod tests {
    use domain::{DisclosureRevision, UntrustedText, disclosure_revision};

    fn revision(title: &str) -> DisclosureRevision {
        disclosure_revision(&UntrustedText::try_new(title).expect("제목"))
    }

    #[test]
    fn correction_prefixes_mark_a_correction() {
        for title in [
            "[기재정정]유상증자결정",
            "[첨부정정]주요사항보고서",
            "[정정]매매거래정지",
            "  [기재정정] 단일판매ㆍ공급계약체결",
            "삼성전자 - [기재정정]매매거래정지",
            "삼성전자 - [정정] 단일판매ㆍ공급계약체결",
            "[유]삼성전자 [첨부정정]주요사항보고서",
            "[코]에코프로 [기재정정]유상증자결정",
        ] {
            assert_eq!(revision(title), DisclosureRevision::Correction, "{title}");
        }
    }

    #[test]
    fn other_titles_stay_original() {
        for title in [
            "매매거래정지",
            "[첨부추가]유상증자결정",
            "[발행조건확정]증권신고서",
            "정정신고서 제출 안내",
            "유상증자결정[기재정정]",
            "삼성전자 - 매매거래정지",
            "삼성전자 - 유상증자결정(정정[정정]요청)",
            "[유]삼성전자 주요사항보고서",
        ] {
            assert_eq!(revision(title), DisclosureRevision::Original, "{title}");
        }
    }
}
