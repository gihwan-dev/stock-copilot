# 항목 206: AI CLI 프로세스 그룹을 빌 때까지 다시 죽인다

- 상태: 제안
- 날짜: 2026-12-10
- 관련: 항목 206 조사 보고(AI 예열 취소 뒤 손자 프로세스가 남아 취소가 막힘), `crates/adapters/ai-claude-code`, `crates/adapters/ai-codex`

## 맥락

두 AI 어댑터는 CLI를 새 프로세스 그룹으로 띄우고, 취소·종료 때 `/bin/kill -s KILL -- -<pgid>`를 한 번 보낸다. macOS에서 그룹에 SIGKILL을 보내는 순간 그룹 안의 프로세스가 fork 중이면, 막 생긴 자식은 신호를 받지 못하고 살아남는다. 살아남은 자식은 launchd(PPID 1) 밑으로 옮겨지고 옛 그룹 ID를 그대로 가진다. 조사 실험에서 그룹 KILL 한 번은 1000회 중 2~4회 샜다. 시스템 호출로 직접 보내도 같았다. "리더를 거둔 뒤 그룹을 다시 KILL"하면 3500회 중 0회였다.

- Claude Code 어댑터의 취소 경로(`SharedChild::cancel_and_kill_nonblocking`, 취소 가드의 Drop과 예열 취소가 부른다)는 그룹 KILL과 리더 kill만 하고 끝났다. 다시 죽이는 일은 차단 경로(`reap_guard_killed`·`reap_guard_forced`)의 `wait` 뒤에 한 번만 했는데, 그 경로는 stdout 읽기가 끝나야 돈다. 살아남은 손자가 stdout을 쥐면 읽기가 끝나지 않아 취소가 손자의 수명(시험에서는 30초)만큼 막혔다.
- Codex 어댑터는 `RunProcess::kill`·`interrupt`가 그룹 KILL만 보내고, `reap`도 `wait` 뒤에 그룹을 다시 죽이지 않았다. 살아남은 프로세스를 끝내 치우지 않았다.

## 결정

1. **그룹 쓸기(sweep)**: 그룹 종료를 "보내고 끝"에서 "빌 때까지 확인하며 반복"으로 바꾼다. 한 회차는 `그룹 KILL → 리더 종료 확인 → (끝났으면) 그룹 KILL 다시 → 그룹이 비었는지 탐침`이다. 리더가 아직 살아 있으면 그 회차는 그룹 KILL 뒤 쉬고 다음 회차로 간다. 탐침이 "비었음"이면 멈춘다. 탐침을 돌릴 수 없으면(`/bin/kill` 실행 실패) 비었다고 보지 않고 계속한다.
2. **상한**: 회차는 100번, 회차 사이 쉼은 10ms다. 쉼만 합쳐 약 1초이고, 회차마다 `/bin/kill`을 2~3번 띄우는 시간이 더해진다. 시각을 읽지 않고(현재 시각 읽기는 허용 목록 파일에서만 한다) 횟수와 `recv_timeout` 쉼으로 시간 상한을 둔다. 상한에 닿으면 조용히 멈춘다.
3. **탐침**: `/bin/kill -s 0 -- -<pgid>`의 종료 코드로 본다. 0이면 살아 있는 구성원이 있다. 0이 아니면(ESRCH, 또는 macOS에서 좀비만 남은 그룹이 내는 EPERM) 비었다. 리더 탐침(Codex)은 `/bin/kill -s 0 -- <pid>`이고, 거두지 않은 좀비는 살아 있다고 나오므로 리더를 거둘 때까지 그룹 KILL을 되풀이한다. pgid 0은 보내지도 탐침하지도 않는다(자기 그룹을 겨누지 않는다).
4. **호출자를 막지 않는 경로는 보조 스레드에서 돈다**: Claude의 `cancel_and_kill_nonblocking`과 Codex의 `RunProcess::kill`·`interrupt`는 지금처럼 그룹 KILL을 곧바로 한 번 보내고, 쓸기는 이름 붙은 보조 스레드(`claude-cli-group-sweep`, `codex-group-sweep`)에 맡기고 바로 돌아간다. 스레드를 띄우지 못하면 지금과 같은 한 번 보내기로 남는다. Claude 보조 스레드는 리더 확인 때 `SharedChild`의 `try_wait`로 리더를 거둔다(뒤의 차단 경로는 이미 거둔 상태를 그대로 쓴다). Codex는 `Child`를 `RunGuard`가 쥐므로 리더를 거두지 않고 pid 탐침만 한다.
5. **이미 막는 경로는 그 자리에서 쓴다**: Claude의 `reap_guard_killed`·`reap_guard_forced`와 탐색 단계 `force_kill_probe_group`, Codex의 `RunProcess::reap`는 `wait` 뒤의 한 번 KILL(Codex는 없었음)을 같은 쓸기로 바꾼다. 리더는 이미 거뒀으므로 리더 확인은 바로 "끝남"이다. 정상 경로에서는 KILL 두 번과 탐침 한 번(`/bin/kill` 세 번)이 늘 뿐이다.
6. **두 어댑터에 같은 모양을 따로 둔다**: `group_sweep` 모듈(쓸기 반복, 탐침, 실제 신호 구현)을 두 크레이트에 하나씩 둔다. 반복 규칙은 `GroupSignals` trait(그룹 KILL, 리더 상태, 탐침, 쉼)을 받는 함수 하나라서, 시험은 가짜 신호로 순서를 결정적으로 확인하고 실제 프로세스 시험은 실제 신호 구현을 확인한다.

## 버린 대안

| 대안 | 버린 이유 |
|---|---|
| 직접 시스템 호출(`killpg`)로 바꾸기 | 조사 실험에서 경쟁이 그대로 남았다(1000회 중 4회). 작업공간이 `unsafe_code = "forbid"`이고 libc 의존이 없어 새 의존(rustix 등)이 필요하다 |
| 두 어댑터가 함께 쓰는 새 크레이트 | `arch-check`의 어댑터 간선 표(보호 파일)에 새 크레이트와 간선을 더해야 한다. 쓸기 코드는 짧고 두 어댑터의 리더 확인 방식이 달라, 같은 모양을 각자 두는 편이 범위가 작다 |
| `application`에 두기 | `application`은 유스케이스와 포트다. 프로세스 신호는 어댑터 일이다 |
| 읽기 쪽에 시한을 두고 막힌 읽기를 떼어 내기 | 호출자는 풀리지만 고아 프로세스는 남는다. 증상만 가린다 |
| 시험 스크립트를 `exec sleep 30`으로 바꾸기 | fork가 없어져 시험은 통과하지만 제품 경쟁을 숨긴다 |
| 고정 시간 대기 뒤 한 번 더 KILL | 부하 아래에서는 어떤 고정 시간도 보장이 없다. 비었는지 탐침으로 끝을 정한다 |

## 결과

- 부하(무한 `true` 루프 60개 + 빈 루프 16개, 16코어, 부하 평균 약 200~320) 아래 같은 시험 바이너리를 16개씩 동시에 반복 실행했다. 고아는 라운드마다 PPID 1인 `sleep 30`을 세었다.

| 시험 | 수정 전 | 수정 후 |
|---|---|---|
| `claude_prewarm_unblocks_on_external_cancel_for_hung_cli` | 1440회 중 7회 실패(모두 30.2초 막힘) | 1920회 중 0회, 최대 0.55초 |
| `codex_prewarm_unblocks_on_external_cancel_for_hung_cli` | 1920회 중 15회 실패(3.1~3.2초), 고아 15개 | 7040회 중 1회 실패(3.13초), 고아 0개 |
| `claude_prewarm_enforces_finite_timeout_on_hung_cli` | (조사 보고 240회 중 1회, 30.2초) | 480회 중 0회 |
| `codex_prewarm_enforces_finite_timeout_on_hung_cli` | (조사 보고 240회 중 0회) | 480회 중 0회 |

- 수정 후 Codex의 실패 1회는 고아를 남기지 않았다. 원인은 확정하지 못했다. 부하 평균 300 아래에서 보조 스레드의 `/bin/kill` 실행이 늦어 3초 한도를 넘었을 가능성이 있다.
- 남는 한계
  - 그룹이 빈 직후 pgid가 다른 프로세스에 재사용되면 남의 그룹을 겨눌 수 있다. 탐침이 "비었음"을 내면 바로 멈추고, macOS는 pid를 차례로 배정하므로 수 ms 안의 재사용은 무시할 만하다. 수정 전 차단 경로도 `wait` 뒤에 같은 재KILL을 했다.
  - `setsid`로 그룹을 벗어난 하위 프로세스는 잡지 못한다. 그룹 종료의 원래 한계다.
  - 취소마다 짧게 사는 스레드가 하나 는다.
  - 앱이 곧바로 끝나면(종료 경로의 `handle.exit`) 보조 스레드도 함께 끝나 쓸기를 마치지 못할 수 있다.
- 같은 모양의 그룹 종료가 `apps/desktop/src-tauri/src/antigravity.rs`와 `platform/process_cleanup.rs`에 있다. 이번 범위에서 고치지 않았다.
