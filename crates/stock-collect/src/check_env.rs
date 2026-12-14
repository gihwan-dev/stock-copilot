use std::io::Write;

use crate::env::{CollectEnvVar, EnvPresence, EnvRequirement, EnvSource};
use crate::exit::CollectExit;

struct EnvStatus {
    variable: CollectEnvVar,
    presence: EnvPresence,
}

impl EnvStatus {
    const fn missing_required(&self) -> Option<CollectEnvVar> {
        match (self.variable.requirement(), self.presence) {
            (EnvRequirement::Required, EnvPresence::Absent) => Some(self.variable),
            (EnvRequirement::Required, EnvPresence::Present)
            | (
                EnvRequirement::Optional | EnvRequirement::RequiredFromStageTwo,
                EnvPresence::Present | EnvPresence::Absent,
            ) => None,
        }
    }
}

fn statuses<E: EnvSource>(env: &E) -> Vec<EnvStatus> {
    CollectEnvVar::ALL
        .into_iter()
        .map(|variable| EnvStatus {
            variable,
            presence: env.read(variable).presence(),
        })
        .collect()
}

fn write_report<Out: Write>(statuses: &[EnvStatus], out: &mut Out) -> std::io::Result<()> {
    writeln!(out, "환경 변수 확인 결과 (값은 출력하지 않습니다)")?;
    for status in statuses {
        writeln!(
            out,
            "  {} ({}): {}",
            status.variable,
            status.variable.requirement(),
            status.presence
        )?;
    }
    Ok(())
}

fn write_missing<Err: Write>(missing: &[CollectEnvVar], err: &mut Err) {
    for variable in missing {
        crate::write_line(
            err,
            &format!(
                "필수 환경 변수 {variable}가 없습니다. `secret set {}`으로 키체인에 넣은 뒤 `secret run {}={variable} -- stock-collect check-env`로 넘기세요.",
                variable.keychain_name(),
                variable.keychain_name()
            ),
        );
    }
}

pub(crate) fn check_env<E: EnvSource, Out: Write, Err: Write>(
    env: &E,
    out: &mut Out,
    err: &mut Err,
) -> CollectExit {
    let statuses = statuses(env);
    if write_report(&statuses, out).is_err() {
        crate::write_line(err, "표준 출력에 결과를 기록하지 못했습니다.");
        return CollectExit::OutputFailed;
    }
    let missing: Vec<CollectEnvVar> = statuses
        .iter()
        .filter_map(EnvStatus::missing_required)
        .collect();
    if missing.is_empty() {
        CollectExit::Success
    } else {
        write_missing(&missing, err);
        CollectExit::RequiredEnvMissing
    }
}
