import type { Locale, UiText } from "../lib";

const catalog = {
  "runtime.claude-signed-out": {
    ko: "Claude Code에 로그인이 필요해요." as UiText,
  },
  "runtime.ai-env-tools": {
    ko: "허용된 도구 설정이 안전 기준과 달라요." as UiText,
  },
  "runtime.ai-env-mcp-servers": {
    ko: "외부 연결 설정이 안전 기준과 달라요." as UiText,
  },
  "runtime.ai-env-plugins": {
    ko: "외부 확장 기능이 켜져 있어요." as UiText,
  },
  "runtime.ai-env-skills": {
    ko: "외부 스킬 설정이 안전 기준과 달라요." as UiText,
  },
  "runtime.ai-env-slash-commands": {
    ko: "외부 명령 설정이 안전 기준과 달라요." as UiText,
  },
  "runtime.ai-env-permission-mode": {
    ko: "권한 설정이 안전 기준과 달라요." as UiText,
  },
  "runtime.ai-env-api-key-source": {
    ko: "인증 방식이 안전 기준과 달라요." as UiText,
  },
  "runtime.ai-env-cli-version": {
    ko: "AI 실행 프로그램 업데이트가 필요해요." as UiText,
  },
  "check.toss-connection": { ko: "토스증권 연결" as UiText },
  "check.claude-install": { ko: "AI 실행 프로그램" as UiText },
  "check.claude-login": { ko: "AI 로그인" as UiText },
  "check.ai-environment": { ko: "AI 실행 환경" as UiText },
  "check.ai-limit": { ko: "AI 사용 한도" as UiText },
  "check.web-model": { ko: "Gemini 모델" as UiText },
  "check.order-prerequisite": { ko: "주문 사전 요건" as UiText },
  "check.order-reconciliation": { ko: "토스 주문 대조" as UiText },
  "detail.healthy": { ko: "정상이에요." as UiText },
  "detail.toss-key-invalid": { ko: "토스 키가 맞지 않아요." as UiText },
  "detail.toss-key-permission": {
    ko: "토스 키의 권한을 확인해 주세요." as UiText,
  },
  "detail.toss-account-missing": {
    ko: "토스에서 계좌 상태를 확인해 주세요." as UiText,
  },
  "detail.ip-not-allowed": {
    ko: "이 컴퓨터의 IP가 허용 목록에 없어요." as UiText,
  },
  "detail.toss-key-shared": {
    ko: "같은 토스 키를 다른 프로그램에서 쓰고 있어요." as UiText,
  },
  "detail.toss-needs-keys": {
    ko: "아직 토스 키가 입력되지 않았어요." as UiText,
  },
  "detail.claude-missing": { ko: "Claude Code를 찾지 못했어요." as UiText },
  "detail.claude-signed-out": {
    ko: "Claude Code에 로그인해 주세요." as UiText,
  },
  "detail.ai-env-tools": {
    ko: "허용되지 않은 도구 설정이 감지됐어요." as UiText,
  },
  "detail.ai-env-mcp-servers": {
    ko: "허용되지 않은 연결 설정이 감지됐어요." as UiText,
  },
  "detail.ai-env-plugins": { ko: "외부 확장 기능이 감지됐어요." as UiText },
  "detail.ai-env-skills": { ko: "외부 스킬 설정이 감지됐어요." as UiText },
  "detail.ai-env-slash-commands": {
    ko: "외부 명령 설정이 감지됐어요." as UiText,
  },
  "detail.ai-env-permission-mode": {
    ko: "권한 모드가 안전 기준과 달라요." as UiText,
  },
  "detail.ai-env-api-key-source": {
    ko: "인증 방식이 안전 기준과 달라요." as UiText,
  },
  "detail.ai-env-cli-version": {
    ko: "실행 프로그램 버전 업데이트가 필요해요." as UiText,
  },
  "detail.ai-limit-waiting": {
    ko: "구독 한도에 닿아 잠시 기다리고 있어요." as UiText,
  },
  "detail.web-model-blocked": {
    ko: "실행 환경 기준에 맞지 않아 이 모델 작업을 멈췄어요." as UiText,
  },
  "detail.web-model-retrying": {
    ko: "실행 환경을 확인하지 못해 다음 시도에 다시 살펴볼게요." as UiText,
  },
  "detail.order-risk-notice": {
    ko: "토스증권 앱에서 위험 안내 확인이 필요해요." as UiText,
  },
  "detail.order-exchange-setting": {
    ko: "토스증권 앱에서 거래소 설정이 필요해요." as UiText,
  },
  "detail.order-dollar-shortage": {
    ko: "달러가 부족해 환전이 필요해요." as UiText,
  },
  "detail.order-reconciliation-mismatched": {
    ko: "앱 주문 기록과 토스 주문 내역에 차이가 있어요." as UiText,
  },
  "detail.order-reconciliation-incomplete": {
    ko: "토스 주문 내역 일부를 확인하지 못해 대조를 끝내지 못했어요." as UiText,
  },
  "detail.order-reconciliation-failed": {
    ko: "토스 주문 내역을 불러오지 못해 대조하지 못했어요." as UiText,
  },
  "reconciliation.accepted-but-missing": {
    ko: "접수된 주문이 토스 내역에 보이지 않아요." as UiText,
  },
  "reconciliation.content-mismatch": {
    ko: "주문 종목·방향·수량 정보가 서로 달라요." as UiText,
  },
  "reconciliation.unknown-without-broker-order": {
    ko: "결과가 확인되지 않은 주문이 토스 내역에 없어요." as UiText,
  },
  "task.chat": { ko: "채팅" as UiText },
  "task.morning-briefing": { ko: "아침 브리핑" as UiText },
  "task.intraday-monitoring": { ko: "장중 감시" as UiText },
  "task.closing-review": { ko: "장 마감 리뷰" as UiText },
  "task.us-market-check": { ko: "미국장 전 점검" as UiText },
  "task.estimate": { ko: "종목별 확률 추정" as UiText },
  "task.deep-research": { ko: "심층 연구" as UiText },
  "task.candidate-discovery": { ko: "후보 종목 탐색" as UiText },
  "task.weekly-review": { ko: "주간 점검" as UiText },
  "task.news-classification": { ko: "뉴스 분류" as UiText },
  "task.news-summary": { ko: "뉴스 요약" as UiText },
  "task.web-collection": { ko: "웹 정보 수집" as UiText },
  "task.thesis-review": { ko: "논거 노트 점검" as UiText },
  "task.claim-verification": { ko: "근거 검증" as UiText },
  "task.paired-comparison": { ko: "종목 비교" as UiText },
  "task.journal-review": { ko: "일지 리뷰" as UiText },
  "parseDropSource.toss-broker": { ko: "토스증권" as UiText },
  "parseDropSource.ai-analysis": { ko: "AI 분석" as UiText },
  "parseDropStage.dart-fundamentals": { ko: "DART 재무 파싱" as UiText },
  "parseDropStage.sec-fundamentals": { ko: "SEC 재무 파싱" as UiText },
  "parseDropStage.quant-inputs": { ko: "정량 지표 입력" as UiText },
  "parseDropStage.research-inputs": { ko: "리서치 입력 변환" as UiText },
  "parseDropStage.disclosures": { ko: "공시 수집·연결" as UiText },
  "parseDropStage.news": { ko: "뉴스 수집·연결" as UiText },
  "parseDropStage.market-candles": { ko: "시세 캔들 읽기" as UiText },
  "parseDropStage.order-history": { ko: "주문 내역 읽기" as UiText },
  "parseDropStage.ai-output-verification": { ko: "AI 출력 검증" as UiText },
  "parseDropReason.unmapped-account-label": {
    ko: "계정과목 미매핑" as UiText,
  },
  "parseDropReason.unparseable-amount": { ko: "금액 형식 오류" as UiText },
  "parseDropReason.currency-or-period-mismatch": {
    ko: "통화·결산기간 불일치" as UiText,
  },
  "parseDropReason.invalid-row-timestamp": { ko: "시각 형식 오류" as UiText },
  "parseDropReason.unlinked-issuer": { ko: "발행체 미연결" as UiText },
  "parseDropReason.missing-required-field": { ko: "필수 항목 누락" as UiText },
  "parseDropReason.claim-verification-rejected": {
    ko: "근거·수치 검증 거절" as UiText,
  },
  "parseDropReason.partial-batch-dropped": { ko: "일부 행 누락" as UiText },
  "parseDropDetail.dart-missing-core-accounts": {
    ko: "매출·영업이익·순이익·자본 등 핵심 계정과목이 누락돼 연간 재무를 구성하지 못했어요." as UiText,
  },
  "parseDropDetail.dart-unsupported-currency-rows": {
    ko: "지원하지 않는 통화로 표기된 재무 항목을 제외했어요." as UiText,
  },
  "parseDropDetail.dart-nonempty-list-yielded-no-lines": {
    ko: "응답 목록은 있으나 변환 가능한 재무 항목이 없었어요." as UiText,
  },
  "parseDropDetail.dart-amount-parse-failed": {
    ko: "금액 숫자를 해석할 수 없는 재무 항목이 있어 제외했어요." as UiText,
  },
  "parseDropDetail.dart-share-count-row-unmapped": {
    ko: "주식수 표에서 보통주·합계 행을 찾지 못했어요." as UiText,
  },
  "parseDropDetail.dart-share-count-unusable": {
    ko: "발행·유통 주식수 값이 비어 있거나 양수가 아니어서 제외했어요." as UiText,
  },
  "parseDropDetail.sec-invalid-end-date": {
    ko: "결산일 날짜 형식이 올바르지 않은 항목을 제외했어요." as UiText,
  },
  "parseDropDetail.sec-unparseable-amount": {
    ko: "금액을 숫자로 해석할 수 없는 항목을 제외했어요." as UiText,
  },
  "parseDropDetail.sec-annual-record-incomplete": {
    ko: "최근 결산연도의 필수 재무 항목이 빠져 연간 재무를 구성하지 못했어요." as UiText,
  },
  "parseDropDetail.sec-facts-no-mapped-annual-records": {
    ko: "매핑 가능한 연간 재무 계정 항목을 찾지 못했어요." as UiText,
  },
  "parseDropDetail.annual-statements-unusable": {
    ko: "연간 재무제표에서 핵심 계정 또는 일치하는 통화를 찾지 못했어요." as UiText,
  },
  "parseDropDetail.share-count-unit-not-count": {
    ko: "주식수 단위가 주(count)가 아니어서 제외했어요." as UiText,
  },
  "parseDropDetail.macro-series-insufficient-for-zscore": {
    ko: "거시 지표 표본이 부족해 표준화 점수를 계산하지 못했어요." as UiText,
  },
  "parseDropDetail.quant-currency-mismatch": {
    ko: "시장 통화와 재무제표 통화가 일치하지 않아 제외했어요." as UiText,
  },
  "parseDropDetail.quant-candles-no-daily-bars": {
    ko: "유효한 일봉 데이터가 없어 가격 지표를 계산하지 못했어요." as UiText,
  },
  "parseDropDetail.feed-stored-items-unlinked": {
    ko: "공시 항목 중 종목과 연결되지 않은 건이 있었어요." as UiText,
  },
  "parseDropDetail.dart-invalid-stock-code": {
    ko: "종목 코드 형식이 올바르지 않은 공시를 제외했어요." as UiText,
  },
  "parseDropDetail.sec-disclosure-missing-url": {
    ko: "공시 원문 주소가 비어 있어 제외했어요." as UiText,
  },
  "parseDropDetail.sec-tracked-target-missing-cik": {
    ko: "종목에 대응하는 SEC 식별번호를 찾지 못했어요." as UiText,
  },
  "parseDropDetail.tracked-news-target-missing-link-id": {
    ko: "뉴스 항목을 연결할 종목 식별자를 찾지 못했어요." as UiText,
  },
  "parseDropDetail.history-skipped": {
    ko: "시각이 미래이거나 읽을 수 없는 시세 캔들 행을 건너뛰었어요." as UiText,
  },
  "parseDropDetail.orders-dropped": {
    ko: "필수 항목이 빠졌거나 종목을 확인할 수 없는 주문 행을 제외했어요." as UiText,
  },
  "parseDropDetail.dashboard-research-audit-withheld": {
    ko: "인용 수치 불일치를 감지해 새 요약을 보류하고 직전 검증 본문을 유지했어요." as UiText,
  },
  "parseDropDetail.deep-research-rejected": {
    ko: "AI 응답 형식이나 근거 검증을 통과하지 못해 결과를 보류했어요." as UiText,
  },
} as const;

export type StatusIpcMessageKey = keyof typeof catalog;

export const statusIpcText = (
  key: StatusIpcMessageKey,
  locale: Locale,
): UiText => catalog[key][locale];
