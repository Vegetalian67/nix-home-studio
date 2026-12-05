//! Versioned, portable machine profile (ProfileV1).
//!
//! This module is deliberately pure: it does not read files, spawn processes,
//! inspect the environment, or depend on the GUI. The adapter supplies already
//! collected facts; `Sanitizer` removes machine-local paths and sensitive
//! reference text before a snapshot can enter a profile.
//!
//! ProfileV1 is intentionally not `Deserialize`: the only decode entry point is
//! [`ProfileV1::decode`], which validates the independent format/version and
//! calls [`ProfileV1::new`]. `STATE_VERSION` belongs to the GUI and is never
//! consulted here.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

pub use crate::machine_profile::{
    config_layout, parse_kernel_release, parse_nix_profile_json, parse_os_release,
    parse_version_line, DistributionInfo, HostExtras, MachineProfileError, MachineProfileFormat,
    MachineProfileV1, ParsedNixProfile, MACHINE_PROFILE_FORMAT, MACHINE_PROFILE_VERSION,
};

use crate::flake::{
    CompatibilityFact, FileState, FlakeSnapshot, FollowEdge, HomeManagerFact, InputFact, LockFact,
    LockInputEdge, LockNode, LockOriginal, LockedRef, NixosFact, OutputsFact, UnknownFact,
};

pub const PROFILE_FORMAT: &str = "nhs-profile";
pub const PROFILE_VERSION: u32 = 1;

const ROOT_SENTINEL: &str = "";
const OUTSIDE_ROOT: &str = "<outside-root>";
const REDACTED: &str = "<root>";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileFormat {
    #[serde(rename = "nhs-profile")]
    NhsProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum Fact<T> {
    Known(T),
    Absent,
    Unknown { code: ProfileUnknownCode },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileUnknownCode {
    NotProbed,
    ProbeFailed,
    ProbeTimeout,
    ProbeOutputUnparsable,
    FlakeUnreadable,
    UnsupportedLayout,
    SensitiveFieldCleared,
    PathOutsideRoot,
    StringScrubbed,
    PackageInventoryUnavailable,
    HostFactUnavailable,
    ConfigUnavailable,
}

impl ProfileUnknownCode {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotProbed => "not_probed",
            Self::ProbeFailed => "probe_failed",
            Self::ProbeTimeout => "probe_timeout",
            Self::ProbeOutputUnparsable => "probe_output_unparsable",
            Self::FlakeUnreadable => "flake_unreadable",
            Self::UnsupportedLayout => "unsupported_layout",
            Self::SensitiveFieldCleared => "sensitive_field_cleared",
            Self::PathOutsideRoot => "path_outside_root",
            Self::StringScrubbed => "string_scrubbed",
            Self::PackageInventoryUnavailable => "package_inventory_unavailable",
            Self::HostFactUnavailable => "host_fact_unavailable",
            Self::ConfigUnavailable => "config_unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileUnknown {
    pub code: ProfileUnknownCode,
    pub scope: String,
}

/// A validated portable path. It is serialized as a plain string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelativePath(String);

impl RelativePath {
    pub fn new(text: &str) -> Result<Self, ProfileError> {
        if text.is_empty() {
            return Err(invalid("relative path must not be empty"));
        }
        if text.starts_with('/') || text.starts_with('~') || text.contains('\\') {
            return Err(invalid("relative path must be a portable relative path"));
        }
        if text.contains('\0') {
            return Err(invalid("relative path must not contain NUL"));
        }
        if text
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
        {
            return Err(invalid(
                "relative path must not contain empty, '.' or '..' segments",
            ));
        }
        Ok(Self(text.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for RelativePath {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RelativePath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Self::new(&text).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostProfile {
    pub os: Fact<String>,
    pub arch: Fact<String>,
    pub user: Fact<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigLayout {
    ClassicHome,
    ProfileOnly,
    Flake,
    Unknown { code: ProfileUnknownCode },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigProfile {
    pub layout: ConfigLayout,
    pub main_file: Fact<RelativePath>,
    pub flake_references_home_nix: Fact<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Present,
    Absent,
    Unknown { code: ProfileUnknownCode },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolInvocation {
    FromStore,
    OnPath,
    ViaNixRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolProfile {
    pub presence: Presence,
    pub version: Fact<String>,
    pub invocation: Fact<ToolInvocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolchainProfile {
    pub nix: ToolProfile,
    pub home_manager: ToolProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageProfile {
    pub name: String,
    pub version: Fact<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PackageInventory {
    Known { packages: Vec<PackageProfile> },
    Absent,
    NotApplicable,
    Invalid { code: ProfileUnknownCode },
    Unknown { code: ProfileUnknownCode },
}

/// The portable profile document. Fields stay private so callers cannot bypass
/// the constructor/sanitizer; there is deliberately no public `Deserialize`.
///
/// ```compile_fail
/// let _: nhs_core::profile::ProfileV1 = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileV1 {
    format: ProfileFormat,
    version: u32,
    host: HostProfile,
    config: ConfigProfile,
    toolchain: ToolchainProfile,
    flake: Fact<Box<FlakeSnapshot>>,
    packages: PackageInventory,
    unknowns: Vec<ProfileUnknown>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileV1Wire {
    format: String,
    version: u32,
    host: HostProfile,
    config: ConfigProfile,
    toolchain: ToolchainProfile,
    flake: Fact<Box<FlakeSnapshot>>,
    packages: PackageInventory,
    unknowns: Vec<ProfileUnknown>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProfileError {
    #[error("invalid JSON: {0}")]
    Json(String),
    #[error("unsupported profile format: {0}")]
    UnsupportedFormat(String),
    #[error("unsupported profile version: {0}")]
    UnsupportedVersion(u32),
    #[error("invalid: {0}")]
    Invalid(String),
}

impl ProfileV1 {
    /// Build a validated profile. The only constructor; it normalizes the two
    /// ordered collections before running the same validation as `decode`.
    pub fn new(
        host: HostProfile,
        config: ConfigProfile,
        toolchain: ToolchainProfile,
        flake: Fact<Box<FlakeSnapshot>>,
        mut packages: PackageInventory,
        mut unknowns: Vec<ProfileUnknown>,
    ) -> Result<Self, ProfileError> {
        if let PackageInventory::Known { packages } = &mut packages {
            packages.sort_by(|left, right| left.name.cmp(&right.name));
        }
        unknowns.sort_by(|left, right| {
            left.scope
                .cmp(&right.scope)
                .then_with(|| left.code.code().cmp(right.code.code()))
        });
        let profile = Self {
            format: ProfileFormat::NhsProfile,
            version: PROFILE_VERSION,
            host,
            config,
            toolchain,
            flake,
            packages,
            unknowns,
        };
        profile.validate()?;
        Ok(profile)
    }

    /// The only decoder. Format and version are checked before construction.
    pub fn decode(text: &str) -> Result<Self, ProfileError> {
        let wire: ProfileV1Wire =
            serde_json::from_str(text).map_err(|error| ProfileError::Json(error.to_string()))?;
        if wire.format != PROFILE_FORMAT {
            return Err(ProfileError::UnsupportedFormat(wire.format));
        }
        if wire.version != PROFILE_VERSION {
            return Err(ProfileError::UnsupportedVersion(wire.version));
        }
        Self::new(
            wire.host,
            wire.config,
            wire.toolchain,
            wire.flake,
            wire.packages,
            wire.unknowns,
        )
    }

    pub fn to_json(&self) -> Result<String, ProfileError> {
        serde_json::to_string(self).map_err(|error| ProfileError::Json(error.to_string()))
    }

    #[must_use]
    pub fn format(&self) -> ProfileFormat {
        self.format
    }

    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    #[must_use]
    pub fn host(&self) -> &HostProfile {
        &self.host
    }

    #[must_use]
    pub fn config(&self) -> &ConfigProfile {
        &self.config
    }

    #[must_use]
    pub fn toolchain(&self) -> &ToolchainProfile {
        &self.toolchain
    }

    #[must_use]
    pub fn flake(&self) -> &Fact<Box<FlakeSnapshot>> {
        &self.flake
    }

    #[must_use]
    pub fn packages(&self) -> &PackageInventory {
        &self.packages
    }

    #[must_use]
    pub fn unknowns(&self) -> &[ProfileUnknown] {
        &self.unknowns
    }

    fn validate(&self) -> Result<(), ProfileError> {
        if self.format != ProfileFormat::NhsProfile {
            return Err(invalid("format must be nhs-profile"));
        }
        if self.version != PROFILE_VERSION {
            return Err(ProfileError::UnsupportedVersion(self.version));
        }
        if let Fact::Known(snapshot) = &self.flake {
            validate_flake(snapshot)?;
        }
        self.validate_packages()?;
        for (index, unknown) in self.unknowns.iter().enumerate() {
            validate_scope(&unknown.scope, &format!("unknowns[{index}].scope"))?;
        }
        Ok(())
    }

    fn validate_packages(&self) -> Result<(), ProfileError> {
        let PackageInventory::Known { packages } = &self.packages else {
            return Ok(());
        };
        let mut previous: Option<&str> = None;
        for package in packages {
            if package.name.is_empty() {
                return Err(invalid("package name must not be empty"));
            }
            if package.name.contains('\0') {
                return Err(invalid("package name must not contain NUL"));
            }
            if let Some(previous) = previous {
                if previous == package.name {
                    return Err(invalid(format!("duplicate package name: {}", package.name)));
                }
                if previous > package.name.as_str() {
                    return Err(invalid("package names must be sorted before validation"));
                }
            }
            previous = Some(&package.name);
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> ProfileError {
    ProfileError::Invalid(message.into())
}

/// D3 path boundary for a decoded `FlakeSnapshot`.
///
/// **A. Decode-enforced rejection** (absolute path, `..` segment, `~`,
/// `RootDir`, `NUL`):
///
/// - `FlakeSnapshot.root`: must be the empty sentinel, checked separately.
/// - `FileFact.path` (`flake_nix`), `LockFact.path` (`flake_lock`):
///   `validate_path`.
/// - `HomeManagerFact.main_file`, `HomeManagerFact.modules[]`, and
///   `NixosFact.main_file`: `validate_path`.
/// - `LockOriginal.path`/`.url`/`.raw` in both
///   `snapshot.inputs[].original` and `flake_lock.nodes[].original`:
///   `validate_string_path`.
/// - `LockedRef.path`/`.url`/`.raw` in both
///   `snapshot.inputs[].locked` and `flake_lock.nodes[].locked`:
///   `validate_string_path`.
/// - `InputRef.raw` in `snapshot.inputs[].original`: `validate_string_path`.
///
/// **B. Deliberately not path-rejected** (free text, never interpreted as a
/// path at decode time): `FileState` `code`/`detail`, `UnknownFact.detail`,
/// `OutputFact.detail`, `LockOriginal`/`LockedRef` `owner`/`repo`/`revision`/
/// `reference`/`input_type`/`locked_type`/`nar_hash`, `LockNode.id`,
/// `LockInputEdge.name`/`node`/`follows`, `FollowEdge.input`/`target`,
/// `InputFact.name`, `HomeManagerFact.attr`, `NixosFact.host`,
/// `CompatibilityFact` string fields, `LockFact.root_node`, and
/// `unmatched_nodes`. Their source text may be scrubbed at construction by
/// `Sanitizer::visit_strings` (recorded as `StringScrubbed`), but decode does
/// not apply path rules. If any of these gains path semantics, change its type
/// and bump `PROFILE_VERSION`; adding another check here is not sufficient.
fn validate_flake(snapshot: &FlakeSnapshot) -> Result<(), ProfileError> {
    if snapshot.root != PathBuf::new() {
        return Err(invalid("flake.root must be the empty sentinel"));
    }
    if snapshot.format_version != crate::flake::FLAKE_FORMAT_VERSION {
        return Err(invalid("flake.format_version is unsupported"));
    }
    validate_path(&snapshot.flake_nix.path, "flake.flake_nix.path")?;
    validate_file_state(&snapshot.flake_nix.state, "flake.flake_nix.state")?;
    validate_path(&snapshot.flake_lock.path, "flake.flake_lock.path")?;
    validate_lock_fact(&snapshot.flake_lock)?;
    if let Some(home_manager) = &snapshot.home_manager {
        if let Some(path) = &home_manager.main_file {
            validate_path(path, "flake.home_manager.main_file")?;
        }
        for (index, path) in home_manager.modules.iter().enumerate() {
            validate_path(path, &format!("flake.home_manager.modules[{index}]"))?;
        }
        validate_unknown_scopes(&home_manager.unknowns, "flake.home_manager")?;
    }
    if let Some(nixos) = &snapshot.nixos {
        if let Some(path) = &nixos.main_file {
            validate_path(path, "flake.nixos.main_file")?;
        }
        validate_unknown_scopes(&nixos.unknowns, "flake.nixos")?;
    }
    for (index, input) in snapshot.inputs.iter().enumerate() {
        validate_input(input, index)?;
    }
    validate_outputs(&snapshot.outputs)?;
    validate_compatibility(&snapshot.compatibility)?;
    validate_unknown_scopes(&snapshot.unknowns, "flake")?;
    Ok(())
}

fn validate_lock_fact(lock: &LockFact) -> Result<(), ProfileError> {
    validate_path(&lock.path, "flake.lock.path")?;
    validate_file_state(&lock.state, "flake.lock.state")?;
    if let Some(root_node) = &lock.root_node {
        if root_node.is_empty() {
            return Err(invalid("flake.lock.root_node must not be empty"));
        }
    }
    for (index, edge) in lock.root_inputs.iter().enumerate() {
        validate_edge(edge, &format!("flake.lock.root_inputs[{index}]"))?;
    }
    for (index, node) in lock.nodes.iter().enumerate() {
        validate_node(node, index)?;
    }
    for (index, name) in lock.unmatched_nodes.iter().enumerate() {
        if name.is_empty() {
            return Err(invalid(format!(
                "flake.lock.unmatched_nodes[{index}] must not be empty"
            )));
        }
    }
    Ok(())
}

fn validate_node(node: &LockNode, index: usize) -> Result<(), ProfileError> {
    if node.id.is_empty() {
        return Err(invalid(format!(
            "flake.lock.nodes[{index}].id must not be empty"
        )));
    }
    if let Some(original) = &node.original {
        validate_original(original, &format!("flake.lock.nodes[{index}].original"))?;
    }
    if let Some(locked) = &node.locked {
        validate_locked(locked, &format!("flake.lock.nodes[{index}].locked"))?;
    }
    for (edge_index, edge) in node.inputs.iter().enumerate() {
        validate_edge(
            edge,
            &format!("flake.lock.nodes[{index}].inputs[{edge_index}]"),
        )?;
    }
    for (follow_index, follow) in node.follows.iter().enumerate() {
        if follow.input.is_empty() || follow.target.is_empty() {
            return Err(invalid(format!(
                "flake.lock.nodes[{index}].follows[{follow_index}] must not be empty"
            )));
        }
    }
    Ok(())
}

fn validate_edge(edge: &LockInputEdge, scope: &str) -> Result<(), ProfileError> {
    if edge.name.is_empty() {
        return Err(invalid(format!("{scope}.name must not be empty")));
    }
    if let Some(follows) = &edge.follows {
        if follows.is_empty() {
            return Err(invalid(format!("{scope}.follows must not be empty")));
        }
    }
    Ok(())
}

fn validate_input(input: &InputFact, index: usize) -> Result<(), ProfileError> {
    if input.name.is_empty() {
        return Err(invalid(format!(
            "flake.inputs[{index}].name must not be empty"
        )));
    }
    if let Some(original) = &input.original {
        validate_string_path(
            &original.raw,
            &format!("flake.inputs[{index}].original.raw"),
        )?;
    }
    if let Some(locked) = &input.locked {
        validate_locked(locked, &format!("flake.inputs[{index}].locked"))?;
    }
    for (follow_index, follow) in input.follows.iter().enumerate() {
        if follow.input.is_empty() || follow.target.is_empty() {
            return Err(invalid(format!(
                "flake.inputs[{index}].follows[{follow_index}] must not be empty"
            )));
        }
    }
    validate_unknown_scopes(&input.unknowns, &format!("flake.inputs[{index}]"))?;
    Ok(())
}

fn validate_original(original: &LockOriginal, scope: &str) -> Result<(), ProfileError> {
    for (name, value) in [
        ("path", original.path.as_deref()),
        ("url", original.url.as_deref()),
        ("raw", original.raw.as_deref()),
    ] {
        if let Some(value) = value {
            validate_string_path(value, &format!("{scope}.{name}"))?;
        }
    }
    Ok(())
}

fn validate_locked(locked: &LockedRef, scope: &str) -> Result<(), ProfileError> {
    for (name, value) in [
        ("path", locked.path.as_deref()),
        ("url", locked.url.as_deref()),
        ("raw", locked.raw.as_deref()),
    ] {
        if let Some(value) = value {
            validate_string_path(value, &format!("{scope}.{name}"))?;
        }
    }
    Ok(())
}

fn validate_outputs(outputs: &OutputsFact) -> Result<(), ProfileError> {
    for (index, output) in outputs.attribute_names.iter().enumerate() {
        if output.name.is_empty() {
            return Err(invalid(format!(
                "flake.outputs.attribute_names[{index}].name must not be empty"
            )));
        }
        if let Some(detail) = &output.detail {
            if detail.contains('\0') {
                return Err(invalid("output detail must not contain NUL"));
            }
        }
    }
    validate_unknown_scopes(&outputs.unknowns, "flake.outputs")?;
    Ok(())
}

fn validate_compatibility(compatibility: &CompatibilityFact) -> Result<(), ProfileError> {
    if compatibility.host_arch.is_empty() || compatibility.host_os.is_empty() {
        return Err(invalid("flake.compatibility host fields must not be empty"));
    }
    for (index, system) in compatibility.declared_systems.iter().enumerate() {
        if system.is_empty() {
            return Err(invalid(format!(
                "flake.compatibility.declared_systems[{index}] must not be empty"
            )));
        }
    }
    for (name, value) in [
        (
            "nixpkgs_revision",
            compatibility.nixpkgs_revision.as_deref(),
        ),
        (
            "home_manager_revision",
            compatibility.home_manager_revision.as_deref(),
        ),
    ] {
        if let Some(value) = value {
            if value.is_empty() {
                return Err(invalid(format!(
                    "flake.compatibility.{name} must not be empty"
                )));
            }
        }
    }
    validate_unknown_scopes(&compatibility.unknowns, "flake.compatibility")?;
    Ok(())
}

fn validate_file_state(state: &FileState, scope: &str) -> Result<(), ProfileError> {
    match state {
        FileState::Found | FileState::Missing | FileState::TooLarge { .. } => Ok(()),
        FileState::Unreadable { code, detail }
        | FileState::Malformed { code, detail, .. }
        | FileState::Unsupported { code, detail } => {
            if code.is_empty() || detail.contains('\0') {
                return Err(invalid(format!("{scope} contains invalid text")));
            }
            Ok(())
        }
    }
}

fn validate_unknown_scopes(unknowns: &[UnknownFact], base: &str) -> Result<(), ProfileError> {
    for (index, unknown) in unknowns.iter().enumerate() {
        validate_scope(&unknown.scope, &format!("{base}.unknowns[{index}].scope"))?;
    }
    Ok(())
}

fn validate_scope(scope: &str, field: &str) -> Result<(), ProfileError> {
    if scope.is_empty() || scope.contains('\0') {
        return Err(invalid(format!("{field} must not be empty")));
    }
    if scope.starts_with('/') || has_parent_segment(scope) {
        return Err(invalid(format!("{field} is not a portable scope")));
    }
    Ok(())
}

fn validate_path(path: &Path, field: &str) -> Result<(), ProfileError> {
    if path.as_os_str().is_empty() {
        return Err(invalid(format!("{field} must not be empty")));
    }
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
        || path.to_string_lossy().contains('\0')
    {
        return Err(invalid(format!("{field} must be a relative path")));
    }
    Ok(())
}

fn validate_string_path(value: &str, field: &str) -> Result<(), ProfileError> {
    if value.starts_with('/') || value.starts_with('~') || has_parent_segment(value) {
        return Err(invalid(format!("{field} must be a relative path")));
    }
    if value.contains('\0') {
        return Err(invalid(format!("{field} must not contain NUL")));
    }
    Ok(())
}

fn has_parent_segment(value: &str) -> bool {
    value.split(['/', '\\']).any(|segment| segment == "..")
}

/// Remove machine-local paths and sensitive reference text from a snapshot.
pub struct Sanitizer<'a> {
    root: &'a Path,
    scrub: Vec<String>,
}

impl<'a> Sanitizer<'a> {
    #[must_use]
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            scrub: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_scrub_text(mut self, text: impl Into<String>) -> Self {
        self.scrub.push(text.into());
        self
    }

    #[must_use]
    pub fn flake(
        &self,
        mut snapshot: FlakeSnapshot,
    ) -> (Fact<Box<FlakeSnapshot>>, Vec<ProfileUnknown>) {
        let mut unknowns = Vec::new();
        snapshot.root = PathBuf::from(ROOT_SENTINEL);
        snapshot.flake_nix.path = sanitize_path(
            &snapshot.flake_nix.path,
            self.root,
            "flake.files[0].path",
            &mut unknowns,
        );
        snapshot.flake_lock.path = sanitize_path(
            &snapshot.flake_lock.path,
            self.root,
            "flake.files[1].path",
            &mut unknowns,
        );
        if let Some(home_manager) = snapshot.home_manager.as_mut() {
            if let Some(path) = home_manager.main_file.as_mut() {
                *path = sanitize_path(
                    path,
                    self.root,
                    "flake.home_manager.main_file",
                    &mut unknowns,
                );
            }
            for (index, path) in home_manager.modules.iter_mut().enumerate() {
                *path = sanitize_path(
                    path,
                    self.root,
                    &format!("flake.home_manager.modules[{index}]"),
                    &mut unknowns,
                );
            }
        }
        if let Some(nixos) = snapshot.nixos.as_mut() {
            if let Some(path) = nixos.main_file.as_mut() {
                *path = sanitize_path(path, self.root, "flake.nixos.main_file", &mut unknowns);
            }
        }

        for (index, input) in snapshot.inputs.iter_mut().enumerate() {
            if let Some(original) = input.original.as_mut() {
                clear_string(
                    &mut original.raw,
                    &format!("flake.inputs[{index}].original.raw"),
                    &mut unknowns,
                );
            }
            if let Some(locked) = input.locked.as_mut() {
                clear_optional(
                    &mut locked.raw,
                    &format!("flake.inputs[{index}].locked.raw"),
                    &mut unknowns,
                );
                clear_optional(
                    &mut locked.url,
                    &format!("flake.inputs[{index}].locked.url"),
                    &mut unknowns,
                );
                clear_unsafe_string_path(
                    &mut locked.path,
                    &format!("flake.inputs[{index}].locked.path"),
                    &mut unknowns,
                );
            }
        }
        for (index, node) in snapshot.flake_lock.nodes.iter_mut().enumerate() {
            if let Some(original) = node.original.as_mut() {
                clear_optional(
                    &mut original.raw,
                    &format!("flake.lock.nodes[{index}].original.raw"),
                    &mut unknowns,
                );
                clear_optional(
                    &mut original.url,
                    &format!("flake.lock.nodes[{index}].original.url"),
                    &mut unknowns,
                );
                clear_unsafe_string_path(
                    &mut original.path,
                    &format!("flake.lock.nodes[{index}].original.path"),
                    &mut unknowns,
                );
            }
            if let Some(locked) = node.locked.as_mut() {
                clear_optional(
                    &mut locked.raw,
                    &format!("flake.lock.nodes[{index}].locked.raw"),
                    &mut unknowns,
                );
                clear_optional(
                    &mut locked.url,
                    &format!("flake.lock.nodes[{index}].locked.url"),
                    &mut unknowns,
                );
                clear_unsafe_string_path(
                    &mut locked.path,
                    &format!("flake.lock.nodes[{index}].locked.path"),
                    &mut unknowns,
                );
            }
        }

        let root_text = self.root.to_string_lossy().into_owned();
        visit_strings(&mut snapshot, &mut |value, scope| {
            let mut changed = false;
            for needle in std::iter::once(&root_text).chain(self.scrub.iter()) {
                if !needle.is_empty() && value.contains(needle) {
                    *value = value.replace(needle, REDACTED);
                    changed = true;
                }
            }
            if changed {
                unknowns.push(ProfileUnknown {
                    code: ProfileUnknownCode::StringScrubbed,
                    scope: scope.to_string(),
                });
            }
        });

        (Fact::Known(Box::new(snapshot)), unknowns)
    }
}

fn sanitize_path(
    path: &Path,
    root: &Path,
    scope: &str,
    unknowns: &mut Vec<ProfileUnknown>,
) -> PathBuf {
    if path.as_os_str().is_empty() {
        push_outside(scope, unknowns);
        return PathBuf::from(OUTSIDE_ROOT);
    }
    if !path.is_absolute() {
        if path.as_os_str().is_empty()
            || path.to_string_lossy().starts_with('~')
            || path
                .components()
                .any(|component| component == Component::ParentDir)
        {
            push_outside(scope, unknowns);
            return PathBuf::from(OUTSIDE_ROOT);
        }
        return path.to_path_buf();
    }
    if root.as_os_str().is_empty() {
        push_outside(scope, unknowns);
        return PathBuf::from(OUTSIDE_ROOT);
    }
    match path.strip_prefix(root) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative.to_path_buf(),
        _ => {
            push_outside(scope, unknowns);
            PathBuf::from(OUTSIDE_ROOT)
        }
    }
}

fn push_outside(scope: &str, unknowns: &mut Vec<ProfileUnknown>) {
    unknowns.push(ProfileUnknown {
        code: ProfileUnknownCode::PathOutsideRoot,
        scope: scope.to_string(),
    });
}

fn clear_optional(value: &mut Option<String>, scope: &str, unknowns: &mut Vec<ProfileUnknown>) {
    if value.take().is_some() {
        unknowns.push(ProfileUnknown {
            code: ProfileUnknownCode::SensitiveFieldCleared,
            scope: scope.to_string(),
        });
    }
}

fn clear_string(value: &mut String, scope: &str, unknowns: &mut Vec<ProfileUnknown>) {
    if !value.is_empty() {
        value.clear();
        unknowns.push(ProfileUnknown {
            code: ProfileUnknownCode::SensitiveFieldCleared,
            scope: scope.to_string(),
        });
    }
}

fn clear_unsafe_string_path(
    value: &mut Option<String>,
    scope: &str,
    unknowns: &mut Vec<ProfileUnknown>,
) {
    let unsafe_path = value.as_deref().is_some_and(|text| {
        text.starts_with('/') || text.starts_with('~') || has_parent_segment(text)
    });
    if unsafe_path {
        *value = None;
        push_outside(scope, unknowns);
    }
}

fn visit_strings(snapshot: &mut FlakeSnapshot, visitor: &mut impl FnMut(&mut String, &str)) {
    visit_file_state(
        &mut snapshot.flake_nix.state,
        "flake.flake_nix.state",
        visitor,
    );
    visit_lock_fact(&mut snapshot.flake_lock, visitor);
    for (index, input) in snapshot.inputs.iter_mut().enumerate() {
        visit_input(input, index, visitor);
    }
    visit_outputs(&mut snapshot.outputs, visitor);
    if let Some(home_manager) = snapshot.home_manager.as_mut() {
        visit_home_manager(home_manager, visitor);
    }
    if let Some(nixos) = snapshot.nixos.as_mut() {
        visit_nixos(nixos, visitor);
    }
    visit_compatibility(&mut snapshot.compatibility, visitor);
    visit_unknowns(&mut snapshot.unknowns, "flake", visitor);
}

fn visit_file_state(
    state: &mut FileState,
    base: &str,
    visitor: &mut impl FnMut(&mut String, &str),
) {
    match state {
        FileState::Unreadable { code, detail }
        | FileState::Malformed { code, detail, .. }
        | FileState::Unsupported { code, detail } => {
            visitor(code, &format!("{base}.code"));
            visitor(detail, &format!("{base}.detail"));
        }
        FileState::Found | FileState::Missing | FileState::TooLarge { .. } => {}
    }
}

fn visit_lock_fact(lock: &mut LockFact, visitor: &mut impl FnMut(&mut String, &str)) {
    visit_file_state(&mut lock.state, "flake.lock.state", visitor);
    if let Some(root_node) = &mut lock.root_node {
        visitor(root_node, "flake.lock.root_node");
    }
    for (index, edge) in lock.root_inputs.iter_mut().enumerate() {
        visit_edge(edge, &format!("flake.lock.root_inputs[{index}]"), visitor);
    }
    for (index, node) in lock.nodes.iter_mut().enumerate() {
        visit_node(node, index, visitor);
    }
    for (index, name) in lock.unmatched_nodes.iter_mut().enumerate() {
        visitor(name, &format!("flake.lock.unmatched_nodes[{index}]"));
    }
}

fn visit_node(node: &mut LockNode, index: usize, visitor: &mut impl FnMut(&mut String, &str)) {
    visitor(&mut node.id, &format!("flake.lock.nodes[{index}].id"));
    if let Some(original) = node.original.as_mut() {
        visit_original(
            original,
            &format!("flake.lock.nodes[{index}].original"),
            visitor,
        );
    }
    if let Some(locked) = node.locked.as_mut() {
        visit_locked(
            locked,
            &format!("flake.lock.nodes[{index}].locked"),
            visitor,
        );
    }
    for (edge_index, edge) in node.inputs.iter_mut().enumerate() {
        visit_edge(
            edge,
            &format!("flake.lock.nodes[{index}].inputs[{edge_index}]"),
            visitor,
        );
    }
    for (follow_index, follow) in node.follows.iter_mut().enumerate() {
        visit_follow(
            follow,
            &format!("flake.lock.nodes[{index}].follows[{follow_index}]"),
            visitor,
        );
    }
}

fn visit_edge(edge: &mut LockInputEdge, base: &str, visitor: &mut impl FnMut(&mut String, &str)) {
    visitor(&mut edge.name, &format!("{base}.name"));
    if let Some(node) = &mut edge.node {
        visitor(node, &format!("{base}.node"));
    }
    if let Some(follows) = &mut edge.follows {
        visitor(follows, &format!("{base}.follows"));
    }
}

fn visit_follow(follow: &mut FollowEdge, base: &str, visitor: &mut impl FnMut(&mut String, &str)) {
    visitor(&mut follow.input, &format!("{base}.input"));
    visitor(&mut follow.target, &format!("{base}.target"));
}

fn visit_original(
    original: &mut LockOriginal,
    base: &str,
    visitor: &mut impl FnMut(&mut String, &str),
) {
    for (name, value) in [
        ("input_type", original.input_type.as_mut()),
        ("owner", original.owner.as_mut()),
        ("repo", original.repo.as_mut()),
        ("path", original.path.as_mut()),
        ("rev", original.rev.as_mut()),
        ("reference", original.reference.as_mut()),
        ("url", original.url.as_mut()),
        ("raw", original.raw.as_mut()),
    ] {
        if let Some(value) = value {
            visitor(value, &format!("{base}.{name}"));
        }
    }
}

fn visit_locked(locked: &mut LockedRef, base: &str, visitor: &mut impl FnMut(&mut String, &str)) {
    for (name, value) in [
        ("revision", locked.revision.as_mut()),
        ("nar_hash", locked.nar_hash.as_mut()),
        ("locked_type", locked.locked_type.as_mut()),
        ("owner", locked.owner.as_mut()),
        ("repo", locked.repo.as_mut()),
        ("path", locked.path.as_mut()),
        ("reference", locked.reference.as_mut()),
        ("url", locked.url.as_mut()),
        ("raw", locked.raw.as_mut()),
    ] {
        if let Some(value) = value {
            visitor(value, &format!("{base}.{name}"));
        }
    }
}

fn visit_input(input: &mut InputFact, index: usize, visitor: &mut impl FnMut(&mut String, &str)) {
    visitor(&mut input.name, &format!("flake.inputs[{index}].name"));
    if let Some(original) = input.original.as_mut() {
        visitor(
            &mut original.raw,
            &format!("flake.inputs[{index}].original.raw"),
        );
        if let Some(input_type) = original.input_type.as_mut() {
            visitor(
                input_type,
                &format!("flake.inputs[{index}].original.input_type"),
            );
        }
    }
    if let Some(locked) = input.locked.as_mut() {
        visit_locked(locked, &format!("flake.inputs[{index}].locked"), visitor);
    }
    for (follow_index, follow) in input.follows.iter_mut().enumerate() {
        visit_follow(
            follow,
            &format!("flake.inputs[{index}].follows[{follow_index}]"),
            visitor,
        );
    }
    visit_unknowns(
        &mut input.unknowns,
        &format!("flake.inputs[{index}]"),
        visitor,
    );
}

fn visit_outputs(outputs: &mut OutputsFact, visitor: &mut impl FnMut(&mut String, &str)) {
    for (index, output) in outputs.attribute_names.iter_mut().enumerate() {
        visitor(
            &mut output.name,
            &format!("flake.outputs.attribute_names[{index}].name"),
        );
        if let Some(detail) = &mut output.detail {
            visitor(
                detail,
                &format!("flake.outputs.attribute_names[{index}].detail"),
            );
        }
    }
    visit_unknowns(&mut outputs.unknowns, "flake.outputs", visitor);
}

fn visit_home_manager(
    home_manager: &mut HomeManagerFact,
    visitor: &mut impl FnMut(&mut String, &str),
) {
    if let Some(attr) = &mut home_manager.attr {
        visitor(attr, "flake.home_manager.attr");
    }
    visit_unknowns(&mut home_manager.unknowns, "flake.home_manager", visitor);
}

fn visit_nixos(nixos: &mut NixosFact, visitor: &mut impl FnMut(&mut String, &str)) {
    if let Some(host) = &mut nixos.host {
        visitor(host, "flake.nixos.host");
    }
    visit_unknowns(&mut nixos.unknowns, "flake.nixos", visitor);
}

fn visit_compatibility(
    compatibility: &mut CompatibilityFact,
    visitor: &mut impl FnMut(&mut String, &str),
) {
    visitor(
        &mut compatibility.host_arch,
        "flake.compatibility.host_arch",
    );
    visitor(&mut compatibility.host_os, "flake.compatibility.host_os");
    for (index, system) in compatibility.declared_systems.iter_mut().enumerate() {
        visitor(
            system,
            &format!("flake.compatibility.declared_systems[{index}]"),
        );
    }
    if let Some(revision) = &mut compatibility.nixpkgs_revision {
        visitor(revision, "flake.compatibility.nixpkgs_revision");
    }
    if let Some(revision) = &mut compatibility.home_manager_revision {
        visitor(revision, "flake.compatibility.home_manager_revision");
    }
    visit_unknowns(&mut compatibility.unknowns, "flake.compatibility", visitor);
}

fn visit_unknowns(
    unknowns: &mut [UnknownFact],
    base: &str,
    visitor: &mut impl FnMut(&mut String, &str),
) {
    for (index, unknown) in unknowns.iter_mut().enumerate() {
        visitor(
            &mut unknown.scope,
            &format!("{base}.unknowns[{index}].scope"),
        );
        visitor(
            &mut unknown.detail,
            &format!("{base}.unknowns[{index}].detail"),
        );
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn relative_path_rejects_absolute_and_dotdot_in_module_tests() {
        assert!(RelativePath::new("/home/x").is_err());
        assert!(RelativePath::new("../x").is_err());
        assert!(RelativePath::new("a/../b").is_err());
        assert!(RelativePath::new("./x").is_err());
        assert!(RelativePath::new("").is_err());
        assert!(RelativePath::new("~/.config").is_err());
        assert!(RelativePath::new("modules/nhs.nix").is_ok());
    }

    #[test]
    fn profile_format_constants_are_stable() {
        // D1's real evidence is the compile_fail doctest on ProfileV1, not this
        // test; these constants are only the independent format/version span.
        assert_eq!(PROFILE_FORMAT, "nhs-profile");
        assert_eq!(PROFILE_VERSION, 1);
    }

    #[test]
    fn fact_absent_and_unknown_serialize_differently() {
        let absent = serde_json::to_string(&Fact::<String>::Absent).expect("serialize");
        let unknown = serde_json::to_string(&Fact::<String>::Unknown {
            code: ProfileUnknownCode::NotProbed,
        })
        .expect("serialize");
        assert_ne!(absent, unknown);
        assert_eq!(
            serde_json::from_str::<Fact<String>>(&absent).expect("decode"),
            Fact::Absent
        );
    }
}
