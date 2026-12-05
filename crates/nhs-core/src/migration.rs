//! P0/P1 migration comparison and plan data. Pure: no I/O, processes or writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;
use serde_json::{json, Value};
use thiserror::Error;

use crate::flake::{FactState, FileState, FlakeSnapshot, FollowEdge, InputFact, LockedRef};
use crate::machine_profile::{DistributionInfo, MachineProfileV1};
use crate::profile::{ConfigLayout, Fact, PackageInventory, PackageProfile, Presence};
use crate::Sha256;

const DIGEST_VERSION: u32 = 1;
const MAX_CANONICAL_INTEGER: u64 = 9_007_199_254_740_991; // 2^53 - 1

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Source,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DimensionId {
    Architecture,
    Distribution,
    NixVersion,
    HomeManagerVersion,
    Flake,
    ConfigLayout,
    NhsSidecarPackages,
    NixProfilePackages,
    HomeManagerPackages,
}

impl DimensionId {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Architecture => "architecture",
            Self::Distribution => "distribution",
            Self::NixVersion => "nix_version",
            Self::HomeManagerVersion => "home_manager_version",
            Self::Flake => "flake",
            Self::ConfigLayout => "config_layout",
            Self::NhsSidecarPackages => "nhs_sidecar_packages",
            Self::NixProfilePackages => "nix_profile_packages",
            Self::HomeManagerPackages => "home_manager_packages",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Compatible,
    ActionRequired,
    Incompatible,
    Indeterminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldRef {
    HostArch,
    HostOs,
    HostUser,
    DistributionId,
    DistributionVersionId,
    DistributionPrettyName,
    Kernel,
    NixVersion,
    HomeManagerVersion,
    NixPresence,
    HomeManagerPresence,
    Flake,
    ConfigLayout,
    NhsSidecarPackages,
    NixProfilePackages,
    HomeManagerPackages,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvidenceRef {
    pub profile: Role,
    /// `None` only for a fact with no profile field (currently HM packages).
    pub field: Option<FieldRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DimensionResult {
    pub dimension: DimensionId,
    pub status: Status,
    pub source_evidence: EvidenceRef,
    pub target_evidence: EvidenceRef,
    pub reason_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KernelInfo {
    pub source: Fact<String>,
    pub target: Fact<String>,
    pub info_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComparisonUnknown {
    pub scope: String,
    pub code: String,
    pub role: Option<Role>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComparisonV1 {
    pub overall: Status,
    pub dimensions: Vec<DimensionResult>,
    pub kernel: KernelInfo,
    pub unknowns: Vec<ComparisonUnknown>,
}

#[derive(Debug, Clone)]
pub struct ProfileInput<'a> {
    pub role: Role,
    pub label: String,
    pub profile: &'a MachineProfileV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Sha256Hex(String);

impl Sha256Hex {
    pub fn of_canonical_json(value: &Value) -> Result<Self, PlanError> {
        let bytes = canonical_json(value)?;
        Ok(Self(Sha256::of_bytes(bytes.as_bytes()).to_hex()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    fn empty() -> Self {
        Self(String::new())
    }
}

impl fmt::Display for Sha256Hex {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct StepId(String);

impl StepId {
    #[must_use]
    fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanRef {
    role: Role,
    label: String,
    digest: Sha256Hex,
}

impl PlanRef {
    #[must_use]
    pub fn role(&self) -> Role {
        self.role
    }
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }
    #[must_use]
    pub fn digest(&self) -> &Sha256Hex {
        &self.digest
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Info,
    Decision,
    Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Proposed,
    Blocked,
    NotApplicable,
    Declined,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanStep {
    id: StepId,
    kind: StepKind,
    dimension: DimensionId,
    evidence: Vec<EvidenceRef>,
    status: StepStatus,
    requires_confirmation: bool,
    reason_code: String,
    /// Steps that become Blocked when this step is declined.
    depends_on: Vec<StepId>,
}

impl PlanStep {
    #[must_use]
    pub fn id(&self) -> &StepId {
        &self.id
    }
    #[must_use]
    pub fn kind(&self) -> StepKind {
        self.kind
    }
    #[must_use]
    pub fn dimension(&self) -> DimensionId {
        self.dimension
    }
    #[must_use]
    pub fn evidence(&self) -> &[EvidenceRef] {
        &self.evidence
    }
    #[must_use]
    pub fn status(&self) -> StepStatus {
        self.status
    }
    #[must_use]
    pub fn requires_confirmation(&self) -> bool {
        self.requires_confirmation
    }
    #[must_use]
    pub fn reason_code(&self) -> &str {
        &self.reason_code
    }
    #[must_use]
    pub fn depends_on(&self) -> &[StepId] {
        &self.depends_on
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanUnknown {
    pub scope: String,
    pub code: String,
    pub role: Option<Role>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MigrationPlanV1 {
    format: String,
    version: u32,
    digest_version: u32,
    source: PlanRef,
    target: PlanRef,
    comparison: ComparisonV1,
    steps: Vec<PlanStep>,
    unknowns: Vec<PlanUnknown>,
    refused: bool,
    digest: Sha256Hex,
}

impl MigrationPlanV1 {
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
    pub fn source(&self) -> &PlanRef {
        &self.source
    }
    #[must_use]
    pub fn target(&self) -> &PlanRef {
        &self.target
    }
    #[must_use]
    pub fn comparison(&self) -> &ComparisonV1 {
        &self.comparison
    }
    #[must_use]
    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }
    #[must_use]
    pub fn unknowns(&self) -> &[PlanUnknown] {
        &self.unknowns
    }
    #[must_use]
    pub fn refused(&self) -> bool {
        self.refused
    }
    #[must_use]
    pub fn digest(&self) -> &Sha256Hex {
        &self.digest
    }
    pub fn verify_digest(&self) -> bool {
        plan_digest(self).is_ok_and(|digest| digest == self.digest)
    }
}

#[cfg(feature = "test-support")]
impl MigrationPlanV1 {
    #[doc(hidden)]
    pub fn tamper_digest_for_test(&mut self) {
        self.digest = Sha256Hex::empty();
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PlanError {
    #[error("digest unavailable")]
    DigestUnavailable,
    #[error("unknown step id: {0}")]
    UnknownStepId(String),
    #[error("invalid canonical value")]
    InvalidCanonicalValue,
    #[error("duplicate step id: {0}")]
    DuplicateStepId(String),
    #[error("invalid source/target role")]
    InvalidRole,
}

pub fn same_profile(source: &ProfileInput, target: &ProfileInput) -> bool {
    source.profile == target.profile
}

pub fn profile_digest(profile: &MachineProfileV1) -> Result<Sha256Hex, PlanError> {
    let value = serde_json::to_value(profile).map_err(|_| PlanError::DigestUnavailable)?;
    Sha256Hex::of_canonical_json(&value).map_err(|_| PlanError::DigestUnavailable)
}

fn canonical_json(value: &Value) -> Result<String, PlanError> {
    let mut out = String::new();
    canonical_value(value, &mut out)?;
    Ok(out)
}

fn canonical_value(value: &Value, out: &mut String) -> Result<(), PlanError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Number(number) => canonical_number(number, out)?,
        Value::String(text) => {
            let encoded =
                serde_json::to_string(text).map_err(|_| PlanError::InvalidCanonicalValue)?;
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
            let mut entries: BTreeMap<&str, &Value> = BTreeMap::new();
            for (key, value) in map {
                if !key.is_ascii() {
                    return Err(PlanError::InvalidCanonicalValue);
                }
                entries.insert(key.as_str(), value);
            }
            out.push('{');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                let encoded_key =
                    serde_json::to_string(key).map_err(|_| PlanError::InvalidCanonicalValue)?;
                out.push_str(&encoded_key);
                out.push(':');
                canonical_value(value, out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

fn canonical_number(number: &serde_json::Number, out: &mut String) -> Result<(), PlanError> {
    if let Some(value) = number.as_u64() {
        if value > MAX_CANONICAL_INTEGER {
            return Err(PlanError::DigestUnavailable);
        }
        out.push_str(&value.to_string());
        return Ok(());
    }
    if let Some(value) = number.as_i64() {
        if value < 0 {
            return Err(PlanError::DigestUnavailable);
        }
        out.push_str(&value.to_string());
        return Ok(());
    }
    Err(PlanError::DigestUnavailable)
}

pub fn compare(source: &ProfileInput, target: &ProfileInput) -> ComparisonV1 {
    let mut dimensions = vec![
        compare_architecture(source, target),
        compare_distribution(source, target),
        compare_version(
            DimensionId::NixVersion,
            source,
            target,
            &source.profile.base().toolchain().nix.version,
            &target.profile.base().toolchain().nix.version,
        ),
        compare_version(
            DimensionId::HomeManagerVersion,
            source,
            target,
            &source.profile.base().toolchain().home_manager.version,
            &target.profile.base().toolchain().home_manager.version,
        ),
        compare_flake(source, target),
        compare_config(source, target),
        compare_sidecar(source, target),
        compare_nix_profile(source, target),
        compare_home_manager_packages(source, target),
    ];
    for result in &mut dimensions {
        result.source_evidence.profile = source.role;
        result.target_evidence.profile = target.role;
    }
    dimensions.sort_by_key(|result| result.dimension);

    let mut unknowns = Vec::new();
    for result in &dimensions {
        if result.status == Status::Indeterminate {
            unknowns.push(ComparisonUnknown {
                scope: result.dimension.as_str().to_string(),
                code: result.reason_code.clone(),
                role: None,
            });
        }
    }
    unknowns.sort_by(|left, right| {
        left.scope
            .cmp(&right.scope)
            .then_with(|| left.code.cmp(&right.code))
    });

    let overall = if dimensions.iter().any(|d| d.status == Status::Incompatible) {
        Status::Incompatible
    } else if dimensions.iter().any(|d| d.status == Status::Indeterminate) {
        Status::Indeterminate
    } else if dimensions
        .iter()
        .any(|d| d.status == Status::ActionRequired)
    {
        Status::ActionRequired
    } else {
        Status::Compatible
    };

    ComparisonV1 {
        overall,
        dimensions,
        kernel: KernelInfo {
            source: source.profile.host_extras().kernel.clone(),
            target: target.profile.host_extras().kernel.clone(),
            info_only: true,
        },
        unknowns,
    }
}

fn evidence(role: Role, field: FieldRef) -> EvidenceRef {
    EvidenceRef {
        profile: role,
        field: Some(field),
    }
}

fn dimension(
    dimension: DimensionId,
    status: Status,
    source_field: FieldRef,
    target_field: FieldRef,
    reason: &str,
) -> DimensionResult {
    DimensionResult {
        dimension,
        status,
        source_evidence: evidence(Role::Source, source_field),
        target_evidence: evidence(Role::Target, target_field),
        reason_code: reason.to_string(),
    }
}

fn compare_architecture(source: &ProfileInput, target: &ProfileInput) -> DimensionResult {
    let (status, reason) = match (
        &source.profile.base().host().arch,
        &target.profile.base().host().arch,
    ) {
        (Fact::Known(left), Fact::Known(right)) if left == right => {
            (Status::Compatible, "same_architecture")
        }
        (Fact::Known(_), Fact::Known(_)) => (Status::Incompatible, "architecture_differs"),
        _ => (Status::Indeterminate, "architecture_unavailable"),
    };
    dimension(
        DimensionId::Architecture,
        status,
        FieldRef::HostArch,
        FieldRef::HostArch,
        reason,
    )
}

fn compare_distribution(source: &ProfileInput, target: &ProfileInput) -> DimensionResult {
    let (status, reason) = match (
        &source.profile.host_extras().distribution,
        &target.profile.host_extras().distribution,
    ) {
        (Fact::Known(left), Fact::Known(right)) => distribution_pair(left, right),
        _ => (Status::Indeterminate, "distribution_unavailable"),
    };
    dimension(
        DimensionId::Distribution,
        status,
        FieldRef::DistributionId,
        FieldRef::DistributionId,
        reason,
    )
}

fn distribution_pair(left: &DistributionInfo, right: &DistributionInfo) -> (Status, &'static str) {
    let (Fact::Known(left_id), Fact::Known(right_id)) = (&left.id, &right.id) else {
        return (Status::Indeterminate, "distribution_id_unavailable");
    };
    if left_id != right_id {
        return (Status::ActionRequired, "distribution_differs");
    }
    match (&left.version_id, &right.version_id) {
        (Fact::Known(left), Fact::Known(right)) if left == right => {
            (Status::Compatible, "same_distribution")
        }
        (Fact::Known(_), Fact::Known(_)) => {
            (Status::ActionRequired, "distribution_version_differs")
        }
        _ => (Status::Indeterminate, "distribution_version_unavailable"),
    }
}

fn compare_version(
    dimension: DimensionId,
    source: &ProfileInput,
    target: &ProfileInput,
    left: &Fact<String>,
    right: &Fact<String>,
) -> DimensionResult {
    let (status, reason) = match (left, right) {
        (Fact::Known(left), Fact::Known(right)) => match (major_minor(left), major_minor(right)) {
            (Some(left), Some(right)) if left == right => (Status::Compatible, "same_major_minor"),
            (Some(_), Some(_)) => (Status::ActionRequired, "major_minor_differs"),
            _ => (Status::Indeterminate, "version_unparsable"),
        },
        _ => (Status::Indeterminate, "version_unavailable"),
    };
    let field = if dimension == DimensionId::NixVersion {
        FieldRef::NixVersion
    } else {
        FieldRef::HomeManagerVersion
    };
    let mut result = dimension_result(dimension, status, field, reason);
    result.source_evidence = evidence(source.role, field);
    result.target_evidence = evidence(target.role, field);
    result
}

fn dimension_result(
    id: DimensionId,
    status: Status,
    field: FieldRef,
    reason: &str,
) -> DimensionResult {
    dimension(id, status, field, field, reason)
}

fn major_minor(text: &str) -> Option<(u64, u64)> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    let major = parse_segment(parts.first()?)?;
    let minor = parse_segment(parts.get(1)?)?;
    for part in parts.iter().skip(2) {
        parse_segment(part)?;
    }
    Some((major, minor))
}

fn parse_segment(segment: &str) -> Option<u64> {
    if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    segment.parse().ok()
}

fn compare_flake(source: &ProfileInput, target: &ProfileInput) -> DimensionResult {
    let (status, reason) = match (source.profile.base().flake(), target.profile.base().flake()) {
        (Fact::Absent, Fact::Absent) => (Status::Compatible, "no_flake"),
        (Fact::Known(left), Fact::Known(right)) => {
            if !flake_complete(left) || !flake_complete(right) {
                (Status::Indeterminate, "flake_incomplete")
            } else if flake_equal(left, right) {
                (Status::Compatible, "flake_locked_equal")
            } else {
                (Status::ActionRequired, "flake_locked_differs")
            }
        }
        _ => (Status::Indeterminate, "flake_unavailable"),
    };
    dimension(
        DimensionId::Flake,
        status,
        FieldRef::Flake,
        FieldRef::Flake,
        reason,
    )
}

fn flake_complete(snapshot: &FlakeSnapshot) -> bool {
    snapshot.format_version == crate::flake::FLAKE_FORMAT_VERSION
        && matches!(snapshot.flake_nix.state, FileState::Found)
        && matches!(snapshot.flake_lock.state, FileState::Found)
        && snapshot.flake_lock.version == Some(7)
        && snapshot
            .inputs
            .iter()
            .all(|input| input.state == FactState::Found)
}

fn flake_equal(left: &FlakeSnapshot, right: &FlakeSnapshot) -> bool {
    let mut left_inputs: Vec<&InputFact> = left.inputs.iter().collect();
    let mut right_inputs: Vec<&InputFact> = right.inputs.iter().collect();
    left_inputs.sort_by(|a, b| a.name.cmp(&b.name));
    right_inputs.sort_by(|a, b| a.name.cmp(&b.name));
    if left_inputs.len() != right_inputs.len() {
        return false;
    }
    left_inputs
        .iter()
        .zip(right_inputs.iter())
        .all(|(left, right)| {
            let mut left_follows: Vec<_> = left.follows.iter().collect();
            let mut right_follows: Vec<_> = right.follows.iter().collect();
            left_follows.sort_by(|a, b| {
                (a.input.as_str(), a.target.as_str()).cmp(&(b.input.as_str(), b.target.as_str()))
            });
            right_follows.sort_by(|a, b| {
                (a.input.as_str(), a.target.as_str()).cmp(&(b.input.as_str(), b.target.as_str()))
            });
            left.name == right.name
                && left.kind == right.kind
                && locked_equal(left.locked.as_ref(), right.locked.as_ref())
                && follows_equal(&left.follows, &right.follows)
        })
}

fn follows_equal(left: &[FollowEdge], right: &[FollowEdge]) -> bool {
    let mut left: Vec<&FollowEdge> = left.iter().collect();
    let mut right: Vec<&FollowEdge> = right.iter().collect();
    left.sort_by(|a, b| {
        (a.input.as_str(), a.target.as_str()).cmp(&(b.input.as_str(), b.target.as_str()))
    });
    right.sort_by(|a, b| {
        (a.input.as_str(), a.target.as_str()).cmp(&(b.input.as_str(), b.target.as_str()))
    });
    left == right
}

fn locked_equal(left: Option<&LockedRef>, right: Option<&LockedRef>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left.locked_type == right.locked_type
                && left.owner == right.owner
                && left.repo == right.repo
                && left.revision == right.revision
                && left.nar_hash == right.nar_hash
                && left.reference == right.reference
                && left.path == right.path
        }
        _ => false,
    }
}

fn compare_config(source: &ProfileInput, target: &ProfileInput) -> DimensionResult {
    let left = source.profile.base().config();
    let right = target.profile.base().config();
    let (status, reason) = match (left.layout, right.layout) {
        (ConfigLayout::Unknown { .. }, _) | (_, ConfigLayout::Unknown { .. }) => {
            (Status::Indeterminate, "config_layout_unknown")
        }
        (ConfigLayout::ProfileOnly, ConfigLayout::ProfileOnly) => {
            (Status::ActionRequired, "no_portable_config")
        }
        (left, right) if left == right => {
            if left == ConfigLayout::Flake {
                flake_shape_status(source, target)
            } else {
                (Status::Compatible, "same_config_layout")
            }
        }
        _ => (Status::ActionRequired, "config_layout_differs"),
    };
    dimension(
        DimensionId::ConfigLayout,
        status,
        FieldRef::ConfigLayout,
        FieldRef::ConfigLayout,
        reason,
    )
}

fn flake_shape_status(source: &ProfileInput, target: &ProfileInput) -> (Status, &'static str) {
    let (Fact::Known(left), Fact::Known(right)) =
        (source.profile.base().flake(), target.profile.base().flake())
    else {
        return (Status::Indeterminate, "flake_shape_unavailable");
    };
    let left = flake_shape(left);
    let right = flake_shape(right);
    match (left, right) {
        (Some(left), Some(right)) if left == right => (Status::Compatible, "same_flake_shape"),
        (Some(_), Some(_)) => (Status::ActionRequired, "flake_shape_differs"),
        _ => (Status::Indeterminate, "flake_shape_unavailable"),
    }
}

fn flake_shape(snapshot: &FlakeSnapshot) -> Option<bool> {
    match (&snapshot.home_manager, &snapshot.nixos) {
        (Some(_), None) => Some(true),
        (None, Some(_)) => Some(false),
        _ => None,
    }
}

fn compare_sidecar(source: &ProfileInput, target: &ProfileInput) -> DimensionResult {
    let (status, reason) = match (
        source.profile.base().packages(),
        target.profile.base().packages(),
    ) {
        (
            PackageInventory::Known { packages: left },
            PackageInventory::Known { packages: right },
        ) => {
            if names_equal(left, right) {
                (Status::Compatible, "sidecar_equal")
            } else {
                (Status::ActionRequired, "sidecar_differs")
            }
        }
        (PackageInventory::Absent, PackageInventory::Absent) => (Status::Compatible, "no_sidecar"),
        // One side has an NHS-managed block and the other has none: the
        // difference is known, so this is an action, not missing evidence.
        (PackageInventory::Known { .. }, PackageInventory::Absent)
        | (PackageInventory::Absent, PackageInventory::Known { .. }) => {
            (Status::ActionRequired, "sidecar_differs")
        }
        _ => (Status::Indeterminate, "sidecar_inventory_unavailable"),
    };
    dimension(
        DimensionId::NhsSidecarPackages,
        status,
        FieldRef::NhsSidecarPackages,
        FieldRef::NhsSidecarPackages,
        reason,
    )
}

fn compare_nix_profile(source: &ProfileInput, target: &ProfileInput) -> DimensionResult {
    let (status, reason) = match (source.profile.nix_profile(), target.profile.nix_profile()) {
        (Fact::Known(left), Fact::Known(right)) => {
            if names_equal(left, right) {
                (Status::Compatible, "nix_profile_equal")
            } else {
                (Status::ActionRequired, "nix_profile_differs")
            }
        }
        (Fact::Absent, Fact::Absent) => (Status::Compatible, "no_nix_profile"),
        _ => (Status::Indeterminate, "nix_profile_unavailable"),
    };
    dimension(
        DimensionId::NixProfilePackages,
        status,
        FieldRef::NixProfilePackages,
        FieldRef::NixProfilePackages,
        reason,
    )
}

fn compare_home_manager_packages(
    _source: &ProfileInput,
    _target: &ProfileInput,
) -> DimensionResult {
    DimensionResult {
        dimension: DimensionId::HomeManagerPackages,
        status: Status::Indeterminate,
        source_evidence: EvidenceRef {
            profile: Role::Source,
            field: None,
        },
        target_evidence: EvidenceRef {
            profile: Role::Target,
            field: None,
        },
        reason_code: "home_manager_packages_not_collected".to_string(),
    }
}

fn names_equal<T: HasName>(left: &[T], right: &[T]) -> bool {
    let mut left: Vec<&str> = left.iter().map(HasName::name).collect();
    let mut right: Vec<&str> = right.iter().map(HasName::name).collect();
    left.sort_unstable();
    right.sort_unstable();
    left == right
}

trait HasName {
    fn name(&self) -> &str;
}

impl HasName for PackageProfile {
    fn name(&self) -> &str {
        &self.name
    }
}

pub fn plan(source: &ProfileInput, target: &ProfileInput) -> Result<MigrationPlanV1, PlanError> {
    if source.role != Role::Source || target.role != Role::Target {
        return Err(PlanError::InvalidRole);
    }
    let comparison = compare(source, target);
    let source_digest = profile_digest(source.profile)?;
    let target_digest = profile_digest(target.profile)?;
    let refused = comparison.overall == Status::Incompatible;
    let mut steps = Vec::new();
    for result in &comparison.dimensions {
        let id = StepId::new(result.dimension.as_str());
        let (kind, status, requires_confirmation) = match result.status {
            Status::Compatible => (StepKind::Info, StepStatus::Proposed, false),
            Status::ActionRequired => (StepKind::Action, StepStatus::Proposed, true),
            Status::Indeterminate => (StepKind::Decision, StepStatus::Blocked, false),
            Status::Incompatible => (StepKind::Info, StepStatus::NotApplicable, false),
        };
        steps.push(PlanStep {
            id,
            kind,
            dimension: result.dimension,
            evidence: vec![
                result.source_evidence.clone(),
                result.target_evidence.clone(),
            ],
            status,
            requires_confirmation,
            reason_code: result.reason_code.clone(),
            depends_on: Vec::new(),
        });
    }
    if refused {
        for step in &mut steps {
            step.kind = StepKind::Info;
            step.status = StepStatus::NotApplicable;
            step.requires_confirmation = false;
        }
    } else {
        let mut presence_steps = Vec::new();
        if let Some(step) = presence_step(
            StepId::new("nix_presence"),
            DimensionId::NixVersion,
            source,
            target,
            source.profile.base().toolchain().nix.presence,
            target.profile.base().toolchain().nix.presence,
        ) {
            presence_steps.push(step);
        }
        if let Some(step) = presence_step(
            StepId::new("home_manager_presence"),
            DimensionId::HomeManagerVersion,
            source,
            target,
            source.profile.base().toolchain().home_manager.presence,
            target.profile.base().toolchain().home_manager.presence,
        ) {
            presence_steps.push(step);
        }
        steps.extend(presence_steps);
        let has_nix_presence = steps
            .iter()
            .any(|candidate| candidate.id.as_str() == "nix_presence");
        if has_nix_presence {
            if let Some(step) = steps
                .iter_mut()
                .find(|step| step.dimension == DimensionId::NixProfilePackages)
            {
                step.depends_on.push(StepId::new("nix_presence"));
            }
        }
    }
    steps.sort_by(|left, right| left.id.cmp(&right.id));
    validate_step_ids(&steps)?;
    let mut unknowns: Vec<PlanUnknown> = comparison
        .unknowns
        .iter()
        .map(|unknown| PlanUnknown {
            scope: unknown.scope.clone(),
            code: unknown.code.clone(),
            role: unknown.role,
        })
        .collect();
    unknowns.push(PlanUnknown {
        scope: "packages.home_manager".to_string(),
        code: "home_manager_packages_not_collected".to_string(),
        role: None,
    });
    unknowns.sort_by(|left, right| {
        left.scope
            .cmp(&right.scope)
            .then_with(|| left.code.cmp(&right.code))
    });
    let mut plan = MigrationPlanV1 {
        format: "nhs-migration-plan".to_string(),
        version: 1,
        digest_version: DIGEST_VERSION,
        source: PlanRef {
            role: source.role,
            label: source.label.clone(),
            digest: source_digest,
        },
        target: PlanRef {
            role: target.role,
            label: target.label.clone(),
            digest: target_digest,
        },
        comparison,
        steps,
        unknowns,
        refused,
        digest: Sha256Hex::empty(),
    };
    plan.digest = plan_digest(&plan)?;
    Ok(plan)
}

fn presence_step(
    id: StepId,
    dimension: DimensionId,
    source: &ProfileInput,
    target: &ProfileInput,
    source_presence: Presence,
    target_presence: Presence,
) -> Option<PlanStep> {
    match (source_presence, target_presence) {
        (Presence::Present | Presence::Absent, Presence::Absent) => Some(PlanStep {
            id,
            kind: StepKind::Action,
            dimension,
            evidence: vec![
                EvidenceRef {
                    profile: source.role,
                    field: Some(presence_field(dimension)),
                },
                EvidenceRef {
                    profile: target.role,
                    field: Some(presence_field(dimension)),
                },
            ],
            status: StepStatus::Proposed,
            requires_confirmation: true,
            reason_code: "target_tool_presence_absent".to_string(),
            depends_on: Vec::new(),
        }),
        _ => None,
    }
}

fn presence_field(dimension: DimensionId) -> FieldRef {
    if dimension == DimensionId::NixVersion {
        FieldRef::NixPresence
    } else {
        FieldRef::HomeManagerPresence
    }
}

pub fn with_declined(
    mut plan: MigrationPlanV1,
    declined: &[StepId],
) -> Result<MigrationPlanV1, PlanError> {
    let known: BTreeSet<&str> = plan.steps.iter().map(|step| step.id.as_str()).collect();
    for id in declined {
        if !known.contains(id.as_str()) {
            return Err(PlanError::UnknownStepId(id.as_str().to_string()));
        }
    }
    validate_step_ids(&plan.steps)?;
    let declined: BTreeSet<&str> = declined.iter().map(StepId::as_str).collect();
    for step in &mut plan.steps {
        if declined.contains(step.id.as_str()) {
            step.status = StepStatus::Declined;
        }
    }
    loop {
        let declined_or_blocked: BTreeSet<String> = plan
            .steps
            .iter()
            .filter(|step| matches!(step.status, StepStatus::Declined | StepStatus::Blocked))
            .map(|step| step.id.as_str().to_string())
            .collect();
        let mut changed = false;
        for step in &mut plan.steps {
            if step.status == StepStatus::Proposed
                && step
                    .depends_on
                    .iter()
                    .any(|dependency| declined_or_blocked.contains(dependency.as_str()))
            {
                step.status = StepStatus::Blocked;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    plan.digest = plan_digest(&plan)?;
    Ok(plan)
}

fn validate_step_ids(steps: &[PlanStep]) -> Result<(), PlanError> {
    let mut ids = BTreeSet::new();
    for step in steps {
        if !ids.insert(step.id.as_str()) {
            return Err(PlanError::DuplicateStepId(step.id.as_str().to_string()));
        }
    }
    Ok(())
}

fn sorted_evidence(evidence: &[EvidenceRef]) -> Vec<EvidenceRef> {
    let mut evidence = evidence.to_vec();
    evidence.sort_by_key(|item| (item.profile, item.field));
    evidence
}

fn plan_digest(plan: &MigrationPlanV1) -> Result<Sha256Hex, PlanError> {
    let source = json!({"role": plan.source.role, "digest": plan.source.digest.as_str()});
    let target = json!({"role": plan.target.role, "digest": plan.target.digest.as_str()});
    let steps: Vec<Value> = plan
        .steps
        .iter()
        .map(|step| {
            let evidence = sorted_evidence(&step.evidence);
            let mut value = serde_json::to_value(step).map_err(|_| PlanError::DigestUnavailable)?;
            let object = value.as_object_mut().ok_or(PlanError::DigestUnavailable)?;
            object.insert(
                "evidence".to_string(),
                serde_json::to_value(evidence).map_err(|_| PlanError::DigestUnavailable)?,
            );
            Ok(value)
        })
        .collect::<Result<_, _>>()?;
    let unknowns: Vec<Value> = plan
        .unknowns
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<_, _>>()
        .map_err(|_| PlanError::DigestUnavailable)?;
    let comparison =
        serde_json::to_value(&plan.comparison).map_err(|_| PlanError::DigestUnavailable)?;
    let value = json!({
        "format": plan.format,
        "version": plan.version,
        "digest_version": plan.digest_version,
        "source": source,
        "target": target,
        "comparison": comparison,
        "steps": steps,
        "unknowns": unknowns,
        "refused": plan.refused,
    });
    Sha256Hex::of_canonical_json(&value)
}

/// Read-only check used by tests and callers that only need a fingerprint.
pub fn profile_digest_available(profile: &MachineProfileV1) -> bool {
    profile_digest(profile).is_ok()
}

#[cfg(test)]
mod refit_tests {
    use super::*;

    fn step(id: StepId) -> PlanStep {
        PlanStep {
            id,
            kind: StepKind::Info,
            dimension: DimensionId::Architecture,
            evidence: Vec::new(),
            status: StepStatus::Proposed,
            requires_confirmation: false,
            reason_code: "test".to_string(),
            depends_on: Vec::new(),
        }
    }

    #[test]
    fn duplicate_step_ids_are_rejected() {
        let id = StepId::new("same");
        assert!(validate_step_ids(&[step(id.clone()), step(id)]).is_err());
    }

    #[test]
    fn evidence_is_sorted_for_the_digest() {
        let source = EvidenceRef {
            profile: Role::Source,
            field: Some(FieldRef::HostArch),
        };
        let target = EvidenceRef {
            profile: Role::Target,
            field: Some(FieldRef::HostArch),
        };
        let sorted = sorted_evidence(&[target.clone(), source.clone()]);
        assert_eq!(sorted, vec![source, target]);
    }

    #[test]
    fn tampered_plan_digest_is_rejected() {
        let plan = MigrationPlanV1 {
            format: "nhs-migration-plan".to_string(),
            version: 1,
            digest_version: 1,
            source: PlanRef {
                role: Role::Source,
                label: "source".to_string(),
                digest: Sha256Hex::empty(),
            },
            target: PlanRef {
                role: Role::Target,
                label: "target".to_string(),
                digest: Sha256Hex::empty(),
            },
            comparison: ComparisonV1 {
                overall: Status::Indeterminate,
                dimensions: Vec::new(),
                kernel: KernelInfo {
                    source: Fact::Absent,
                    target: Fact::Absent,
                    info_only: true,
                },
                unknowns: Vec::new(),
            },
            steps: vec![step(StepId::new("architecture"))],
            unknowns: Vec::new(),
            refused: false,
            digest: Sha256Hex::empty(),
        };
        assert!(!plan.verify_digest());
    }

    #[test]
    fn follows_compare_ignores_order() {
        let left = FollowEdge {
            input: "a".to_string(),
            target: "b".to_string(),
            state: FactState::Found,
        };
        let right = FollowEdge {
            input: "c".to_string(),
            target: "d".to_string(),
            state: FactState::Found,
        };
        assert!(follows_equal(
            &[left.clone(), right.clone()],
            &[right, left],
        ));
    }
}
