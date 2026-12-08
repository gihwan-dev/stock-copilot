import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  title: { ko: "주문 내역" as UiText },
  backToHome: { ko: "현황으로" as UiText },
  tableCaption: { ko: "최근 주문과 체결 진행 상태" as UiText },
  orderedAtColumn: { ko: "주문 시각" as UiText },
  nameColumn: { ko: "종목" as UiText },
  sideColumn: { ko: "구분" as UiText },
  quantityColumn: { ko: "주문 수량" as UiText },
  filledQuantityColumn: { ko: "체결 수량" as UiText },
  priceColumn: { ko: "가격" as UiText },
  amountColumn: { ko: "체결 금액" as UiText },
  statusColumn: { ko: "상태" as UiText },
  sideBuy: { ko: "매수" as UiText },
  sideSell: { ko: "매도" as UiText },
  statusPending: { ko: "접수" as UiText },
  statusPartialFilled: { ko: "부분 체결" as UiText },
  statusFilled: { ko: "체결 완료" as UiText },
  statusCanceled: { ko: "취소" as UiText },
  statusRejected: { ko: "거부" as UiText },
  statusReplaced: { ko: "정정" as UiText },
  statusUnknown: { ko: "확인 중" as UiText },
  noValue: { ko: "—" as UiText },
  recordedAt: { ko: "기준 시각" as UiText },
  partialRefreshNotice: {
    ko: "일부 진행 중인 주문의 최신 상태를 불러오지 못했어요. 잠시 뒤 다시 확인해 주세요." as UiText,
  },
  readOnlyNotice: {
    ko: "주문 취소나 정정은 토스증권 앱에서 직접 해 주세요." as UiText,
  },
  loadingTitle: { ko: "주문 내역을 불러오는 중이에요" as UiText },
  emptyTitle: { ko: "아직 주문 내역이 없어요" as UiText },
  emptyBody: {
    ko: "토스증권 계좌로 주문을 넣으면 접수부터 체결까지 진행 상태가 여기에 보여요." as UiText,
  },
  errorTitle: { ko: "주문 내역을 불러오지 못했어요" as UiText },
  errorBody: {
    ko: "잠시 뒤 다시 시도하거나 토스증권 연결 상태를 확인해 주세요." as UiText,
  },
  retry: { ko: "다시 시도" as UiText },
  refreshing: { ko: "주문 확인 중" as UiText },
} as const;

export type OrdersMessageKey = keyof typeof catalog;

export const ordersText = (key: OrdersMessageKey, locale: Locale): UiText =>
  catalog[key][locale];
