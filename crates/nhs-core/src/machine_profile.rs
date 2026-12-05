//! Headless M10 machine profile: a portable M10 wrapper around the verified
//! B04 `ProfileV1` plus host and `nix profile` facts. No process or file I/O.

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::discovery::Layout;
use crate::profile::{
    ConfigLayout, Fact, PackageProfile, ProfileError, ProfileUnknown, ProfileUnknownCode, ProfileV1,
};

pub const MACHINE_PROFILE_FORMAT: &str = "nhs-machine-profile";
pub const MACHINE_PROFILE_VERSION: u32 = 1;
const MAX_NIX_PROFILE_NAME: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineProfileFormat {
    #[serde(rename = "nhs-machine-profile")]
    NhsMachineProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistributionInfo {
    pub id: Fact<String>,
    pub version_id: Fact<String>,
    pub pretty_name: Fact<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostExtras {
    pub distribution: Fact<DistributionInfo>,
    pub kernel: Fact<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedNixProfile {
    pub names: Vec<String>,
    pub filtered: Vec<ProfileUnknown>,
}

/// The portable M10 document. Fields are private and this type deliberately has
/// no public `Deserialize`; use [`MachineProfileV1::decode`].
///
/// ```compile_fail
/// let _: nhs_core::profile::MachineProfileV1 = serde_json::from_str("{}").unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineProfileV1 {
    format: MachineProfileFormat,
    version: u32,
    base: ProfileV1,
    host_extras: HostExtras,
    nix_profile: Fact<Vec<PackageProfile>>,
    unknowns: Vec<ProfileUnknown>,
}

#[derive(Deserialize)]
struct NixProfileWire {
    elements: OrderedElements,
}

struct OrderedElements(Vec<String>);

impl<'de> Deserialize<'de> for OrderedElements {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ElementsVisitor;
        impl<'de> Visitor<'de> for ElementsVisitor {
            type Value = OrderedElements;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object of nix profile elements")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut keys = Vec::new();
                while let Some((key, _value)) = map.next_entry::<String, serde_json::Value>()? {
                    keys.push(key);
                }
                Ok(OrderedElements(keys))
            }
        }
        deserializer.deserialize_map(ElementsVisitor)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MachineProfileWire {
    format: String,
    version: u32,
    base: serde_json::Value,
    host_extras: HostExtras,
    nix_profile: Fact<Vec<PackageProfile>>,
    unknowns: Vec<ProfileUnknown>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MachineProfileError {
    #[error("invalid JSON: {0}")]
    Json(String),
    #[error("unsupported machine profile format: {0}")]
    UnsupportedFormat(String),
    #[error("unsupported machine profile version: {0}")]
    UnsupportedVersion(u32),
    #[error("base profile: {0}")]
    Base(ProfileError),
    #[error("invalid: {0}")]
    Invalid(String),
}

/// Map the discovery layout without exposing its absolute-path reason.
#[must_use]
pub fn config_layout(layout: &Layout) -> (ConfigLayout, Vec<ProfileUnknown>) {
    match layout {
        Layout::FlakeHome { .. } | Layout::FlakeNixos { .. } => (ConfigLayout::Flake, Vec::new()),
        Layout::ClassicHome { .. } => (ConfigLayout::ClassicHome, Vec::new()),
        Layout::ProfileOnly { .. } => (ConfigLayout::ProfileOnly, Vec::new()),
        Layout::Unknown { .. } => (
            ConfigLayout::Unknown {
                code: ProfileUnknownCode::UnsupportedLayout,
            },
            vec![ProfileUnknown {
                code: ProfileUnknownCode::UnsupportedLayout,
                scope: "config.layout".to_string(),
            }],
        ),
    }
}

/// Parse the whitelisted user-facing fields of `/etc/os-release`.
pub fn parse_os_release(text: &str) -> Result<DistributionInfo, ProfileUnknownCode> {
    let mut id: Option<String> = None;
    let mut version_id: Option<String> = None;
    let mut pretty_name: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unquote(value.trim());
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "ID" => id = Some(value.to_string()),
            "VERSION_ID" => version_id = Some(value.to_string()),
            "PRETTY_NAME" => pretty_name = Some(value.to_string()),
            _ => {}
        }
    }
    let id = id.ok_or(ProfileUnknownCode::ProbeOutputUnparsable)?;
    Ok(DistributionInfo {
        id: Fact::Known(id),
        version_id: version_id.map_or(Fact::Absent, Fact::Known),
        pretty_name: pretty_name.map_or(Fact::Absent, Fact::Known),
    })
}

fn unquote(value: &str) -> &str {
    if value.len() >= 2 {
        if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
            return inner;
        }
        if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
            return inner;
        }
    }
    value
}

/// Parse the release part of `uname`, trimming trailing NUL padding.
pub fn parse_kernel_release(bytes: &[u8]) -> Result<String, ProfileUnknownCode> {
    let text = std::str::from_utf8(bytes).map_err(|_| ProfileUnknownCode::ProbeOutputUnparsable)?;
    let text = text.trim_end_matches('\0').trim();
    if text.is_empty() || text.contains('\0') {
        return Err(ProfileUnknownCode::ProbeOutputUnparsable);
    }
    Ok(text.to_string())
}

/// Extract the first token that looks like a dotted version from one line.
#[must_use]
pub fn parse_version_line(line: &str) -> Option<String> {
    line.split_whitespace().find_map(|token| {
        let token = token.trim_end_matches([',', ';', ')', ']', '}']);
        let starts_with_digit = token
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit());
        if starts_with_digit && token.contains('.') && !token.is_empty() {
            Some(token.to_string())
        } else {
            None
        }
    })
}

/// Parse `nix profile list --json`, keeping only the `elements` object keys.
pub fn parse_nix_profile_json(text: &str) -> Result<ParsedNixProfile, ProfileUnknownCode> {
    let wire: NixProfileWire =
        serde_json::from_str(text).map_err(|_| ProfileUnknownCode::ProbeOutputUnparsable)?;
    let mut names = Vec::new();
    let mut filtered = Vec::new();
    let elements_len = wire.elements.0.len();
    for (index, name) in wire.elements.0.iter().enumerate() {
        if valid_profile_name(name) {
            names.push(name.clone());
        } else {
            filtered.push(ProfileUnknown {
                code: ProfileUnknownCode::SensitiveFieldCleared,
                scope: format!("nix_profile[{index}]"),
            });
        }
    }
    names.sort_unstable();
    if elements_len > 0 && names.is_empty() {
        return Err(ProfileUnknownCode::ProbeOutputUnparsable);
    }
    Ok(ParsedNixProfile { names, filtered })
}

fn valid_profile_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NIX_PROFILE_NAME
        && !name.chars().any(char::is_whitespace)
        && !name.contains('\0')
        && !name.starts_with('/')
        && !name.starts_with('~')
        && !name.contains("://")
        && !has_parent_segment(name)
}

fn has_parent_segment(value: &str) -> bool {
    value.split(['/', '\\']).any(|segment| segment == "..")
}

impl MachineProfileV1 {
    pub fn new(
        base: ProfileV1,
        host_extras: HostExtras,
        mut nix_profile: Fact<Vec<PackageProfile>>,
        mut unknowns: Vec<ProfileUnknown>,
    ) -> Result<Self, MachineProfileError> {
        if let Fact::Known(packages) = &mut nix_profile {
            packages.sort_by(|left, right| left.name.cmp(&right.name));
        }
        unknowns.sort_by(|left, right| {
            left.scope
                .cmp(&right.scope)
                .then_with(|| left.code.code().cmp(right.code.code()))
        });
        let profile = Self {
            format: MachineProfileFormat::NhsMachineProfile,
            version: MACHINE_PROFILE_VERSION,
            base,
            host_extras,
            nix_profile,
            unknowns,
        };
        profile.validate()?;
        Ok(profile)
    }

    pub fn decode(text: &str) -> Result<Self, MachineProfileError> {
        let wire: MachineProfileWire = serde_json::from_str(text)
            .map_err(|error| MachineProfileError::Json(error.to_string()))?;
        if wire.format != MACHINE_PROFILE_FORMAT {
            return Err(MachineProfileError::UnsupportedFormat(wire.format));
        }
        if wire.version != MACHINE_PROFILE_VERSION {
            return Err(MachineProfileError::UnsupportedVersion(wire.version));
        }
        let base_text = serde_json::to_string(&wire.base)
            .map_err(|error| MachineProfileError::Json(error.to_string()))?;
        let base = ProfileV1::decode(&base_text).map_err(MachineProfileError::Base)?;
        Self::new(base, wire.host_extras, wire.nix_profile, wire.unknowns)
    }

    pub fn to_json(&self) -> Result<String, MachineProfileError> {
        serde_json::to_string(self).map_err(|error| MachineProfileError::Json(error.to_string()))
    }

    #[must_use]
    pub fn format(&self) -> MachineProfileFormat {
        self.format
    }

    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    #[must_use]
    pub fn base(&self) -> &ProfileV1 {
        &self.base
    }

    #[must_use]
    pub fn host_extras(&self) -> &HostExtras {
        &self.host_extras
    }

    #[must_use]
    pub fn nix_profile(&self) -> &Fact<Vec<PackageProfile>> {
        &self.nix_profile
    }

    #[must_use]
    pub fn unknowns(&self) -> &[ProfileUnknown] {
        &self.unknowns
    }

    fn validate(&self) -> Result<(), MachineProfileError> {
        if self.format != MachineProfileFormat::NhsMachineProfile {
            return Err(invalid("format must be nhs-machine-profile"));
        }
        if self.version != MACHINE_PROFILE_VERSION {
            return Err(MachineProfileError::UnsupportedVersion(self.version));
        }
        validate_distribution(&self.host_extras.distribution)?;
        validate_known_string("kernel", &self.host_extras.kernel)?;
        if let Fact::Known(packages) = &self.nix_profile {
            let mut previous: Option<&str> = None;
            for package in packages {
                if !valid_profile_name(&package.name) {
                    return Err(invalid(
                        "nix_profile package name contains an unsafe string",
                    ));
                }
                if let Some(previous) = previous {
                    if previous == package.name {
                        return Err(invalid(format!(
                            "duplicate nix_profile package: {}",
                            package.name
                        )));
                    }
                    if previous > package.name.as_str() {
                        return Err(invalid(
                            "nix_profile packages must be sorted before validation",
                        ));
                    }
                }
                previous = Some(&package.name);
            }
        }
        for (index, unknown) in self.unknowns.iter().enumerate() {
            validate_scope(&unknown.scope, &format!("unknowns[{index}].scope"))?;
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> MachineProfileError {
    MachineProfileError::Invalid(message.into())
}

fn validate_distribution(distribution: &Fact<DistributionInfo>) -> Result<(), MachineProfileError> {
    if let Fact::Known(info) = distribution {
        validate_known_string("host_extras.distribution.id", &info.id)?;
        validate_known_string("host_extras.distribution.version_id", &info.version_id)?;
        validate_known_string("host_extras.distribution.pretty_name", &info.pretty_name)?;
    }
    Ok(())
}

fn validate_known_string(field: &str, fact: &Fact<String>) -> Result<(), MachineProfileError> {
    if let Fact::Known(value) = fact {
        if value.is_empty()
            || value.starts_with('/')
            || value.starts_with('~')
            || value.contains('\0')
            || value.contains("://")
            || has_parent_segment(value)
        {
            return Err(invalid(format!("{field} contains an unsafe string")));
        }
    }
    Ok(())
}

fn validate_scope(scope: &str, field: &str) -> Result<(), MachineProfileError> {
    if scope.is_empty()
        || scope.starts_with('/')
        || scope.contains('\0')
        || has_parent_segment(scope)
    {
        return Err(invalid(format!("{field} is not a portable scope")));
    }
    Ok(())
}
