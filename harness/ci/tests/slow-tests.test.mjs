import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { mkdtempSync } from "../test-temp.mjs";
import {
  checkSteps,
  dumpJustfile,
  globMatches,
  renderLine,
  runnerGlobs,
} from "../../check-list/list.mjs";
import {
  MANIFEST_FILE,
  ONLY_SLOW,
  RUNNER_FILE,
  changedFiles,
  entryImports,
  filterVersionOnlyCargoChanges,
  importClosures,
  isWorkspaceVersionOnlyChange,
  manifestProblems,
  modeFor,
  nextestArguments,
  nodeArguments,
  normalizeCargoTomlWorkspaceVersion,
  readManifest,
  selection,
  triggered,
} from "../slow-tests.mjs";
import { macosCargoConfigArgs } from "../linux/exclusions.mjs";

const root = resolve(".");
const manifest = readManifest(root);

const sample = {
  groups: { lint: ["apps/desktop/eslint/"] },
  node: [
    {
      file: "apps/desktop/tests/a.test.mjs",
      name: "slow (a) / b",
      triggers: ["@lint", "harness/a/"],
      reason: "r",
    },
    {
      file: "harness/ci/tests/c.test.mjs",
      name: "slow c",
      triggers: ["harness/c/"],
      reason: "r",
    },
  ],
  nextest: [
    {
      binary: "xtask::bin/xtask",
      name: "m::slow_one",
      triggers: ["harness/one/"],
      reason: "r",
    },
    {
      binary: "xtask::bin/xtask",
      name: "m::slow_two",
      triggers: ["harness/two/"],
      reason: "r",
    },
  ],
};

const gate = (changed) => ({ kind: "gate", changed });

test("the real manifest names existing tests with filled reasons and known trigger groups", () => {
  assert.deepEqual(manifestProblems(manifest, root), []);
  assert.ok(manifest.node.length > 0);
  assert.ok(manifest.nextest.length > 0);
});

test("every slow node test lives in a file a just check runner reaches", () => {
  const globs = runnerGlobs(dumpJustfile(join(root, "justfile")));
  assert.deepEqual(
    manifest.node
      .filter((entry) => !globs.some((glob) => globMatches(glob, entry.file)))
      .map((entry) => entry.file),
    [],
  );
});

test("manifest problems name missing tests, unknown groups, empty triggers and duplicates", () => {
  const broken = {
    groups: { lint: [] },
    node: [
      { ...sample.node[0], name: "absent test", triggers: ["@nothing"] },
      { ...sample.node[0], file: "apps/desktop/tests/none.test.mjs" },
    ],
    nextest: [
      { ...sample.nextest[0], triggers: [] },
      { ...sample.nextest[0], triggers: [] },
      {
        binary: "store-sqlite",
        name: "missing_mod::absent_store_test",
        triggers: ["crates/adapters/store-sqlite/"],
        reason: "r",
      },
      {
        binary: "broker-toss::absent_target",
        name: "tests::external_consumers_cannot_construct_arbitrary_requests_or_origins",
        triggers: ["crates/adapters/broker-toss/"],
        reason: "r",
      },
    ],
  };
  const problems = manifestProblems(broken, root);
  assert.ok(problems.some((problem) => problem.includes("묶음 lint")));
  assert.ok(problems.some((problem) => problem.includes("없는 묶음 @nothing")));
  assert.ok(problems.some((problem) => problem.includes('"absent test"')));
  assert.ok(problems.some((problem) => problem.includes("none.test.mjs")));
  assert.ok(problems.some((problem) => problem.includes("triggers는")));
  assert.ok(problems.some((problem) => problem.includes("두 번 있다")));
  assert.ok(problems.some((problem) => problem.includes("m::slow_one가 없다")));
  assert.ok(
    problems.some((problem) =>
      problem.includes("missing_mod::absent_store_test가 없다"),
    ),
  );
  assert.ok(
    problems.some((problem) =>
      problem.includes("broker-toss::absent_target에 테스트"),
    ),
  );
  assert.deepEqual(manifestProblems({ node: [], nextest: [] }, root), [
    `${MANIFEST_FILE}: groups, node, nextest 세 칸만 있어야 한다`,
  ]);
});

test("manifest problems resolve submodule integration tests and reject non-entry helper folders", () => {
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-integration-"));
  const put = (path, text) => {
    mkdirSync(join(folder, path, ".."), { recursive: true });
    writeFileSync(join(folder, path), text);
  };
  put("Cargo.toml", '[workspace]\nmembers = ["crates/sample"]\n');
  put("crates/sample/Cargo.toml", '[package]\nname = "sample"\n');
  put("crates/sample/tests/single.rs", "#[test]\nfn in_single_file() {}\n");
  put("crates/sample/tests/dir_suite/main.rs", "mod sub;\n");
  put(
    "crates/sample/tests/dir_suite/sub/cases.rs",
    "#[test]\nfn in_dir_submodule() {}\n",
  );
  put("crates/sample/tests/file_suite.rs", "mod sub;\n");
  put(
    "crates/sample/tests/file_suite/sub.rs",
    "#[test]\nfn in_file_submodule() {}\n",
  );
  put(
    "crates/sample/tests/helpers/util.rs",
    "#[test]\nfn in_helper_without_entry() {}\n",
  );
  const entry = (binary, name) => ({
    binary,
    name,
    triggers: ["crates/sample/"],
    reason: "r",
  });
  assert.deepEqual(
    manifestProblems(
      {
        groups: {},
        node: [],
        nextest: [
          entry("sample::single", "in_single_file"),
          entry("sample::dir_suite", "sub::cases::in_dir_submodule"),
          entry("sample::file_suite", "sub::in_file_submodule"),
        ],
      },
      folder,
    ),
    [],
  );
  const problems = manifestProblems(
    {
      groups: {},
      node: [],
      nextest: [
        entry("sample::helpers", "util::in_helper_without_entry"),
        entry("sample::missing", "in_single_file"),
        entry("sample::single", "absent_fn"),
      ],
    },
    folder,
  );
  assert.equal(problems.length, 3);
  assert.ok(
    problems.some((problem) => problem.includes("sample::helpers에 테스트")),
  );
  assert.ok(
    problems.some((problem) => problem.includes("sample::missing에 테스트")),
  );
  assert.ok(problems.some((problem) => problem.includes("absent_fn가 없다")));
  put(
    "harness/claude-hooks/tests/sample-sandbox.test.mjs",
    'sandboxTest(\n  "wrapped sandbox case",\n  () => {},\n);\n',
  );
  assert.deepEqual(
    manifestProblems(
      {
        groups: {},
        node: [
          {
            file: "harness/claude-hooks/tests/sample-sandbox.test.mjs",
            name: "wrapped sandbox case",
            triggers: ["harness/claude-hooks/"],
            reason: "r",
          },
        ],
        nextest: [],
      },
      folder,
    ),
    [],
  );
  assert.equal(
    manifestProblems(
      {
        groups: {},
        node: [
          {
            file: "harness/claude-hooks/tests/sample-sandbox.test.mjs",
            name: "missing sandbox case",
            triggers: ["harness/claude-hooks/"],
            reason: "r",
          },
        ],
        nextest: [],
      },
      folder,
    ).length,
    1,
  );
});

test("a slow test runs in the gate only when its file, a trigger, a group path or the selection itself changed", () => {
  const [entry] = sample.node;
  assert.equal(triggered(sample, entry, []), false);
  assert.equal(triggered(sample, entry, ["crates/domain/src/lib.rs"]), false);
  assert.equal(triggered(sample, entry, ["harness/ab/x"]), false);
  for (const path of [
    "apps/desktop/tests/a.test.mjs",
    "harness/a/data.json",
    "apps/desktop/eslint/rule.mjs",
    MANIFEST_FILE,
    RUNNER_FILE,
  ])
    assert.equal(triggered(sample, entry, [path]), true, path);
});

test("gate node arguments run the whole glob and defer exactly the untriggered slow tests of that glob", () => {
  const planned = nodeArguments(
    sample,
    gate(["harness/c/x"]),
    "apps/desktop/tests/*.test.mjs",
  );
  assert.deepEqual(
    planned.deferred.map((entry) => entry.name),
    ["slow (a) / b"],
  );
  assert.deepEqual(planned.run, []);
  assert.deepEqual(planned.args, [
    "--test",
    "--test-skip-pattern=/^slow \\(a\\) \\/ b$/",
    "apps/desktop/tests/*.test.mjs",
  ]);
  assert.deepEqual(
    nodeArguments(
      sample,
      gate(["harness/a/x"]),
      "apps/desktop/tests/*.test.mjs",
    ).args,
    ["--test", "apps/desktop/tests/*.test.mjs"],
  );
  assert.deepEqual(
    nodeArguments(
      sample,
      { kind: "everything", reason: "r" },
      "apps/desktop/tests/*.test.mjs",
    ).args,
    ["--test", "apps/desktop/tests/*.test.mjs"],
  );
});

test("only-slow node arguments run exactly the slow tests of the glob and nothing when none live there", () => {
  assert.deepEqual(
    nodeArguments(
      sample,
      { kind: "only-slow" },
      "apps/desktop/tests/*.test.mjs",
    ).args,
    [
      "--test",
      "--test-name-pattern=/^slow \\(a\\) \\/ b$/",
      "apps/desktop/tests/a.test.mjs",
    ],
  );
  assert.equal(
    nodeArguments(
      sample,
      { kind: "only-slow" },
      "harness/claude-hooks/tests/*.test.mjs",
    ).args,
    undefined,
  );
});

test("nextest arguments exclude untriggered slow tests in the gate and select only them for the schedule", () => {
  const base = ["nextest", "run", "--workspace", "--locked"];
  assert.deepEqual(nextestArguments(sample, gate(["harness/one/x"])).args, [
    ...base,
    "-E",
    "not ((binary_id(xtask::bin/xtask) & test(=m::slow_two)))",
  ]);
  assert.deepEqual(
    nextestArguments(sample, gate(["harness/one/x", "harness/two/y"])).args,
    base,
  );
  assert.deepEqual(
    nextestArguments(sample, { kind: "everything", reason: "r" }).args,
    base,
  );
  assert.deepEqual(nextestArguments(sample, { kind: "only-slow" }).args, [
    ...base,
    "-E",
    "(binary_id(xtask::bin/xtask) & test(=m::slow_one)) | (binary_id(xtask::bin/xtask) & test(=m::slow_two))",
  ]);
});

test("an empty base or an unreadable base runs every slow test and a commit base reads the diff", () => {
  assert.equal(modeFor(root, "").kind, "everything");
  assert.equal(modeFor(root, ONLY_SLOW).kind, "only-slow");
  assert.equal(modeFor(root, "no-such-commit-xyz").kind, "everything");
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-git-"));
  const git = (...args) =>
    spawnSync(
      "git",
      [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.invalid",
        "-c",
        "commit.gpgsign=false",
        ...args,
      ],
      { cwd: folder, encoding: "utf8" },
    );
  assert.equal(git("init", "-q").status, 0);
  writeFileSync(join(folder, "kept.txt"), "a");
  assert.equal(git("add", ".").status, 0);
  assert.equal(git("commit", "-q", "-m", "a").status, 0);
  mkdirSync(join(folder, "harness/a"), { recursive: true });
  writeFileSync(join(folder, "kept.txt"), "b");
  writeFileSync(join(folder, "harness/a/new.json"), "{}");
  assert.deepEqual(changedFiles(folder, "HEAD").lines, [
    "harness/a/new.json",
    "kept.txt",
  ]);
  assert.deepEqual(modeFor(folder, "HEAD"), {
    kind: "gate",
    changed: ["harness/a/new.json", "kept.txt"],
  });
});

test("node skip and name patterns built by the runner skip or select exactly the named test", () => {
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-node-"));
  const file = join(folder, "probe.test.mjs");
  writeFileSync(
    file,
    [
      'import { test } from "node:test";',
      'test("slow (a) / b", () => {});',
      'test("slow (a) / b and more", () => {});',
      'test("fast", () => {});',
    ].join("\n"),
  );
  const ran = (pattern) => {
    const result = spawnSync(
      process.execPath,
      ["--test", "--test-reporter=tap", pattern, file],
      {
        encoding: "utf8",
        env: Object.fromEntries(
          Object.entries(process.env).filter(
            ([key]) => key !== "NODE_TEST_CONTEXT",
          ),
        ),
      },
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    return result.stdout
      .split("\n")
      .filter((line) => /^ok \d+ - /u.test(line) && !line.includes("# SKIP"))
      .map((line) => line.replace(/^ok \d+ - /u, ""));
  };
  const names = { ...sample.node[0], file: "probe.test.mjs" };
  const local = { ...sample, node: [names] };
  const [, skipFlag] = nodeArguments(local, gate([]), "*.test.mjs").args;
  assert.deepEqual(ran(skipFlag), ["slow (a) / b and more", "fast"]);
  const [, nameFlag] = nodeArguments(
    local,
    { kind: "only-slow" },
    "*.test.mjs",
  ).args;
  assert.deepEqual(ran(nameFlag), ["slow (a) / b"]);
});

const chosenNames = (subject, kind, changed, imports) =>
  selection(subject, kind, { kind: "gate", changed, imports }).run.map(
    (entry) => entry.name,
  );

const nodeNamed = (prefix) =>
  manifest.node
    .filter((entry) => entry.name.startsWith(prefix))
    .map((entry) => entry.name);

test("a helper module imported by a slow test selects that test although no listed trigger names it", () => {
  const imports = entryImports(root, manifest, manifest.node);
  assert.deepEqual(
    Object.values(imports).filter((closure) => closure.problem !== undefined),
    [],
  );
  for (const helper of [
    "apps/desktop/tests/paths.mjs",
    "apps/desktop/tests/ds-runtime-environment.mjs",
    "harness/ci/workflow-policy/check.mjs",
  ])
    assert.deepEqual(chosenNames(manifest, "node", [helper]), [], helper);
  assert.deepEqual(
    chosenNames(manifest, "node", ["apps/desktop/tests/paths.mjs"], imports),
    manifest.node
      .filter((entry) =>
        imports[entry.name].files.includes("apps/desktop/tests/paths.mjs"),
      )
      .map((entry) => entry.name),
  );
  assert.ok(
    chosenNames(manifest, "node", ["apps/desktop/tests/paths.mjs"], imports)
      .length >= 7,
  );
  assert.deepEqual(
    chosenNames(
      manifest,
      "node",
      ["apps/desktop/tests/ds-runtime-environment.mjs"],
      imports,
    ),
    [
      ...nodeNamed("DS04"),
      ...nodeNamed("DS10"),
      ...nodeNamed("DS02"),
      ...nodeNamed("DS19"),
    ],
  );
  assert.deepEqual(
    chosenNames(
      manifest,
      "node",
      ["harness/ci/workflow-policy/check.mjs"],
      imports,
    ),
    nodeNamed("H47"),
  );
  assert.ok(
    chosenNames(
      manifest,
      "node",
      ["harness/ci/managed-temp.mjs"],
      imports,
    ).includes(nodeNamed("DS07")[0]),
  );
  assert.deepEqual(
    chosenNames(manifest, "node", ["crates/domain/src/lib.rs"], imports),
    [],
  );
  const numberWidthSlow = [
    "number widths: every number in the built app is tabular in Chromium and in the system WKWebView",
  ];
  const agentStopSlow = manifest.node
    .filter(
      (entry) =>
        entry.file === "harness/claude-hooks/tests/agent-stop.test.mjs",
    )
    .map((entry) => entry.name);
  assert.equal(agentStopSlow.length, 10);
  for (const uiPath of [
    "apps/desktop/src/shared/ds/tokens.css",
    "apps/desktop/design-tokens/tokens.json",
    "design/fonts/IBMPlexSansKR-Regular.woff2",
    "harness/screen-audit/wk-numbers.swift",
    "harness/screen-audit/number-width.mjs",
    "apps/desktop/package.json",
    "pnpm-lock.yaml",
    "apps/desktop/tests/screen-number-width.test.mjs",
  ]) {
    assert.ok(
      chosenNames(manifest, "node", [uiPath], imports).includes(
        numberWidthSlow[0],
      ),
      uiPath,
    );
  }
  for (const unrelatedToNumberWidth of [
    "crates/domain/src/weekly_review.rs",
    "crates/adapters/store-sqlite/src/weekly_review.rs",
    ".github/workflows/merge-gate.yml",
    "harness/claude-hooks/agent-rules.json",
  ]) {
    assert.equal(
      chosenNames(manifest, "node", [unrelatedToNumberWidth], imports).includes(
        numberWidthSlow[0],
      ),
      false,
      unrelatedToNumberWidth,
    );
  }
  for (const hookPath of [
    ".claude/hooks/lib/check-sandbox.mjs",
    "harness/claude-hooks/agent-rules.json",
    "harness/sandbox/fragment.json",
    "harness/agent-writable.txt",
    "justfile",
    "harness/ci/index-clone.mjs",
    "harness/claude-hooks/tests/agent-stop.test.mjs",
  ]) {
    const selected = chosenNames(manifest, "node", [hookPath], imports);
    for (const name of agentStopSlow)
      assert.ok(selected.includes(name), `${hookPath} -> ${name}`);
  }
  assert.ok(
    chosenNames(manifest, "node", ["pnpm-lock.yaml"], imports).includes(
      "a postinstall script is skipped by the hook's offline install and cannot read secrets",
    ),
  );
  for (const unrelatedToHooks of [
    "crates/domain/src/weekly_review.rs",
    "apps/desktop/src/app/App.tsx",
    ".github/workflows/merge-gate.yml",
  ]) {
    const selected = chosenNames(manifest, "node", [unrelatedToHooks], imports);
    for (const name of agentStopSlow)
      assert.equal(
        selected.includes(name),
        false,
        `${unrelatedToHooks} -> ${name}`,
      );
  }
  const storeMappingSlow = [
    "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
    "instrument_mapping_contract_tests::sqlite_store_passes_shared_concurrency_contracts_across_two_connections",
    "instrument_mapping_tests::validate_ledger_accepts_valid_unindexed_rows_and_rejects_duplicate_overlap_or_shared_id",
    "instrument_mapping_tests::open_rejects_tampered_mapping_schema_objects",
    "instrument_mapping_history_tests::open_and_history_reads_reject_extra_action_and_next_columns_on_events",
    "instrument_mapping_history_tests::open_and_history_reads_reject_cross_kind_action_columns_and_plus_share_count",
    "instrument_mapping_history_tests::open_and_history_reads_reject_tampered_event_overflow_date_disclosure_note_and_time",
    "instrument_mapping_correction_tests::sqlite_store_passes_all_seven_two_connection_correction_races_and_reopen",
    "instrument_mapping_history_tests::open_rejects_tampered_0009_schema_objects",
    "instrument_mapping_history_tests::open_and_history_reads_reject_tampered_event_seq_kind_and_action_columns",
    "instrument_mapping_history_tests::open_and_history_reads_reject_missing_action_and_next_fields_and_non_positive_seq",
    "transactions_tests::transaction_corruption_fails_closed",
    "instrument_mapping_tests::open_and_operations_reject_corrupted_column_values",
    "instrument_mapping_tests::open_rejects_corrupted_issuer_cursor_with_intact_schema",
    "instrument_mapping_contract_tests::sqlite_store_passes_shared_concurrency_contracts_on_single_connection",
    "instrument_mapping_tests::large_ledger_reopens_and_resolves_indexed_entries_accurately",
    "instrument_mapping_tests::injected_write_failures_and_zero_row_effects_roll_back_cleanly",
  ];
  const storeMigrationSlow = [
    "migration_tests::corrupt_ledger_and_future_database_fail_open",
  ];
  const storeMappingWithPorts = [
    "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
    "instrument_mapping_contract_tests::sqlite_store_passes_shared_concurrency_contracts_across_two_connections",
    "instrument_mapping_history_tests::open_and_history_reads_reject_extra_action_and_next_columns_on_events",
    "instrument_mapping_history_tests::open_and_history_reads_reject_cross_kind_action_columns_and_plus_share_count",
    "instrument_mapping_history_tests::open_and_history_reads_reject_tampered_event_overflow_date_disclosure_note_and_time",
    "instrument_mapping_correction_tests::sqlite_store_passes_all_seven_two_connection_correction_races_and_reopen",
    "instrument_mapping_history_tests::open_and_history_reads_reject_tampered_event_seq_kind_and_action_columns",
    "instrument_mapping_history_tests::open_and_history_reads_reject_missing_action_and_next_fields_and_non_positive_seq",
    "instrument_mapping_contract_tests::sqlite_store_passes_shared_concurrency_contracts_on_single_connection",
  ];
  const storeBoundarySlow = [
    "proposal_boundary_tests::proposal_repository_never_accepts_or_returns_validated_proposals",
    "signal_store_boundary_tests::signal_store_never_accepts_or_returns_validated_proposals",
  ];
  const storeMappingAllOrdered = [
    ...storeMappingSlow.slice(0, 9),
    ...storeMigrationSlow,
    ...storeMappingSlow.slice(9),
  ];
  const allStoreSlow = [...storeBoundarySlow, ...storeMappingAllOrdered];
  const linuxCompileBoundarySlow = [
    "tests::external_consumers_cannot_construct_arbitrary_requests_or_origins",
    "tests::mapping_repository_port_rejects_symbol_or_raw_instrument_id_candidates",
    "tests::correction_port_enforces_single_use_and_rejects_unconfirmed_prompts_at_compile_time",
    "tests::sealed_order_types_cannot_be_forged_cloned_serialized_or_reused",
  ];
  const srcTauriTossAssemblySlow = [
    "toss_assembly_tests::first_run_with_odd_master_rows_still_shows_every_holding",
    "toss_assembly_tests::connected_toss_loads_both_masters_then_stores_converted_holdings_and_names",
    "toss_assembly_tests::pasted_keys_reach_fake_toss_then_ip_retry_connects_and_selects_the_brokerage_account",
  ];
  const srcTauriResidencySlow = [
    "tests::residency::second_instance_raises_hidden_main_window_on_primary_app",
    "tests::residency::closing_main_window_hides_and_keeps_running_until_explicit_quit",
  ];
  const srcTauriExitSlow = [
    "tests::exit::run_app_dispatches_the_real_mock_exit_event_and_waits_for_cleanup",
    "product_bus_tests::product_event_bus_turns_each_new_signal_into_one_macos_notification",
    "pr7a_runtime_wiring_tests::rel8_warm_chat_prewarm_rejects_upgraded_cli_and_keeps_self_check_blocked",
    "pr7a_runtime_wiring_tests::rel8_warm_chat_rejects_corrupted_ledger_on_send_and_prewarm",
  ];
  const srcTauriAntigravitySlow = [
    "antigravity::contract_tests::analysis_allows_denied_foreign_mcp_attempt",
    "antigravity::contract_tests::analysis_early_eof_after_text_delta_without_result_fails",
    "antigravity::contract_tests::analysis_falls_back_to_result_response_when_no_text_delta_was_streamed",
    "antigravity::contract_tests::analysis_is_refused_without_spawning",
    "antigravity::contract_tests::uninterrupted_slow_run_finishes_with_its_answer",
    "antigravity::contract_tests::finished_run_does_not_unregister_a_newer_run_with_the_same_id",
    "antigravity::contract_tests::effort_flag_matches_model_capabilities_and_clamps_carbon_xhigh_to_high",
    "antigravity::contract_tests::shutdown_kills_every_running_group_and_refuses_to_start_another",
  ];
  const srcTauriWebModelSlow = [
    "ai_runtime::web_model_tests::a_transient_failure_is_checked_again_on_a_request_after_the_retry_delay",
    "ai_runtime::web_model_tests::a_missing_api_key_is_a_settled_cause_with_its_own_state",
    "ai_runtime::web_model_tests::a_rejected_init_stays_blocked_until_the_collection_model_is_set_again",
    "ai_runtime::web_model_tests::a_new_round_waits_for_the_running_check_so_only_one_check_runs_at_a_time",
  ];
  const srcTauriResidencyExitSlow = [
    ...srcTauriResidencySlow,
    ...srcTauriExitSlow,
  ];
  const allSrcTauriSlow = [
    ...srcTauriTossAssemblySlow,
    ...srcTauriResidencyExitSlow,
    ...srcTauriAntigravitySlow,
    ...srcTauriWebModelSlow,
  ];
  for (const unrelated of [
    "apps/desktop/src/App.tsx",
    "docs/design.md",
    "crates/daemon-protocol/src/lib.rs",
    "crates/mcp-bridge/src/main.rs",
  ])
    assert.deepEqual(
      chosenNames(manifest, "nextest", [unrelated]),
      [],
      unrelated,
    );
  for (const srcTauriUnrelatedToTossAndAi of [
    "apps/desktop/src-tauri/src/ipc/scorecard.rs",
    "apps/desktop/src-tauri/src/weekly_review_flow.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [srcTauriUnrelatedToTossAndAi]),
      srcTauriResidencyExitSlow,
      srcTauriUnrelatedToTossAndAi,
    );
  }
  for (const sourcesOrTlsPath of [
    "crates/adapters/sources/src/lib.rs",
    "crates/adapters/opendart-tls/src/lib.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [sourcesOrTlsPath]),
      [...srcTauriTossAssemblySlow, ...srcTauriResidencyExitSlow],
      sourcesOrTlsPath,
    );
  }
  for (const tossAndResidencySrcPath of [
    "apps/desktop/src-tauri/src/main.rs",
    "apps/desktop/src-tauri/src/toss_link.rs",
    "apps/desktop/src-tauri/src/database.rs",
    "apps/desktop/src-tauri/src/ports.rs",
    "apps/desktop/src-tauri/src/order_tracking.rs",
    "crates/adapters/platform-macos/src/lib.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [tossAndResidencySrcPath]),
      [...srcTauriTossAssemblySlow, ...srcTauriResidencyExitSlow],
      tossAndResidencySrcPath,
    );
  }
  for (const tossStorePath of [
    "crates/adapters/store-sqlite/src/portfolio_store.rs",
    "crates/adapters/store-sqlite/src/holdings.rs",
    "crates/adapters/store-sqlite/src/master_store.rs",
    "crates/adapters/store-sqlite/src/weekly_review.rs",
    "crates/adapters/store-sqlite/src/briefing.rs",
    "crates/adapters/store-sqlite/src/chat.rs",
    "crates/adapters/store-sqlite/src/estimates.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [tossStorePath]),
      [
        ...storeBoundarySlow,
        ...srcTauriTossAssemblySlow,
        ...srcTauriResidencyExitSlow,
      ],
      tossStorePath,
    );
  }
  for (const domainClosurePath of [
    "crates/domain/src/portfolio_valuation.rs",
    "crates/domain/src/storage_records.rs",
    "crates/domain/src/settled_row_set.rs",
    "crates/domain/src/transaction_response.rs",
    "crates/domain/src/transaction_order.rs",
    "crates/domain/src/account_id.rs",
    "crates/domain/src/exact_arithmetic.rs",
    "crates/domain/src/preferred_share.rs",
    "crates/domain/src/weekly_review.rs",
    "crates/domain/src/proposal.rs",
    "crates/domain/src/draft_restore.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [domainClosurePath]),
      [
        ...storeBoundarySlow,
        ...storeMigrationSlow,
        "transactions_tests::transaction_corruption_fails_closed",
        ...linuxCompileBoundarySlow,
        ...allSrcTauriSlow,
      ],
      domainClosurePath,
    );
  }
  for (const applicationClosurePath of [
    "crates/application/src/storage_ports.rs",
    "crates/application/src/sync_transactions.rs",
    "crates/application/src/observations.rs",
    "crates/application/src/transaction_observation.rs",
    "crates/application/src/transaction_schedule.rs",
    "crates/application/src/secret_port.rs",
    "crates/application/src/ai_preferences.rs",
    "crates/application/src/weekly_review.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [applicationClosurePath]),
      [
        ...storeBoundarySlow,
        ...storeMigrationSlow,
        "transactions_tests::transaction_corruption_fails_closed",
        ...linuxCompileBoundarySlow,
        ...allSrcTauriSlow,
      ],
      applicationClosurePath,
    );
  }
  for (const residencyExitOnlyPath of [
    "apps/desktop/src-tauri/src/tests/residency.rs",
    "apps/desktop/src-tauri/src/tests/exit.rs",
    "apps/desktop/src-tauri/src/startup.rs",
    "apps/desktop/src-tauri/src/unavailable.rs",
    "crates/scheduler/src/lib.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [residencyExitOnlyPath]),
      srcTauriResidencyExitSlow,
      residencyExitOnlyPath,
    );
  }
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "apps/desktop/src-tauri/src/security.rs",
    ]),
    [...srcTauriResidencyExitSlow, ...srcTauriAntigravitySlow],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "apps/desktop/src-tauri/src/mcp_research.rs",
    ]),
    [...srcTauriResidencyExitSlow, ...srcTauriAntigravitySlow],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "apps/desktop/src-tauri/src/diagnostics_log.rs",
    ]),
    allSrcTauriSlow,
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "apps/desktop/src-tauri/src/broker_link.rs",
    ]),
    [
      ...srcTauriTossAssemblySlow,
      ...srcTauriResidencyExitSlow,
      ...srcTauriAntigravitySlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["crates/mcp-server/src/lib.rs"]),
    [
      ...srcTauriResidencyExitSlow,
      ...srcTauriAntigravitySlow,
      ...srcTauriWebModelSlow,
    ],
  );
  for (const aiRuntimePath of [
    "apps/desktop/src-tauri/src/antigravity/contract_tests.rs",
    "apps/desktop/src-tauri/src/task_models.rs",
    "apps/desktop/src-tauri/src/ai_runtime/web_model.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [aiRuntimePath]),
      [
        ...srcTauriResidencyExitSlow,
        ...srcTauriAntigravitySlow,
        ...srcTauriWebModelSlow,
      ],
      aiRuntimePath,
    );
  }
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["crates/testkit/src/fake_ai_cli.rs"]),
    [
      ...storeBoundarySlow,
      "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
      ...linuxCompileBoundarySlow,
      ...allSrcTauriSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["apps/desktop/src-tauri/src/lib.rs"]),
    allSrcTauriSlow,
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/testkit-ports/src/chat_fakes.rs",
    ]),
    [
      ...storeBoundarySlow,
      "transactions_tests::transaction_corruption_fails_closed",
      ...allSrcTauriSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["crates/testkit-ports/src/script.rs"]),
    [
      ...storeBoundarySlow,
      "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
      "instrument_mapping_correction_tests::sqlite_store_passes_all_seven_two_connection_correction_races_and_reopen",
      "transactions_tests::transaction_corruption_fails_closed",
      ...allSrcTauriSlow,
    ],
  );
  for (const sharedPath of [
    "crates/domain/src/lib.rs",
    "crates/domain/Cargo.toml",
    "crates/application/src/lib.rs",
    "crates/application/Cargo.toml",
    "Cargo.lock",
    "Cargo.toml",
    ".cargo/config.toml",
    ".config/nextest.toml",
    "rust-toolchain.toml",
  ]) {
    const selected = chosenNames(manifest, "nextest", [sharedPath]);
    for (const name of [
      ...allStoreSlow,
      ...linuxCompileBoundarySlow,
      ...allSrcTauriSlow,
    ])
      assert.ok(selected.includes(name), `${sharedPath} -> ${name}`);
  }
  for (const storeCorePath of [
    "crates/adapters/store-sqlite/src/shared.rs",
    "crates/adapters/store-sqlite/src/worker.rs",
    "crates/adapters/store-sqlite/src/migration.rs",
    "crates/adapters/store-sqlite/src/fts_schema.rs",
    "crates/adapters/store-sqlite/src/sql/estimates.rs",
    "crates/adapters/store-sqlite/src/sql/instrument_mapping.rs",
    "crates/adapters/store-sqlite/migrations/0009_instrument_mapping_history.sql",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [storeCorePath]),
      [
        ...allStoreSlow,
        ...srcTauriTossAssemblySlow,
        ...srcTauriResidencyExitSlow,
      ],
      storeCorePath,
    );
  }
  for (const storeAllPath of [
    "crates/adapters/store-sqlite/Cargo.toml",
    "crates/adapters/store-sqlite/src/lib.rs",
    "crates/adapters/store-sqlite/src/tests.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [storeAllPath]),
      [
        ...allStoreSlow,
        ...srcTauriTossAssemblySlow,
        ...srcTauriResidencyExitSlow,
      ],
      storeAllPath,
    );
  }
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["crates/domain/src/lib.rs"]),
    [...allStoreSlow, ...linuxCompileBoundarySlow, ...allSrcTauriSlow],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/domain/src/instrument_mapping.rs",
    ]),
    [...allStoreSlow, ...linuxCompileBoundarySlow, ...allSrcTauriSlow],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/domain/src/instrument_mapping_change/history_cases.rs",
    ]),
    [
      "arch_check::structural::tests::real_workspace_passes_structural_check",
      ...allStoreSlow,
      ...linuxCompileBoundarySlow,
      ...allSrcTauriSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/application/src/instrument_mapping.rs",
    ]),
    [...allStoreSlow, ...linuxCompileBoundarySlow, ...allSrcTauriSlow],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["crates/testkit/src/lib.rs"]),
    [
      ...storeBoundarySlow,
      "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
      ...linuxCompileBoundarySlow,
      ...allSrcTauriSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/adapters/broker-toss/src/lib.rs",
    ]),
    [
      "tests::external_consumers_cannot_construct_arbitrary_requests_or_origins",
      ...srcTauriTossAssemblySlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/adapters/broker-toss-schema/src/lib.rs",
    ]),
    [
      "tests::external_consumers_cannot_construct_arbitrary_requests_or_origins",
      ...srcTauriTossAssemblySlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", ["crates/order-execution/src/lib.rs"]),
    ["tests::sealed_order_types_cannot_be_forged_cloned_serialized_or_reused"],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/testkit-ports/src/contracts/instrument_mapping.rs",
    ]),
    [
      ...storeBoundarySlow,
      ...storeMappingWithPorts.slice(0, 8),
      "transactions_tests::transaction_corruption_fails_closed",
      ...storeMappingWithPorts.slice(8),
      ...allSrcTauriSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/testkit-ports/src/contracts/instrument_mapping_correction.rs",
    ]),
    [
      ...storeBoundarySlow,
      "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
      "instrument_mapping_correction_tests::sqlite_store_passes_all_seven_two_connection_correction_races_and_reopen",
      "transactions_tests::transaction_corruption_fails_closed",
      ...allSrcTauriSlow,
    ],
  );
  for (const memoryPath of [
    "crates/testkit-ports/src/memory.rs",
    "crates/testkit-ports/src/memory/estimates.rs",
    "crates/testkit-ports/src/memory/signal_repository.rs",
  ]) {
    assert.deepEqual(
      chosenNames(manifest, "nextest", [memoryPath]),
      [
        ...storeBoundarySlow,
        "instrument_mapping_correction_tests::domain_memory_and_sqlite_match_across_state_machine_differential_sequences",
        "instrument_mapping_correction_tests::sqlite_store_passes_all_seven_two_connection_correction_races_and_reopen",
        "transactions_tests::transaction_corruption_fails_closed",
        ...allSrcTauriSlow,
      ],
      memoryPath,
    );
  }
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/adapters/store-sqlite/src/signals.rs",
    ]),
    [
      ...storeBoundarySlow,
      ...srcTauriTossAssemblySlow,
      ...srcTauriResidencyExitSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/adapters/store-sqlite/src/signals/draft_ops.rs",
    ]),
    [
      ...storeBoundarySlow,
      ...srcTauriTossAssemblySlow,
      ...srcTauriResidencyExitSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/adapters/store-sqlite/src/instrument_mapping.rs",
    ]),
    [
      ...allStoreSlow,
      ...srcTauriTossAssemblySlow,
      ...srcTauriResidencyExitSlow,
    ],
  );
  assert.deepEqual(
    chosenNames(manifest, "nextest", [
      "crates/adapters/store-sqlite/tests/proposal-boundaries/draft.txt",
    ]),
    [
      ...storeBoundarySlow,
      ...srcTauriTossAssemblySlow,
      ...srcTauriResidencyExitSlow,
    ],
  );
  assert.ok(
    chosenNames(manifest, "nextest", [
      "harness/arch-check/rules.toml",
    ]).includes(
      "arch_check::structural::tests::real_workspace_passes_structural_check",
    ),
  );
  assert.ok(
    chosenNames(manifest, "nextest", [
      "harness/ci/linux/exclusions.json",
    ]).includes(
      "arch_check::structural::tests::real_workspace_passes_structural_check",
    ),
  );
  assert.ok(
    chosenNames(manifest, "nextest", [
      "crates/xtask/src/arch_check/structural.rs",
    ]).includes(
      "arch_check::structural::tests::real_workspace_passes_structural_check",
    ),
  );
  assert.deepEqual(chosenNames(manifest, "nextest", [".gitignore"]), [
    "git_hooks::tests::commit_guard_ignores_build_outputs_listed_in_the_real_gitignore",
  ]);
  const sandboxBypassTest =
    "network_sandbox_tests::cargo_run_does_not_use_the_sandbox";
  for (const sandboxPath of [
    ".cargo/config.toml",
    ".config/nextest.toml",
    "crates/toss-smoke/src/main.rs",
    "crates/xtask/src/network_sandbox_tests.rs",
    "harness/sandbox/network.sb",
    "rust-toolchain.toml",
  ]) {
    assert.ok(
      chosenNames(manifest, "nextest", [sandboxPath]).includes(
        sandboxBypassTest,
      ),
      sandboxPath,
    );
  }
  for (const releasePath of ["Cargo.toml", "Cargo.lock"]) {
    assert.equal(
      chosenNames(manifest, "nextest", [releasePath]).includes(
        sandboxBypassTest,
      ),
      false,
      releasePath,
    );
  }
  assert.deepEqual(chosenNames(manifest, "nextest", ["lefthook.yml"]), [
    "git_hooks::tests::commit_guard_ignores_build_outputs_listed_in_the_real_gitignore",
    "git_hooks::tests::commit_guard_refuses_content_that_lives_only_in_the_index",
  ]);
  assert.equal(
    chosenNames(manifest, "nextest", ["crates/xtask/src/main.rs"]).some(
      (name) =>
        allStoreSlow.includes(name) || linuxCompileBoundarySlow.includes(name),
    ),
    false,
  );
});

test("imports are followed through helpers and modules under trigger folders, and an unreadable import selects the test", () => {
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-imports-"));
  const put = (path, text) => {
    mkdirSync(join(folder, path, ".."), { recursive: true });
    writeFileSync(join(folder, path), text);
  };
  put(
    "t/fine.test.mjs",
    [
      'import { a } from "./helper.mjs";',
      'import { readFileSync } from "node:fs";',
      'import assert from "node:assert/strict";',
      "const text = 'import { gone } from \"./gone.mjs\";';",
      "export { a, readFileSync, assert, text };",
    ].join("\n"),
  );
  put("t/helper.mjs", 'export { b as a } from "../h/deep.mjs";');
  put("h/deep.mjs", "export const b = 1;");
  put("tool/run.mjs", 'import "../h/tool-helper.mjs";');
  put("h/tool-helper.mjs", "export {};");
  put("t/missing.test.mjs", 'import "./gone.mjs";');
  put("t/broken.test.mjs", "import { from;");
  put("t/outside.test.mjs", 'import "../../outside.mjs";');
  put("t/absolute.test.mjs", 'import "/etc/hosts.mjs";');
  const entry = (file, triggers = ["unrelated/"]) => ({
    file,
    name: file,
    triggers,
    reason: "r",
  });
  const local = {
    groups: {},
    node: [
      entry("t/fine.test.mjs", ["tool/"]),
      entry("t/missing.test.mjs"),
      entry("t/broken.test.mjs"),
      entry("t/outside.test.mjs"),
      entry("t/absolute.test.mjs"),
    ],
    nextest: [],
  };
  const imports = entryImports(folder, local, local.node);
  assert.deepEqual(imports["t/fine.test.mjs"], {
    files: ["h/deep.mjs", "h/tool-helper.mjs", "t/helper.mjs"],
  });
  for (const name of [
    "t/missing.test.mjs",
    "t/broken.test.mjs",
    "t/outside.test.mjs",
    "t/absolute.test.mjs",
  ])
    assert.notEqual(imports[name].problem, undefined, name);
  assert.deepEqual(chosenNames(local, "node", ["elsewhere.txt"], imports), [
    "t/missing.test.mjs",
    "t/broken.test.mjs",
    "t/outside.test.mjs",
    "t/absolute.test.mjs",
  ]);
  for (const changed of ["h/deep.mjs", "h/tool-helper.mjs", "t/helper.mjs"])
    assert.ok(
      chosenNames(local, "node", [changed], imports).includes(
        "t/fine.test.mjs",
      ),
      changed,
    );
  assert.notEqual(
    importClosures(folder, ["t/fine.test.mjs"], () => ({}))["t/fine.test.mjs"]
      .problem,
    undefined,
  );
});

test("the scheduled recipe runs under the temp audit and covers exactly the runners the gate selects from", () => {
  const dump = dumpJustfile(join(root, "justfile"));
  const lines = (recipe) => dump.recipes[recipe].body.map(renderLine);
  assert.deepEqual(lines("slow-tests").slice(-1), [
    'node harness/ci/temp-audit.mjs "{{just_executable()}}" slow-tests-audited',
  ]);
  const gated = checkSteps(dump)
    .map((step) =>
      /^node harness\/ci\/slow-tests\.mjs \{\{quote\(base\)\}\} (.+)$/u.exec(
        step.command ?? "",
      ),
    )
    .filter((match) => match !== null)
    .map((match) => match[1])
    .sort();
  const scheduled = lines("slow-tests-audited")
    .map((line) =>
      new RegExp(`^node ${RUNNER_FILE} ${ONLY_SLOW} (.+)$`, "u").exec(line),
    )
    .filter((match) => match !== null)
    .map((match) => match[1])
    .sort();
  assert.ok(gated.includes("nextest"));
  assert.ok(gated.length >= 4);
  assert.deepEqual(scheduled, gated);
});

test("version-only Cargo.toml and Cargo.lock changes are filtered out while real dependency or profile changes stay fail-closed", () => {
  const folder = mkdtempSync(join(tmpdir(), "slow-tests-version-bump-"));
  mkdirSync(join(folder, "crates", "alpha"), { recursive: true });
  writeFileSync(
    join(folder, "crates", "alpha", "Cargo.toml"),
    '[package]\nname = "alpha"\nversion.workspace = true\n',
  );
  const cargoBefore = [
    "[workspace]",
    'members = ["crates/alpha"]',
    "",
    "[workspace.package]",
    'version = "0.5.34"',
    "",
    "[workspace.dependencies]",
    'serde = "1.0.0"',
    "",
  ].join("\n");
  const cargoAfter = cargoBefore.replace("0.5.34", "0.5.35");
  const lockBefore = [
    "[[package]]",
    'name = "alpha"',
    'version = "0.5.34"',
    'dependencies = ["serde"]',
    "",
    "[[package]]",
    'name = "serde"',
    'version = "1.0.0"',
    'source = "registry+https://github.com/rust-lang/crates.io-index"',
    "",
  ].join("\n");
  const lockAfter = lockBefore.replace("0.5.34", "0.5.35");

  writeFileSync(join(folder, "Cargo.toml"), cargoAfter);
  writeFileSync(join(folder, "Cargo.lock"), lockAfter);

  assert.equal(
    normalizeCargoTomlWorkspaceVersion(cargoBefore),
    normalizeCargoTomlWorkspaceVersion(cargoAfter),
  );
  assert.equal(normalizeCargoTomlWorkspaceVersion("[package]\n"), undefined);

  const readBase = (_root, _base, path) =>
    path === "Cargo.toml"
      ? cargoBefore
      : path === "Cargo.lock"
        ? lockBefore
        : undefined;

  assert.equal(
    isWorkspaceVersionOnlyChange(folder, "base", "Cargo.toml", readBase),
    true,
  );
  assert.equal(
    isWorkspaceVersionOnlyChange(folder, "base", "Cargo.lock", readBase),
    true,
  );
  assert.deepEqual(
    filterVersionOnlyCargoChanges(
      folder,
      "base",
      ["Cargo.toml", "Cargo.lock", "apps/desktop/src-tauri/tauri.conf.json"],
      readBase,
    ),
    ["apps/desktop/src-tauri/tauri.conf.json"],
  );

  assert.equal(
    isWorkspaceVersionOnlyChange(folder, "base", "Cargo.toml", () => undefined),
    false,
  );

  writeFileSync(
    join(folder, "Cargo.toml"),
    `${cargoAfter}\n[profile.dev]\nopt-level = 1\n`,
  );
  assert.equal(
    isWorkspaceVersionOnlyChange(folder, "base", "Cargo.toml", readBase),
    false,
  );

  writeFileSync(
    join(folder, "Cargo.lock"),
    lockAfter.replace('version = "1.0.0"', 'version = "1.0.1"'),
  );
  assert.equal(
    isWorkspaceVersionOnlyChange(folder, "base", "Cargo.lock", readBase),
    false,
  );

  const macosNextest = nextestArguments(
    sample,
    { kind: "gate", changed: [] },
    "package(store-sqlite)",
    ["store-sqlite"],
    undefined,
    undefined,
    macosCargoConfigArgs(),
  );
  assert.ok(
    macosNextest.args.includes(
      "profile.dev.package.libsqlite3-sys.opt-level=2",
    ),
  );
});

test("every trigger path in slow-tests.json groups and entries exists in the repository", () => {
  const missing = [];
  const checkTrigger = (label, trigger) => {
    if (trigger.startsWith("@")) return;
    if (trigger === "apps/desktop/tsconfig") {
      if (!existsSync(join(root, "apps/desktop/tsconfig.json"))) {
        missing.push(`${label}: ${trigger}`);
      }
      return;
    }
    const target = trigger.endsWith("/") ? trigger.slice(0, -1) : trigger;
    if (!existsSync(join(root, target))) {
      missing.push(`${label}: ${trigger}`);
    }
  };
  for (const [group, triggers] of Object.entries(manifest.groups)) {
    for (const trigger of triggers) checkTrigger(`@${group}`, trigger);
  }
  for (const kind of ["node", "nextest"]) {
    for (const entry of manifest[kind]) {
      for (const trigger of entry.triggers) {
        checkTrigger(`${kind}:${entry.name}`, trigger);
      }
    }
  }
  assert.deepEqual(missing, []);
});

test("src-tauri slow-test groups cover every reachable workspace crate dependency from Cargo.toml", () => {
  const collectWorkspaceDeps = (crateDir, seen = new Set()) => {
    const manifestPath = join(root, crateDir, "Cargo.toml");
    const text = readFileSync(manifestPath, "utf8");
    for (const match of text.matchAll(/path\s*=\s*"([^"]+)"/gu)) {
      const targetDir = resolve(join(root, crateDir), match[1])
        .slice(root.length + 1)
        .replace(/\\/gu, "/");
      if (!existsSync(join(root, targetDir, "Cargo.toml"))) continue;
      if (!seen.has(targetDir)) {
        seen.add(targetDir);
        collectWorkspaceDeps(targetDir, seen);
      }
    }
    return seen;
  };
  const transitiveDeps = collectWorkspaceDeps("apps/desktop/src-tauri");
  const coveredBySrcTauriGroups = new Set([
    ...manifest.groups["src-tauri-core"],
    ...manifest.groups["src-tauri-toss-assembly"],
    ...manifest.groups["src-tauri-residency-exit"],
    ...manifest.groups["src-tauri-antigravity"],
    ...manifest.groups["src-tauri-web-model"],
  ]);
  const unreachableInSlowGroups = new Set([
    "crates/approval-command",
    "crates/order-execution",
  ]);
  for (const depDir of transitiveDeps) {
    if (unreachableInSlowGroups.has(depDir)) continue;
    assert.ok(
      coveredBySrcTauriGroups.has(`${depDir}/`),
      `src-tauri transitive workspace dependency missing from slow-tests groups: ${depDir}/`,
    );
  }
  for (const warmWiringDep of [
    "crates/application",
    "crates/domain",
    "crates/testkit",
    "crates/testkit-ports",
    "crates/adapters/ai-claude-code",
    "crates/adapters/ai-codex",
    "crates/adapters/opendart-tls",
    "crates/adapters/platform-macos",
    "crates/adapters/secrets-keychain",
    "crates/adapters/sources",
    "crates/adapters/store-sqlite",
    "crates/mcp-server",
    "crates/scheduler",
  ]) {
    const selected = chosenNames(manifest, "nextest", [
      `${warmWiringDep}/src/lib.rs`,
    ]);
    assert.ok(
      selected.includes(
        "pr7a_runtime_wiring_tests::rel8_warm_chat_prewarm_rejects_upgraded_cli_and_keeps_self_check_blocked",
      ),
      warmWiringDep,
    );
    assert.ok(
      selected.includes(
        "pr7a_runtime_wiring_tests::rel8_warm_chat_rejects_corrupted_ledger_on_send_and_prewarm",
      ),
      warmWiringDep,
    );
  }
});
