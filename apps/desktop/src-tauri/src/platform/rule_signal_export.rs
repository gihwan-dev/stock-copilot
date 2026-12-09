use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use application::{
    ExportFilePath, RetryDelay, RuleSignalExportReceipt, RuleSignalExportWriter, SystemFailure,
    SystemPort, SystemPortError,
};
use domain::RuleSignalExportBundle;

#[cfg(test)]
mod tests;

pub const RULE_SIGNAL_EXPORTS_PARENT: &str = "exports";
pub const RULE_SIGNAL_EXPORTS_SUBDIR: &str = "rule-signals";
pub const LATEST_EXPORT_FILENAME: &str = "rule-signals-latest.json";

const DIR_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[must_use]
pub fn export_directory(app_data_dir: &Path) -> PathBuf {
    app_data_dir
        .join(RULE_SIGNAL_EXPORTS_PARENT)
        .join(RULE_SIGNAL_EXPORTS_SUBDIR)
}

fn map_io_error(error: &std::io::Error) -> SystemPortError {
    let failure = if error.kind() == ErrorKind::PermissionDenied {
        SystemFailure::PermissionDenied
    } else {
        SystemFailure::Unavailable(RetryDelay::Unknown)
    };
    SystemPortError::new(SystemPort::Repository, failure)
}

fn ensure_private_directory(dir: &Path) -> Result<(), SystemPortError> {
    fs::create_dir_all(dir).map_err(|error| map_io_error(&error))?;
    if let Some(parent) = dir.parent()
        && parent
            .file_name()
            .is_some_and(|name| name == RULE_SIGNAL_EXPORTS_PARENT)
    {
        fs::set_permissions(parent, fs::Permissions::from_mode(DIR_MODE))
            .map_err(|error| map_io_error(&error))?;
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(DIR_MODE))
        .map_err(|error| map_io_error(&error))
}

fn write_atomic_private(
    dir: &Path,
    filename: &str,
    contents: &[u8],
) -> Result<PathBuf, SystemPortError> {
    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let temp_path = dir.join(format!(".{filename}.tmp.{pid}.{seq}"));
    let target_path = dir.join(filename);
    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(FILE_MODE)
            .open(&temp_path)?;
        fs::set_permissions(&temp_path, fs::Permissions::from_mode(FILE_MODE))?;
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _removed = fs::remove_file(&temp_path);
        return Err(map_io_error(&error));
    }
    if let Err(error) = fs::rename(&temp_path, &target_path) {
        let _removed = fs::remove_file(&temp_path);
        return Err(map_io_error(&error));
    }
    Ok(target_path)
}

fn dated_filename(bundle: &RuleSignalExportBundle) -> String {
    let date = bundle.generated_at().offset_calendar_date();
    format!(
        "rule-signals-{:04}-{:02}-{:02}.json",
        *date.year().as_i32(),
        *date.month().as_u8(),
        *date.day().as_u8(),
    )
}

#[derive(Debug, Clone)]
pub struct AtomicRuleSignalExporter {
    export_dir: PathBuf,
}

impl AtomicRuleSignalExporter {
    #[must_use]
    pub const fn new(export_dir: PathBuf) -> Self {
        Self { export_dir }
    }

    #[must_use]
    pub fn from_app_data_dir(app_data_dir: &Path) -> Self {
        Self::new(export_directory(app_data_dir))
    }

    pub fn write_sync(
        &self,
        bundle: &RuleSignalExportBundle,
    ) -> Result<RuleSignalExportReceipt, SystemPortError> {
        ensure_private_directory(&self.export_dir)?;
        let json = bundle.to_json();
        let bytes = json.as_str().as_bytes();
        let dated_name = dated_filename(bundle);
        let dated_path = write_atomic_private(&self.export_dir, &dated_name, bytes)?;
        let latest_path = write_atomic_private(&self.export_dir, LATEST_EXPORT_FILENAME, bytes)?;
        Ok(RuleSignalExportReceipt::new(
            bundle.entry_count(),
            bundle.generated_at(),
            ExportFilePath::new(latest_path),
            ExportFilePath::new(dated_path),
        ))
    }
}

impl RuleSignalExportWriter for AtomicRuleSignalExporter {
    async fn write_bundle(
        &self,
        bundle: &RuleSignalExportBundle,
    ) -> Result<RuleSignalExportReceipt, SystemPortError> {
        let exporter = self.clone();
        let owned = bundle.clone();
        tokio::task::spawn_blocking(move || exporter.write_sync(&owned))
            .await
            .map_err(|_error| {
                SystemPortError::new(
                    SystemPort::Repository,
                    SystemFailure::Unavailable(RetryDelay::Unknown),
                )
            })?
    }
}
