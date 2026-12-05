# ADR 0207: esbuild 설치 스크립트는 명시적으로 돌리지 않는다

- 상태: 제안
- 날짜: 2026-12-05
- 결정한 사람: 메인 에이전트(사용자 확인 대기)
- 관련 작업: 작업 공간 준비 명령 `pnpm install` 실패
- 반영한 문서: `pnpm-workspace.yaml`, `harness/ts-deps/allowlist.json`, `harness/ts-deps/rules.mjs`, `harness/claude-hooks/tests/ts-deps-workspace.test.mjs`

## 맥락

Orca는 새 작업 공간마다 저장소 루트에서 `pnpm install`을 돌린다. pnpm 12.18.0은 허용 여부를 정하지 않은 빌드 스크립트가 있으면 설치를 마친 뒤 `ERR_PNPM_IGNORED_BUILDS`(`Ignored build scripts: esbuild@0.28.2`)로 exit 1을 낸다. `--frozen-lockfile`을 붙여도, node 20·24 어느 쪽이어도 같다. 이때 pnpm은 `pnpm-workspace.yaml`에 `allowBuilds:` 아래 `esbuild: set this to true or false` 자리표시를 써 넣어 작업 사본을 더럽힌다.

CI(`harness/ci/tools.mjs`), `just check-ts`·`check-lite`·`fresh-node`, 종료 훅의 오프라인 설치(ADR 0018), 묶음 규칙(`docs/agents/bundle-rules.md`)은 모두 `--ignore-scripts`로 설치하므로 이 오류를 만나지 않는다. 그 상태로 tsc, vite 빌드, vitest가 이미 통과하고 있다.

`harness/ts-deps`(ADR 0009)는 `pnpm-workspace.yaml` 내용이 허용 목록과 정확히 같아야 하고, 최상위 `packages` 말고는 어떤 키도 두지 못하게 한다.

## 실측

pnpm 12.18.0, node 24.22.0, macOS arm64. scratchpad의 깨끗한 복제본(`origin/master` 9d82229d)에서 돌렸다.

| 항목 | 명령 | 결과 |
|---|---|---|
| 현재 상태 | `pnpm install` | exit 1, `Ignored build scripts: esbuild@0.28.2` |
| esbuild 스크립트 | `node_modules/.pnpm/esbuild@0.28.2/node_modules/esbuild/package.json` | `postinstall: node install.js` 하나. 플랫폼 바이너리는 선택 의존성 `@esbuild/darwin-arm64@0.28.2`로 이미 설치된다 |
| 거부 선언 뒤 | `pnpm-workspace.yaml`에 `allowBuilds:` / `  esbuild: false` 를 더하고 `node_modules`를 지운 뒤 `pnpm install` | exit 0, `pnpm-lock.yaml` 변경 없음 |
| 잠금 고정 | `pnpm install --frozen-lockfile` | exit 0 |
| 타입 검사 | `pnpm -C apps/desktop exec tsc -p .` | exit 0 |
| 프런트 빌드 | `pnpm -C apps/desktop exec vite build` | exit 0 |
| 단위 테스트 일부 | `pnpm -C apps/desktop exec vitest run src/shared/ipc` | 32개 파일, 108개 테스트 통과 |
| 하네스 | `node harness/ts-deps/check.mjs` | 0 problem(s). `rules.mjs`만 되돌리면 `pnpm-workspace.yaml: line 3/4 is not allowed`로 실패 |

## 결정

| 결정 | 근거 | 버린 대안 | 출처 |
|---|---|---|---|
| `pnpm-workspace.yaml`에 `allowBuilds:` 아래 `esbuild: false` 한 줄을 둔다 | esbuild의 `postinstall`은 선택 의존성으로 이미 들어온 플랫폼 바이너리를 확인·최적화할 뿐이다. 스크립트 없이도 vite 빌드와 테스트가 된다(CI가 처음부터 `--ignore-scripts`로 돌았다). 거부를 명시하면 pnpm이 설치를 실패로 끝내지 않고 작업 사본도 바꾸지 않는다. 설치 중에 실행되는 제3자 코드가 늘지 않아 공급망 정책과 같은 방향이다 | `esbuild: true`(설치 때 제3자 스크립트를 돌린다. 이득이 없다), `onlyBuiltDependencies`(pnpm 12에서는 `allowBuilds`가 정식 키), `dangerouslyAllowAllBuilds`, `.npmrc`에 `ignore-scripts=true`(모든 패키지·`pnpm run`까지 스크립트를 꺼서 범위가 넓다), Orca 준비 명령만 `--ignore-scripts`로 바꾸기(저장소 밖 설정이라 다른 사람이 손으로 `pnpm install`을 돌리면 다시 실패한다) | 실측 |
| `harness/ts-deps`의 `pnpm-workspace.yaml` 허용 내용에 위 두 줄을 더하고, `workspaceProblems`는 최상위 `packages`, 최상위 `allowBuilds`(값 없음), 그 바로 아래 `esbuild: false`(따옴표 없는 값)만 허용한다 | 허용 목록 정확 일치가 이미 내용을 고정하지만, 키 검사도 같은 범위로 좁혀 둔다. `esbuild: true`, 다른 패키지, `onlyBuiltDependencies`, `dangerouslyAllowAllBuilds`는 여전히 실패한다 | `allowBuilds` 아래 아무 키나 허용 | ADR 0009 |

## 결과

- 저장소 루트의 맨 `pnpm install`과 `pnpm install --frozen-lockfile`이 exit 0으로 끝나고 `pnpm-workspace.yaml`을 다시 쓰지 않는다.
- 새 의존성이 빌드 스크립트를 가지면 pnpm이 다시 `ERR_PNPM_IGNORED_BUILDS`로 실패한다. 그 의존성을 허용 목록에 더하는 변경에서 `allowBuilds`에 `false`(또는 근거를 적은 `true`)를 함께 정한다.
- 바뀌면 다시 볼 조건: esbuild가 플랫폼 바이너리를 선택 의존성으로 배포하지 않게 되거나, vite가 esbuild 바이너리 없이 동작하지 않게 될 때. pnpm이 `allowBuilds` 키 이름이나 미결정 스크립트 처리 방식을 바꿀 때.
