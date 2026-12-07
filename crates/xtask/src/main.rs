use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

mod arch_check;
mod capability_check;
mod check_support;
mod commit_guard;
mod coverage_check;
mod disable_control;
mod ds_check;
mod fast_check;
mod gen_schema;
mod gen_tokens;
mod git_base;
mod git_hooks;
mod lint_file;
mod manifest_changes;
mod migration_check;
mod mutants_check;
mod nextest_list;
mod private_temp;
mod raw_types;
mod rust_names;
mod source_check;
mod sql_check;
mod test_diff;
mod workspace_sources;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let selected_use = match std::env::var("STOCK_COPILOT_BASE_USE") {
        Ok(value) => git_base::BaseUse::parse(&value),
        Err(std::env::VarError::NotPresent) => Ok(git_base::BaseUse::Ancestor),
        Err(error) => Err(format!("기준 종류를 읽지 못했다: {error}")),
    };
    let base_use = match selected_use {
        Ok(base_use) => base_use,
        Err(failure) => {
            let written =
                writeln!(std::io::stderr().lock(), "{failure}").map(|()| ExitCode::FAILURE);
            return match written {
                Ok(code) => code,
                Err(_) => ExitCode::FAILURE,
            };
        }
    };
    match arguments.as_slice() {
        [command, rest @ ..] if command == "gen-schema" => gen_schema::command(rest),
        [command, rest @ ..] if command == "gen-tokens" => gen_tokens::command(rest),
        [command] if command == "arch-check" => arch_check::command(Path::new("Cargo.toml")),
        [command] if command == "source-check" => source_check::command(),
        [command] if command == "sql-check" => sql_check::command(),
        [command] if command == "ds-check" => ds_check::command(),
        [command, rest @ ..] if command == "coverage-check" => coverage_check::command(rest),
        [command] if command == "migration-check" => migration_check::command(),
        [command] if command == "capability-check" => capability_check::command(),
        [command] if command == "raw-types" => raw_types::command(),
        [command] if command == "disable-check" => disable_control::check_command(),
        [command, rest @ ..] if command == "disable-report" => {
            disable_control::report_command(rest, base_use)
        }
        [command, rest @ ..] if command == "lint-file" => lint_file::command(rest),
        [command] if command == "hooks-installed" => git_hooks::installed_command(),
        [command] if command == "push-base" => git_hooks::push_base_command(),
        [command, just] if command == "push-check" => git_hooks::push_check_command(just),
        [command, base] if command == "require-base" => {
            git_hooks::commit_base::validate_command(base, git_base::BaseUse::Ancestor)
        }
        [command, base] if command == "require-comparison-base" => {
            git_hooks::commit_base::validate_command(base, base_use)
        }
        [command, base, just] if command == "check-fast" => {
            fast_check::command(base, base_use, just)
        }
        [command] if command == "commit-recipe" => git_hooks::commit_base::recipe_command(),
        [command] if command == "commit-base" => git_hooks::commit_base::command(),
        [command, rest @ ..] if command == "commit-guard" => commit_guard::command(rest),
        [command, rest @ ..] if command == "mutants" => mutants_check::command(rest, base_use),
        [command, base, packages @ ..] if command == "test-diff-selected" => {
            test_diff::selected_command(base, packages, base_use)
        }
        [command, rest @ ..] if command == "test-diff" => test_diff::command(rest, base_use),
        [command, rest @ ..] if command == "test-diff-bundle" => test_diff::bundle_command(rest),
        [command, rest @ ..] if command == "test-changes" => test_diff::changes_command(rest),
        [command, rest @ ..] if command == "manifest-changes" => manifest_changes::command(rest),
        _ => arch_check::usage(),
    }
}

#[cfg(test)]
mod arch_check_cases_tests;
#[cfg(test)]
mod data_variants_tests;
#[cfg(test)]
mod formatting_tests;
#[cfg(test)]
mod harness_workspace_tests;
#[cfg(test)]
mod nested_sandbox_tests;
#[cfg(test)]
mod network_sandbox_tests;
#[cfg(test)]
mod rust_lints_tests;
#[cfg(test)]
mod test_changes_tests;
#[cfg(test)]
mod test_runner_tests;
#[cfg(test)]
mod third_party_tests;
#[cfg(test)]
mod workspace_layout_tests;

#[cfg(test)]
mod gen_schema_tests;
