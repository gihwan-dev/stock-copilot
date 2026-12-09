use std::future::Future;
use std::path::{Path, PathBuf};

use domain::{RuleSignalExportBundle, RuleSignalExportCount, RuleSignalExportEntry, Timestamp};

use crate::{Clock, SystemPortError};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFilePath(PathBuf);

impl ExportFilePath {
    #[must_use]
    pub const fn new(path: PathBuf) -> Self {
        Self(path)
    }

    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSignalExportReceipt {
    entry_count: RuleSignalExportCount,
    exported_at: Timestamp,
    latest_path: ExportFilePath,
    dated_path: ExportFilePath,
}

impl RuleSignalExportReceipt {
    #[must_use]
    pub const fn new(
        entry_count: RuleSignalExportCount,
        exported_at: Timestamp,
        latest_path: ExportFilePath,
        dated_path: ExportFilePath,
    ) -> Self {
        Self {
            entry_count,
            exported_at,
            latest_path,
            dated_path,
        }
    }

    #[must_use]
    pub const fn entry_count(&self) -> RuleSignalExportCount {
        self.entry_count
    }

    #[must_use]
    pub const fn exported_at(&self) -> Timestamp {
        self.exported_at
    }

    #[must_use]
    pub const fn latest_path(&self) -> &ExportFilePath {
        &self.latest_path
    }

    #[must_use]
    pub const fn dated_path(&self) -> &ExportFilePath {
        &self.dated_path
    }
}

pub trait RuleSignalExportRepository: Send + Sync {
    fn export_entries(
        &self,
    ) -> impl Future<Output = Result<Vec<RuleSignalExportEntry>, SystemPortError>> + Send;
}

pub trait RuleSignalExportWriter: Send + Sync {
    fn write_bundle(
        &self,
        bundle: &RuleSignalExportBundle,
    ) -> impl Future<Output = Result<RuleSignalExportReceipt, SystemPortError>> + Send;
}

#[derive(Debug)]
pub struct ExportRuleSignals<'a, Repository, Writer, TimeSource> {
    repository: &'a Repository,
    writer: &'a Writer,
    clock: &'a TimeSource,
}

impl<'a, Repository, Writer, TimeSource> ExportRuleSignals<'a, Repository, Writer, TimeSource>
where
    Repository: RuleSignalExportRepository,
    Writer: RuleSignalExportWriter,
    TimeSource: Clock,
{
    #[must_use]
    pub const fn new(
        repository: &'a Repository,
        writer: &'a Writer,
        clock: &'a TimeSource,
    ) -> Self {
        Self {
            repository,
            writer,
            clock,
        }
    }

    pub async fn execute(&self) -> Result<RuleSignalExportReceipt, SystemPortError> {
        let entries = self.repository.export_entries().await?;
        let bundle = RuleSignalExportBundle::new(self.clock.now(), entries);
        self.writer.write_bundle(&bundle).await
    }
}
