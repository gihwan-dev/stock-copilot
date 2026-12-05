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

빌드 스크립트를 명시적으로 거부한다: `pnpm-workspace.yaml`에 `allowBuilds:` / `  esbuild: false`. 근거와 버린 대안은 아래 patch 안의 ADR 0206 초안에 있다.

## 실측 (깨끗한 복제본)

| 항목 | 명령 | 결과 |
|---|---|---|
| 현재 | `pnpm install` | exit 1 |
| 거부 선언 뒤, `node_modules` 지움 | `pnpm install` | exit 0, `pnpm-lock.yaml` 변경 없음, 작업 사본 변경 없음 |
| 잠금 고정 | `pnpm install --frozen-lockfile` | exit 0 |
| 타입 검사 | `pnpm -C apps/desktop exec tsc -p .` | exit 0 |
| 프런트 빌드 | `pnpm -C apps/desktop exec vite build` | exit 0 |
| vitest 일부 | `pnpm -C apps/desktop exec vitest run src/shared/ipc` | 32개 파일, 108개 테스트 통과 |
| 공급망 하네스 | `node harness/ts-deps/check.mjs` | 0 problem(s) |
| 변이 | `rules.mjs`만 되돌림 | `ts-deps` 2건 실패, 새 테스트 1건 실패 |
| 관련 테스트 | `node --test` 새 테스트 + `node-fixture.test.mjs` | 5개 통과 |
| codex 훅 테스트 | `node --test 'harness/codex-hooks/tests/*.test.mjs'` | 209개 통과 |
| 설정 생성물 | `node harness/codex-hooks/config.mjs` | 통과 (`--write`로 ADR 0206 한 줄 추가) |
| 알려진 빈틈 | `node harness/known-gaps/list.mjs` | 82건 그대로 |
| 형식·린트 | `prettier --check`, `eslint -c apps/desktop/eslint.scripts.config.mjs` | 통과 |

## 적용 방법 (사용자 서명 커밋)

바꾸는 파일은 `pnpm-workspace.yaml`, `harness/ts-deps/allowlist.json`, `harness/ts-deps/rules.mjs`, 새 테스트 `harness/claude-hooks/tests/ts-deps-workspace.test.mjs`, 새 ADR 0206과 그에 따른 `.codex/config.toml` 한 줄이다. 모두 보호 경로이므로 에이전트가 커밋하지 않았다. `harness/claude-hooks/hashes.mjs --write`는 하네스가 사람에게만 허용하므로 patch에 없다.

1. 이 문서의 아래 patch를 파일로 저장하고 `git apply`한다.
2. `node harness/claude-hooks/hashes.mjs --write`로 `.codex/config.toml` 해시를 갱신한다.
3. `node harness/ts-deps/check.mjs`, `node harness/codex-hooks/config.mjs`, `node harness/claude-hooks/hashes.mjs`가 통과하는지 본다.
4. 서명 커밋한다.

```diff
diff --git a/.codex/config.toml b/.codex/config.toml
index 56e493142..9af3874c4 100644
--- a/.codex/config.toml
+++ b/.codex/config.toml
@@ -315,6 +315,7 @@ extends = ":workspace"
 "docs/adr/0202-antigravity-collection-only.md" = "read"
 "docs/adr/0204-condition-buy-trailing-stop-sell.md" = "read"
 "docs/adr/0205-test-retirement-bundles.md" = "read"
+"docs/adr/0206-pnpm-esbuild-build-script.md" = "read"
 "docs/adr/ai-bundle-decisions.md" = "read"
 "docs/adr/c-11-decisions.md" = "read"
 "docs/adr/chat-bundle-decisions.md" = "read"
diff --git a/docs/adr/0206-pnpm-esbuild-build-script.md b/docs/adr/0206-pnpm-esbuild-build-script.md
new file mode 100644
index 000000000..fd4543017
--- /dev/null
+++ b/docs/adr/0206-pnpm-esbuild-build-script.md
@@ -0,0 +1,43 @@
+# ADR 0206: esbuild 설치 스크립트는 명시적으로 돌리지 않는다
+
+- 상태: 제안
+- 날짜: 2026-12-05
+- 결정한 사람: 메인 에이전트(사용자 확인 대기)
+- 관련 작업: 작업 공간 준비 명령 `pnpm install` 실패
+- 반영한 문서: `pnpm-workspace.yaml`, `harness/ts-deps/allowlist.json`, `harness/ts-deps/rules.mjs`, `harness/claude-hooks/tests/ts-deps-workspace.test.mjs`
+
+## 맥락
+
+Orca는 새 작업 공간마다 저장소 루트에서 `pnpm install`을 돌린다. pnpm 12.18.0은 허용 여부를 정하지 않은 빌드 스크립트가 있으면 설치를 마친 뒤 `ERR_PNPM_IGNORED_BUILDS`(`Ignored build scripts: esbuild@0.28.2`)로 exit 1을 낸다. `--frozen-lockfile`을 붙여도, node 20·24 어느 쪽이어도 같다. 이때 pnpm은 `pnpm-workspace.yaml`에 `allowBuilds:` 아래 `esbuild: set this to true or false` 자리표시를 써 넣어 작업 사본을 더럽힌다.
+
+CI(`harness/ci/tools.mjs`), `just check-ts`·`check-lite`·`fresh-node`, 종료 훅의 오프라인 설치(ADR 0018), 묶음 규칙(`docs/agents/bundle-rules.md`)은 모두 `--ignore-scripts`로 설치하므로 이 오류를 만나지 않는다. 그 상태로 tsc, vite 빌드, vitest가 이미 통과하고 있다.
+
+`harness/ts-deps`(ADR 0009)는 `pnpm-workspace.yaml` 내용이 허용 목록과 정확히 같아야 하고, 최상위 `packages` 말고는 어떤 키도 두지 못하게 한다.
+
+## 실측
+
+pnpm 12.18.0, node 24.22.0, macOS arm64. scratchpad의 깨끗한 복제본(`origin/master` 9d82229d)에서 돌렸다.
+
+| 항목 | 명령 | 결과 |
+|---|---|---|
+| 현재 상태 | `pnpm install` | exit 1, `Ignored build scripts: esbuild@0.28.2` |
+| esbuild 스크립트 | `node_modules/.pnpm/esbuild@0.28.2/node_modules/esbuild/package.json` | `postinstall: node install.js` 하나. 플랫폼 바이너리는 선택 의존성 `@esbuild/darwin-arm64@0.28.2`로 이미 설치된다 |
+| 거부 선언 뒤 | `pnpm-workspace.yaml`에 `allowBuilds:` / `  esbuild: false` 를 더하고 `node_modules`를 지운 뒤 `pnpm install` | exit 0, `pnpm-lock.yaml` 변경 없음 |
+| 잠금 고정 | `pnpm install --frozen-lockfile` | exit 0 |
+| 타입 검사 | `pnpm -C apps/desktop exec tsc -p .` | exit 0 |
+| 프런트 빌드 | `pnpm -C apps/desktop exec vite build` | exit 0 |
+| 단위 테스트 일부 | `pnpm -C apps/desktop exec vitest run src/shared/ipc` | 32개 파일, 108개 테스트 통과 |
+| 하네스 | `node harness/ts-deps/check.mjs` | 0 problem(s). `rules.mjs`만 되돌리면 `pnpm-workspace.yaml: line 3/4 is not allowed`로 실패 |
+
+## 결정
+
+| 결정 | 근거 | 버린 대안 | 출처 |
+|---|---|---|---|
+| `pnpm-workspace.yaml`에 `allowBuilds:` 아래 `esbuild: false` 한 줄을 둔다 | esbuild의 `postinstall`은 선택 의존성으로 이미 들어온 플랫폼 바이너리를 확인·최적화할 뿐이다. 스크립트 없이도 vite 빌드와 테스트가 된다(CI가 처음부터 `--ignore-scripts`로 돌았다). 거부를 명시하면 pnpm이 설치를 실패로 끝내지 않고 작업 사본도 바꾸지 않는다. 설치 중에 실행되는 제3자 코드가 늘지 않아 공급망 정책과 같은 방향이다 | `esbuild: true`(설치 때 제3자 스크립트를 돌린다. 이득이 없다), `onlyBuiltDependencies`(pnpm 12에서는 `allowBuilds`가 정식 키), `dangerouslyAllowAllBuilds`, `.npmrc`에 `ignore-scripts=true`(모든 패키지·`pnpm run`까지 스크립트를 꺼서 범위가 넓다), Orca 준비 명령만 `--ignore-scripts`로 바꾸기(저장소 밖 설정이라 다른 사람이 손으로 `pnpm install`을 돌리면 다시 실패한다) | 실측 |
+| `harness/ts-deps`의 `pnpm-workspace.yaml` 허용 내용에 위 두 줄을 더하고, `workspaceProblems`는 최상위 `packages`, 최상위 `allowBuilds`(값 없음), 그 바로 아래 `esbuild: false`(따옴표 없는 값)만 허용한다 | 허용 목록 정확 일치가 이미 내용을 고정하지만, 키 검사도 같은 범위로 좁혀 둔다. `esbuild: true`, 다른 패키지, `onlyBuiltDependencies`, `dangerouslyAllowAllBuilds`는 여전히 실패한다 | `allowBuilds` 아래 아무 키나 허용 | ADR 0009 |
+
+## 결과
+
+- 저장소 루트의 맨 `pnpm install`과 `pnpm install --frozen-lockfile`이 exit 0으로 끝나고 `pnpm-workspace.yaml`을 다시 쓰지 않는다.
+- 새 의존성이 빌드 스크립트를 가지면 pnpm이 다시 `ERR_PNPM_IGNORED_BUILDS`로 실패한다. 그 의존성을 허용 목록에 더하는 변경에서 `allowBuilds`에 `false`(또는 근거를 적은 `true`)를 함께 정한다.
+- 바뀌면 다시 볼 조건: esbuild가 플랫폼 바이너리를 선택 의존성으로 배포하지 않게 되거나, vite가 esbuild 바이너리 없이 동작하지 않게 될 때. pnpm이 `allowBuilds` 키 이름이나 미결정 스크립트 처리 방식을 바꿀 때.
diff --git a/harness/claude-hooks/tests/ts-deps-workspace.test.mjs b/harness/claude-hooks/tests/ts-deps-workspace.test.mjs
new file mode 100644
index 000000000..4eb265c1a
--- /dev/null
+++ b/harness/claude-hooks/tests/ts-deps-workspace.test.mjs
@@ -0,0 +1,44 @@
+import { test } from "node:test";
+import assert from "node:assert/strict";
+import { readFileSync } from "node:fs";
+import { dirname, join } from "node:path";
+import { fileURLToPath } from "node:url";
+import { workspaceProblems } from "../../ts-deps/rules.mjs";
+
+const repoRoot = join(
+  dirname(fileURLToPath(import.meta.url)),
+  "..",
+  "..",
+  "..",
+);
+
+test("the tracked workspace file passes and only esbuild builds are declined", () => {
+  assert.deepEqual(
+    workspaceProblems(
+      readFileSync(join(repoRoot, "pnpm-workspace.yaml"), "utf8"),
+    ),
+    [],
+  );
+  assert.deepEqual(
+    workspaceProblems(
+      "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: false\n",
+    ),
+    [],
+  );
+});
+
+test("workspace build approvals other than declining esbuild fail", () => {
+  for (const yaml of [
+    "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: true\n",
+    "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: 'false'\n",
+    "packages:\n  - apps/desktop\nallowBuilds:\n  other: false\n",
+    "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: false\n  other: true\n",
+    "packages:\n  esbuild: false\n",
+    "esbuild: false\n",
+    "allowBuilds: {}\n",
+    "onlyBuiltDependencies:\n  - esbuild\n",
+    "dangerouslyAllowAllBuilds: true\n",
+  ]) {
+    assert.notDeepEqual(workspaceProblems(yaml), [], yaml);
+  }
+});
diff --git a/harness/ts-deps/allowlist.json b/harness/ts-deps/allowlist.json
index 7722276b4..7da61b825 100644
--- a/harness/ts-deps/allowlist.json
+++ b/harness/ts-deps/allowlist.json
@@ -1,7 +1,7 @@
 {
   "packageManager": "pnpm@12.18.0+sha512.9d7882d5dc82147ecfc4e062aa34834e0ad0296710a1837a1115ae012127d36b7109e321ac1598a1dd0a65597681b1e99917e12ed0d749eae91187943363beb3",
   "files": {
-    "pnpm-workspace.yaml": "packages:\n  - apps/desktop\n",
+    "pnpm-workspace.yaml": "packages:\n  - apps/desktop\nallowBuilds:\n  esbuild: false\n",
     ".npmrc": "manage-package-manager-versions=true\n"
   },
   "forbiddenFiles": [
diff --git a/harness/ts-deps/rules.mjs b/harness/ts-deps/rules.mjs
index c5ebbf17f..babca7bdf 100644
--- a/harness/ts-deps/rules.mjs
+++ b/harness/ts-deps/rules.mjs
@@ -152,6 +152,20 @@ const grammarProblems = (file, lines) =>
         `${file}: line ${line.index + 1} is not in the accepted line grammar: ${JSON.stringify(line.text)}`,
     );
 
+const allowedWorkspaceMappings = [
+  { parent: undefined, depth: 0, key: "packages", value: undefined },
+  { parent: undefined, depth: 0, key: "allowBuilds", value: undefined },
+  { parent: "allowBuilds", depth: 1, key: "esbuild", value: "false" },
+];
+
+const workspaceParent = (lines, line) =>
+  line.depth === 0
+    ? undefined
+    : lines
+        .slice(0, line.index)
+        .filter((other) => other.kind === "mapping" && other.depth === 0)
+        .at(-1)?.key;
+
 export const workspaceProblems = (workspaceYaml) => {
   const lines = yamlLines(workspaceYaml);
   return [
@@ -162,9 +176,14 @@ export const workspaceProblems = (workspaceYaml) => {
         (line) =>
           !(
             line.kind === "mapping" &&
-            line.depth === 0 &&
-            line.key === "packages" &&
-            line.value === undefined
+            line.raw === line.value &&
+            allowedWorkspaceMappings.some(
+              (allowed) =>
+                allowed.depth === line.depth &&
+                allowed.key === line.key &&
+                allowed.value === line.value &&
+                allowed.parent === workspaceParent(lines, line),
+            )
           ),
       )
       .map(
diff --git a/pnpm-workspace.yaml b/pnpm-workspace.yaml
index f97eff80b..cddaca497 100644
--- a/pnpm-workspace.yaml
+++ b/pnpm-workspace.yaml
@@ -1,2 +1,4 @@
 packages:
   - apps/desktop
+allowBuilds:
+  esbuild: false
```
