# ADR 0213: opendart.fss.or.kr만 고정 native-tls 클라이언트로 연결한다

- 상태: 확정 (2026-12-06)
- 날짜: 2026-12-06
- 결정한 사람: 사용자(코디네이터 위임 2026-12-06)
- 관련 작업: `fix/settings-keys-save`
- 대체하는 서술: ADR 0088의 "모든 HTTPS는 rustls" 중 opendart.fss.or.kr 범위

## 맥락

설정에서 DART 키를 저장하면 "DART에 연결하지 못했어요"가 떴다. 앱 진단 기록은 `source=DartDisclosureApi host=opendart.fss.or.kr transport=tls`였다. openssl로 확인하니 opendart.fss.or.kr과 engopendart.fss.or.kr은 TLS 1.2 `AES128-GCM-SHA256`(정적 RSA 키 교환)만 받는다. ECDHE는 경고 40, TLS 1.3은 경고 70으로 거부한다. rustls는 RSA 키 교환을 구현하지 않으므로 핸드셰이크가 실패한다. 키 값, 요청 인자, 상태 코드 013 처리에는 문제가 없었다. dart.fss.or.kr, api.stlouisfed.org, kind.krx.co.kr은 ECDHE를 받는다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 새 crate `crates/adapters/opendart-tls`가 macOS native-tls(Security.framework)로 opendart.fss.or.kr에만 연결한다. 호스트는 `PinnedHost::OpenDart` 열거형 하나이고 `PinnedUrl::parse`가 https·포트 443·사용자 정보 없음·같은 호스트만 받는다 | 고정 호스트를 타입으로 강제해 다른 호스트가 이 경로를 쓰지 못한다 | 호스트 문자열 검사만 하는 함수 |
| 인증서·호스트 이름 검증은 켜 둔다. 최소 버전은 TLS 1.2다 | 키 교환 방식 말고는 보안 수준을 낮추지 않는다 | 검증 끄기 |
| 다른 모든 호스트는 지금처럼 reqwest+rustls를 쓴다. `sources`의 `SourceHttpClient`는 URL이 고정 호스트일 때만 고정 클라이언트로 보낸다 | 범위를 한 호스트로 묶는다 | - |
| 라우팅은 루프백으로 바꾸기 전의 실제 URL(`https://opendart.fss.or.kr/...`)로 정한다. `SourceEndpoint::local(port)`(테스트 루프백)에서는 고정 클라이언트가 같은 HTTP 교환 코드로 127.0.0.1:port에 평문으로 붙고 Host 머리글은 고정 호스트 이름을 쓴다. `SourceEndpoint::live()`에서만 native-tls로 opendart.fss.or.kr:443에 붙는다 | 네트워크 없이 라우팅·상태 분기·머리글·본문 한도를 실행해 볼 수 있다. 루프백 연결은 127.0.0.1만 연다 | 고정 경로를 테스트에서 비워 두기 |
| reqwest의 `native-tls` 기능을 켜지 않는다 | 기능을 켜면 reqwest `TlsBackend::default()`가 작업 공간 전체에서 native-tls로 바뀌어 tauri-plugin-updater의 기본 클라이언트까지 바뀐다 | reqwest 기능 켜기 |
| 소켓·hyper·native-tls 의존은 opendart-tls에만 둔다. arch-check 외부 위치는 `hyper`·`hyper-util`·`native-tls`·`tokio-native-tls`를 opendart-tls에만 허용하고, deny는 `native-tls`·`tokio-native-tls` 허용, `native-tls` 빌드 스크립트 허용, `tokio-native-tls`의 테스트 인증서 스크립트 우회를 둔다 | sources 등 다른 crate는 소켓 식별자 금지를 유지한다 | sources에 직접 의존 추가 |
| arch-check는 직접 의존마다 전이 경로를 보므로 opendart-tls에 외부 위치 예외를 둔다: `native-tls`·`tokio-native-tls` 경로의 `openssl`·`security-framework`·`syn`·`proc-macro2`, `tokio`·`hyper`·`hyper-util`·`tokio-native-tls` 경로의 `socket2`·`syn`·`proc-macro2`, `http-body-util` 경로의 `syn`·`proc-macro2`(bytes → serde_derive, 작업 공간 기능 통합) | macOS에서 활성인 것은 Security.framework다. openssl 계열은 전체 대상 메타데이터의 비 Apple 경로이고, syn·proc-macro2는 절차 매크로다. 소켓은 이 crate의 `TcpStream` 한 곳에서만 연다 | - |

## 알려진 빈틈

- 정적 RSA 키 교환이라 전방 보안이 없다. 서버 개인 키가 나중에 새면 기록된 트래픽을 풀 수 있다. 오가는 것은 공개 공시와 OpenDART API 키다.
- 테스트는 TLS 핸드셰이크 자체(native-tls로 정적 RSA를 협상하는지)를 실행하지 않는다. 실제 서버 실측(2026-12-06)에 기대며, 서버 설정이 바뀌면 진단 기록의 `transport=tls` 실패로 드러난다.

## 되돌릴 조건

- opendart.fss.or.kr이 ECDHE를 받기 시작하면 이 crate와 고정 경로를 지우고 rustls로 돌아간다.
- engopendart.fss.or.kr은 지금 쓰지 않으므로 고정 호스트에 넣지 않았다. 필요해지면 열거형에 값을 더하는 새 결정으로 한다.
