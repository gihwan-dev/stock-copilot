# 맨 `pnpm install`의 esbuild 빌드 스크립트 실패

- 날짜: 2026-12-05
- 환경: macOS arm64, node 24.22.0(20에서도 같음), pnpm 12.18.0(`packageManager`)
- 기준: `origin/master` 9d82229d

## 증상

Orca 작업 공간 준비 명령 `pnpm install`(저장소 루트)이 설치를 마친 뒤 exit 1로 끝난다. `--frozen-lockfile`에서도 같다.

```
ERR_PNPM_IGNORED_BUILDS
  × installing dependencies
  ╰─▶ Ignored build scripts: esbuild@0.28.2
  help: Run "pnpm approve-builds" ...
```

이때 pnpm 12가 `pnpm-workspace.yaml`에 `allowBuilds:` / `  esbuild: set this to true or false` 자리표시를 써 넣는다. 그러면 `harness/ts-deps`의 정확 일치 검사가 실패한다.

## 원인과 CI가 통과하는 이유

- pnpm 12는 허용 여부를 정하지 않은 빌드 스크립트가 있으면 설치를 실패로 끝낸다. 이 저장소에서 빌드 스크립트를 가진 의존성은 esbuild 하나다(`postinstall: node install.js`).
- CI(`harness/ci/tools.mjs`), `just check-ts`·`check-lite`·`fresh-node`, 종료 훅의 오프라인 설치(ADR 0018), 묶음 규칙은 모두 `pnpm install --frozen-lockfile --ignore-scripts`로 설치한다. 그래서 스크립트 판정 단계 자체를 만나지 않는다. 다른 환경 변수는 없다.
- esbuild 플랫폼 바이너리는 선택 의존성 `@esbuild/darwin-arm64@0.28.2`로 이미 설치된다. 스크립트를 돌리지 않아도 tsc, vite 빌드, vitest가 통과한다.

## 판단

빌드 스크립트를 명시적으로 거부한다: `pnpm-workspace.yaml`에 `allowBuilds:` / `  esbuild: false`. 근거와 버린 대안은 ADR 0207에 있다.

## 실측 (깨끗한 복제본)

| 항목                              | 명령                                                                   | 결과                                                    |
| --------------------------------- | ---------------------------------------------------------------------- | ------------------------------------------------------- |
| 현재                              | `pnpm install`                                                         | exit 1                                                  |
| 거부 선언 뒤, `node_modules` 지움 | `pnpm install`                                                         | exit 0, `pnpm-lock.yaml` 변경 없음, 작업 사본 변경 없음 |
| 잠금 고정                         | `pnpm install --frozen-lockfile`                                       | exit 0                                                  |
| 타입 검사                         | `pnpm -C apps/desktop exec tsc -p .`                                   | exit 0                                                  |
| 프런트 빌드                       | `pnpm -C apps/desktop exec vite build`                                 | exit 0                                                  |
| vitest 일부                       | `pnpm -C apps/desktop exec vitest run src/shared/ipc`                  | 32개 파일, 108개 테스트 통과                            |
| 공급망 하네스                     | `node harness/ts-deps/check.mjs`                                       | 0 problem(s)                                            |
| 변이                              | `rules.mjs`만 되돌림                                                   | `ts-deps` 2건 실패, 새 테스트 1건 실패                  |
| 관련 테스트                       | `node --test` 새 테스트 + `node-fixture.test.mjs`                      | 5개 통과                                                |
| codex 훅 테스트                   | `node --test 'harness/codex-hooks/tests/*.test.mjs'`                   | 209개 통과                                              |
| 설정 생성물                       | `node harness/codex-hooks/config.mjs`                                  | 통과 (`--write`로 ADR 0207 한 줄 추가)                  |
| 알려진 빈틈                       | `node harness/known-gaps/list.mjs`                                     | 82건 그대로                                             |
| 형식·린트                         | `prettier --check`, `eslint -c apps/desktop/eslint.scripts.config.mjs` | 통과                                                    |
