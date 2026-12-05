//! M12-A: verifiable, read-only export document.
//!
//! `ExportV1` is built from already-collected facts. This module is pure: it
//! does not read files, spawn processes, touch the clock, network or environment.
//! Snapshot collection and redaction projection belong to later M12 packages.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use std::path::{Component, Path};

use crate::edit::snapshot::{Outcome, Snapshot, SNAPSHOT_FORMAT_VERSION};
use crate::flake::FlakeSnapshot;
use crate::machine_profile::{DistributionInfo, MachineProfileV1};
use crate::migration::Sha256Hex;
use crate::profile::{Fact, ProfileUnknown, ProfileUnknownCode, ProfileV1};

const EXPORT_FORMAT: &str = "nhs-export";
const EXPORT_VERSION: u32 = 1;
const DIGEST_VERSION: u32 = 1;
const MAX_CANONICAL_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum ExportError {
    #[error("invalid export document")]
    Decode,
    #[error("unsupported export version")]
    Version,
    #[error("export digest mismatch")]
    Digest,
    #[error("export digest unavailable")]
    DigestUnavailable,
    #[error("machine profile is invalid")]
    MachineProfile,
    #[error("snapshot history is invalid")]
    SnapshotHistory,
    #[error("redaction failed")]
    Redaction,
    #[error("sensitive data cannot be exported")]
    SensitiveData,
}

#[derive(Debug, Serialize)]
pub struct ExportV1 {
    format: String,
    version: u32,
    digest_version: u32,
    created_unix_secs: u64,
    machine: MachineProfileV1,
    snapshots: SnapshotExport,
    redaction: RedactionReport,
    digest: Sha256Hex,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportV1Wire {
    format: String,
    version: u32,
    digest_version: u32,
    created_unix_secs: u64,
    machine: Value,
    snapshots: SnapshotExport,
    redaction: RedactionReport,
    digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SnapshotExport {
    pub status: SnapshotStatus,
    pub records: Vec<SnapshotSummary>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotStatus {
    Complete,
    NoSnapshots,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SnapshotSummary {
    pub id: String,
    pub created_unix_secs: u64,
    pub outcome: SnapshotOutcome,
    pub changes: Vec<ChangeSummary>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotOutcome {
    Pending,
    Applied,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChangeSummary {
    pub path: String,
    pub kind: String,
    pub old_sha256: Option<String>,
    pub new_sha256: String,
    pub added_lines: usize,
    pub removed_lines: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RedactionReport {
    pub included: Vec<String>,
    pub excluded: Vec<ExcludedField>,
    pub cleared: Vec<ClearedField>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExcludedField {
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClearedField {
    pub field: String,
    pub code: String,
}

impl ExportV1 {
    /// Build a new export from already-collected facts and compute its digest.
    ///
    /// # Errors
    /// Returns [`ExportError::DigestUnavailable`] if the canonical payload cannot
    /// be represented without a lossy number.
    pub fn new(
        created_unix_secs: u64,
        machine: MachineProfileV1,
        snapshots: SnapshotExport,
        redaction: RedactionReport,
    ) -> Result<Self, ExportError> {
        let payload = serde_json::json!({
            "format": EXPORT_FORMAT,
            "version": EXPORT_VERSION,
            "digest_version": DIGEST_VERSION,
            "created_unix_secs": created_unix_secs,
            "machine": &machine,
            "snapshots": &snapshots,
            "redaction": &redaction,
        });
        let digest = canonical_digest(&payload)?;
        Ok(Self {
            format: EXPORT_FORMAT.to_string(),
            version: EXPORT_VERSION,
            digest_version: DIGEST_VERSION,
            created_unix_secs,
            machine,
            snapshots,
            redaction,
            digest,
        })
    }

    #[must_use]
    pub fn format(&self) -> &str {
        &self.format
    }

    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    #[must_use]
    pub fn digest_version(&self) -> u32 {
        self.digest_version
    }

    #[must_use]
    pub fn created_unix_secs(&self) -> u64 {
        self.created_unix_secs
    }

    #[must_use]
    pub fn machine(&self) -> &MachineProfileV1 {
        &self.machine
    }

    #[must_use]
    pub fn snapshots(&self) -> &SnapshotExport {
        &self.snapshots
    }

    #[must_use]
    pub fn redaction(&self) -> &RedactionReport {
        &self.redaction
    }

    #[must_use]
    pub fn digest(&self) -> &Sha256Hex {
        &self.digest
    }

    /// Recompute the digest over every field except `digest`.
    #[must_use]
    pub fn verify_digest(&self) -> bool {
        self.payload_value()
            .ok()
            .and_then(|payload| canonical_digest(&payload).ok())
            .is_some_and(|digest| digest == self.digest)
    }

    /// Serialize the full export as canonical-key, whitespace-free JSON.
    ///
    /// # Errors
    /// Returns [`ExportError::DigestUnavailable`] if a value cannot be represented
    /// in canonical form.
    pub fn to_json(&self) -> Result<String, ExportError> {
        let value = serde_json::to_value(self).map_err(|_| ExportError::DigestUnavailable)?;
        canonical_json(&value)
    }

    /// Strictly parse and verify an export document.
    ///
    /// # Errors
    /// Returns `Decode`, `Version`, `MachineProfile`, `Digest` or
    /// `DigestUnavailable`; never panics on untrusted input.
    pub fn decode(text: &str) -> Result<Self, ExportError> {
        let wire: ExportV1Wire = serde_json::from_str(text).map_err(|_| ExportError::Decode)?;
        if wire.format != EXPORT_FORMAT
            || wire.version != EXPORT_VERSION
            || wire.digest_version != DIGEST_VERSION
        {
            return Err(ExportError::Version);
        }
        let machine = MachineProfileV1::decode(&wire.machine.to_string())
            .map_err(|_| ExportError::MachineProfile)?;
        let payload = value_without_digest(
            &wire.format,
            wire.version,
            wire.digest_version,
            wire.created_unix_secs,
            &wire.machine,
            &wire.snapshots,
            &wire.redaction,
        );
        let digest = canonical_digest(&payload)?;
        if digest.as_str() != wire.digest {
            return Err(ExportError::Digest);
        }
        Ok(Self {
            format: wire.format,
            version: wire.version,
            digest_version: wire.digest_version,
            created_unix_secs: wire.created_unix_secs,
            machine,
            snapshots: wire.snapshots,
            redaction: wire.redaction,
            digest,
        })
    }

    fn payload_value(&self) -> Result<Value, ExportError> {
        let mut value = serde_json::to_value(self).map_err(|_| ExportError::DigestUnavailable)?;
        let object = value
            .as_object_mut()
            .ok_or(ExportError::DigestUnavailable)?;
        object.remove("digest");
        Ok(value)
    }
}

/// Project stored snapshot records into the export shape.
///
/// This is pure: the caller supplies already-read records and the config root.
/// `backups` and `resolved_from` are never exported.
///
/// # Errors
/// Returns [`ExportError::SnapshotHistory`] for an unsupported record version
/// or a non-UTF-8 change path.
pub fn snapshot_export(
    records: &[Snapshot],
    config_root: &Path,
) -> Result<SnapshotExport, ExportError> {
    if records.is_empty() {
        return Ok(SnapshotExport {
            status: SnapshotStatus::NoSnapshots,
            records: Vec::new(),
        });
    }
    if records
        .iter()
        .any(|record| record.format_version != SNAPSHOT_FORMAT_VERSION)
    {
        return Err(ExportError::SnapshotHistory);
    }
    let mut projected = Vec::with_capacity(records.len());
    for record in records {
        let mut changes = Vec::with_capacity(record.changes.len());
        for change in &record.changes {
            changes.push(ChangeSummary {
                path: project_change_path(&change.path, config_root)?,
                kind: change.kind.clone(),
                old_sha256: change.old_sha256.clone(),
                new_sha256: change.new_sha256.clone(),
                added_lines: change.added_lines,
                removed_lines: change.removed_lines,
            });
        }
        projected.push(SnapshotSummary {
            id: record.id.clone(),
            created_unix_secs: record.created_unix_secs,
            outcome: project_outcome(record.outcome),
            changes,
            error: record.error.clone(),
        });
    }
    Ok(SnapshotExport {
        status: SnapshotStatus::Complete,
        records: projected,
    })
}

fn project_outcome(outcome: Outcome) -> SnapshotOutcome {
    match outcome {
        Outcome::Pending => SnapshotOutcome::Pending,
        Outcome::Applied => SnapshotOutcome::Applied,
        Outcome::Failed => SnapshotOutcome::Failed,
    }
}

fn project_change_path(path: &Path, config_root: &Path) -> Result<String, ExportError> {
    let _ = path.to_str().ok_or(ExportError::SnapshotHistory)?;
    let relative = if path.is_absolute() {
        let Some(relative) = path.strip_prefix(config_root).ok() else {
            return Ok("<outside-root>".to_string());
        };
        relative
    } else {
        path
    };
    if relative
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Ok("<outside-root>".to_string());
    }
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => {
                let part = part.to_str().ok_or(ExportError::SnapshotHistory)?;
                parts.push(part.to_string());
            }
            Component::CurDir => {}
            Component::ParentDir => return Ok("<outside-root>".to_string()),
            Component::RootDir | Component::Prefix(_) => {
                return Ok("<outside-root>".to_string());
            }
        }
    }
    Ok(parts.join("/"))
}

/// Re-check and rebuild an exportable machine profile.
///
/// The M10 profile is already sanitized, but export performs its own checks:
/// user removal, distribution pretty-name scrubbing, flake raw/url removal and
/// snapshot-error scrubbing. The returned report accounts for included,
/// excluded and cleared fields. This function is pure.
///
/// # Errors
/// Returns [`ExportError::Redaction`] if the profile cannot be rebuilt, or
/// [`ExportError::SensitiveData`] when a snapshot error still carries an
/// unremovable secret signature.
pub fn redact(
    machine: &MachineProfileV1,
    snapshots: &SnapshotExport,
) -> Result<(MachineProfileV1, SnapshotExport, RedactionReport), ExportError> {
    let base = machine.base();
    let original_user = match &base.host().user {
        Fact::Known(user) => Some(user.clone()),
        Fact::Absent | Fact::Unknown { .. } => None,
    };

    let mut host = base.host().clone();
    host.user = Fact::Unknown {
        code: ProfileUnknownCode::SensitiveFieldCleared,
    };
    let mut base_unknowns = base.unknowns().to_vec();
    let user_unknown = ProfileUnknown {
        code: ProfileUnknownCode::SensitiveFieldCleared,
        scope: "host.user".to_string(),
    };
    if !base_unknowns.contains(&user_unknown) {
        base_unknowns.push(user_unknown);
    }

    let mut cleared = vec![ClearedField {
        field: "machine.base.host.user".to_string(),
        code: ProfileUnknownCode::SensitiveFieldCleared.code().to_string(),
    }];

    let mut flake = base.flake().clone();
    scrub_flake(&mut flake, &mut cleared);

    let rebuilt_base = ProfileV1::new(
        host,
        base.config().clone(),
        base.toolchain().clone(),
        flake,
        base.packages().clone(),
        base_unknowns,
    )
    .map_err(|_| ExportError::Redaction)?;

    let mut extras = machine.host_extras().clone();
    if let Fact::Known(distribution) = &mut extras.distribution {
        scrub_distribution(distribution, original_user.as_deref(), &mut cleared);
    }
    let rebuilt_machine = MachineProfileV1::new(
        rebuilt_base,
        extras,
        machine.nix_profile().clone(),
        machine.unknowns().to_vec(),
    )
    .map_err(|_| ExportError::Redaction)?;

    let mut snapshots_out = snapshots.clone();
    scrub_snapshot_errors(&mut snapshots_out, original_user.as_deref(), &mut cleared)?;

    let report = RedactionReport {
        included: vec![
            "machine.base.host.os".to_string(),
            "machine.base.host.arch".to_string(),
            "machine.host_extras.distribution".to_string(),
            "machine.base.toolchain".to_string(),
            "machine.base.packages".to_string(),
            "machine.base.flake".to_string(),
            "snapshots.records[].changes".to_string(),
        ],
        excluded: vec![
            ExcludedField {
                field: "snapshots.records[].backups".to_string(),
                reason: "backup paths and content are never exported".to_string(),
            },
            ExcludedField {
                field: "config_file_bodies".to_string(),
                reason: "configuration file bodies are never exported".to_string(),
            },
        ],
        cleared,
    };
    Ok((rebuilt_machine, snapshots_out, report))
}

fn scrub_distribution(
    distribution: &mut DistributionInfo,
    user: Option<&str>,
    cleared: &mut Vec<ClearedField>,
) {
    let Fact::Known(pretty) = &distribution.pretty_name else {
        return;
    };
    let contains_user = user.is_some_and(|user| !user.is_empty() && pretty.contains(user));
    if contains_user || pretty.contains("/home/") {
        distribution.pretty_name = Fact::Unknown {
            code: ProfileUnknownCode::StringScrubbed,
        };
        cleared.push(ClearedField {
            field: "machine.host_extras.distribution.pretty_name".to_string(),
            code: ProfileUnknownCode::StringScrubbed.code().to_string(),
        });
    }
}

fn scrub_flake(flake: &mut Fact<Box<FlakeSnapshot>>, cleared: &mut Vec<ClearedField>) {
    let Fact::Known(snapshot) = flake else {
        return;
    };
    for (index, input) in snapshot.inputs.iter_mut().enumerate() {
        if let Some(original) = &mut input.original {
            if !original.raw.is_empty() {
                original.raw.clear();
                cleared.push(ClearedField {
                    field: format!("machine.base.flake.inputs[{index}].original.raw"),
                    code: ProfileUnknownCode::SensitiveFieldCleared.code().to_string(),
                });
            }
        }
        if let Some(locked) = &mut input.locked {
            clear_option(
                &mut locked.url,
                format!("machine.base.flake.inputs[{index}].locked.url"),
                cleared,
            );
            clear_option(
                &mut locked.raw,
                format!("machine.base.flake.inputs[{index}].locked.raw"),
                cleared,
            );
        }
    }
    for (index, node) in snapshot.flake_lock.nodes.iter_mut().enumerate() {
        if let Some(original) = &mut node.original {
            clear_option(
                &mut original.raw,
                format!("machine.base.flake.flake_lock.nodes[{index}].original.raw"),
                cleared,
            );
            clear_option(
                &mut original.url,
                format!("machine.base.flake.flake_lock.nodes[{index}].original.url"),
                cleared,
            );
        }
        if let Some(locked) = &mut node.locked {
            clear_option(
                &mut locked.url,
                format!("machine.base.flake.flake_lock.nodes[{index}].locked.url"),
                cleared,
            );
            clear_option(
                &mut locked.raw,
                format!("machine.base.flake.flake_lock.nodes[{index}].locked.raw"),
                cleared,
            );
        }
    }
}

fn clear_option(value: &mut Option<String>, field: String, cleared: &mut Vec<ClearedField>) {
    if value.take().is_some() {
        cleared.push(ClearedField {
            field,
            code: ProfileUnknownCode::SensitiveFieldCleared.code().to_string(),
        });
    }
}

fn scrub_snapshot_errors(
    snapshots: &mut SnapshotExport,
    user: Option<&str>,
    cleared: &mut Vec<ClearedField>,
) -> Result<(), ExportError> {
    for (index, record) in snapshots.records.iter_mut().enumerate() {
        let Some(error) = record.error.as_mut() else {
            continue;
        };
        let scrubbed = scrub_snapshot_error(error, user);
        if has_secret_signature(&scrubbed) {
            return Err(ExportError::SensitiveData);
        }
        if scrubbed != *error {
            record.error = Some(scrubbed);
            cleared.push(ClearedField {
                field: format!("snapshots.records[{index}].error"),
                code: ProfileUnknownCode::StringScrubbed.code().to_string(),
            });
        }
    }
    Ok(())
}

fn scrub_snapshot_error(error: &str, user: Option<&str>) -> String {
    let mut scrubbed = error.to_string();
    if let Some(user) = user.filter(|user| !user.is_empty()) {
        scrubbed = scrubbed.replace(&format!("/home/{user}"), "<scrubbed>");
    }
    scrubbed = scrubbed.replace("~/", "<scrubbed>/");
    scrubbed = scrubbed.replace("/home/", "<scrubbed>/");
    if let Some(user) = user.filter(|user| !user.is_empty()) {
        scrubbed = scrubbed.replace(user, "<scrubbed>");
    }
    scrubbed
}

fn has_secret_signature(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["private key", "password=", "token=", "secret="]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn value_without_digest(
    format: &str,
    version: u32,
    digest_version: u32,
    created_unix_secs: u64,
    machine: &Value,
    snapshots: &SnapshotExport,
    redaction: &RedactionReport,
) -> Value {
    serde_json::json!({
        "format": format,
        "version": version,
        "digest_version": digest_version,
        "created_unix_secs": created_unix_secs,
        "machine": machine,
        "snapshots": snapshots,
        "redaction": redaction,
    })
}

fn canonical_digest(value: &Value) -> Result<Sha256Hex, ExportError> {
    Sha256Hex::of_canonical_json(value).map_err(|_| ExportError::DigestUnavailable)
}

fn canonical_json(value: &Value) -> Result<String, ExportError> {
    let mut out = String::new();
    canonical_value(value, &mut out)?;
    Ok(out)
}

fn canonical_value(value: &Value, out: &mut String) -> Result<(), ExportError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => canonical_number(number, out)?,
        Value::String(text) => {
            let encoded =
                serde_json::to_string(text).map_err(|_| ExportError::DigestUnavailable)?;
            out.push_str(&encoded);
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical_value(item, out)?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&str, &Value)> = map
                .iter()
                .map(|(key, value)| (key.as_str(), value))
                .collect();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            out.push('{');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                if !key.is_ascii() {
                    return Err(ExportError::DigestUnavailable);
                }
                let encoded_key =
                    serde_json::to_string(key).map_err(|_| ExportError::DigestUnavailable)?;
                out.push_str(&encoded_key);
                out.push(':');
                canonical_value(value, out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

fn canonical_number(number: &serde_json::Number, out: &mut String) -> Result<(), ExportError> {
    let value = number.as_u64().ok_or(ExportError::DigestUnavailable)?;
    if value > MAX_CANONICAL_INTEGER {
        return Err(ExportError::DigestUnavailable);
    }
    out.push_str(&value.to_string());
    Ok(())
}
