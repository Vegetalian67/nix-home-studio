#![allow(
    clippy::indexing_slicing,
    clippy::items_after_statements,
    clippy::match_same_arms,
    clippy::if_same_then_else,
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps
)]

//! M8 read-only Flake Foundation: static model and parsers.
//!
//! This module reads text/JSON only. It never evaluates Nix, starts a process,
//! touches the network or writes a user file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rnix::ast::HasEntry;
use serde::{Deserialize, Serialize};

pub const FLAKE_FORMAT_VERSION: u32 = 1;
pub const MAX_FLAKE_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactSource {
    Static,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub source: FactSource,
    pub evaluated: bool,
}

impl Provenance {
    fn static_fact() -> Self {
        Self {
            source: FactSource::Static,
            evaluated: false,
        }
    }
    fn host_fact() -> Self {
        Self {
            source: FactSource::Host,
            evaluated: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Found,
    Missing,
    Unreadable {
        code: String,
        detail: String,
    },
    Malformed {
        code: String,
        line: Option<u32>,
        detail: String,
    },
    Unsupported {
        code: String,
        detail: String,
    },
    TooLarge {
        limit: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileFact {
    pub path: PathBuf,
    pub state: FileState,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactState {
    Found,
    Partial,
    Unknown,
    MissingLock,
    Unsupported,
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    Flake,
    Path,
    Git,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownCode {
    DynamicExpression,
    UnsupportedSyntax,
    MissingLockEntry,
    UnmatchedLockNode,
    LockCycle,
    UnsupportedLockVersion,
    TooLarge,
    Unreadable,
    Unknown,
}
impl UnknownCode {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::DynamicExpression => "dynamic_expression",
            Self::UnsupportedSyntax => "unsupported_syntax",
            Self::MissingLockEntry => "missing_lock_entry",
            Self::UnmatchedLockNode => "unmatched_lock_node",
            Self::LockCycle => "lock_cycle",
            Self::UnsupportedLockVersion => "unsupported_lock_version",
            Self::TooLarge => "too_large",
            Self::Unreadable => "unreadable",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnknownFact {
    pub code: UnknownCode,
    pub scope: String,
    pub detail: String,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockOriginal {
    pub input_type: Option<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub rev: Option<String>,
    pub reference: Option<String>,
    pub url: Option<String>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedRef {
    pub revision: Option<String>,
    pub nar_hash: Option<String>,
    pub last_modified: Option<u64>,
    pub locked_type: Option<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub reference: Option<String>,
    pub url: Option<String>,
    pub raw: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockInputEdge {
    pub name: String,
    pub node: Option<String>,
    pub follows: Option<String>,
    pub state: FactState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowEdge {
    pub input: String,
    pub target: String,
    pub state: FactState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockNode {
    pub id: String,
    pub original: Option<LockOriginal>,
    pub locked: Option<LockedRef>,
    pub inputs: Vec<LockInputEdge>,
    pub follows: Vec<FollowEdge>,
    pub state: FactState,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockFact {
    pub path: PathBuf,
    pub state: FileState,
    pub version: Option<u32>,
    pub root_node: Option<String>,
    pub root_inputs: Vec<LockInputEdge>,
    pub nodes: Vec<LockNode>,
    pub unmatched_nodes: Vec<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputRef {
    pub raw: String,
    pub input_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputFact {
    pub name: String,
    pub original: Option<InputRef>,
    pub locked: Option<LockedRef>,
    pub follows: Vec<FollowEdge>,
    pub kind: InputKind,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputFact {
    pub name: String,
    pub state: FactState,
    pub detail: Option<String>,
    pub provenance: Provenance,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputsFact {
    pub attribute_names: Vec<OutputFact>,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomeManagerFact {
    pub attr: Option<String>,
    pub main_file: Option<PathBuf>,
    pub references_home_nix: Option<bool>,
    pub modules: Vec<PathBuf>,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NixosFact {
    pub host: Option<String>,
    pub main_file: Option<PathBuf>,
    pub home_manager_module: Option<bool>,
    pub state: FactState,
    pub provenance: Provenance,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatibilityFact {
    pub host_arch: String,
    pub host_os: String,
    pub host_provenance: Provenance,
    pub declared_systems: Vec<String>,
    pub nixpkgs_revision: Option<String>,
    pub home_manager_revision: Option<String>,
    pub flake_provenance: Provenance,
    pub provenance: Provenance,
    pub state: FactState,
    pub unknowns: Vec<UnknownFact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlakeSnapshot {
    pub format_version: u32,
    pub root: PathBuf,
    pub flake_nix: FileFact,
    pub flake_lock: LockFact,
    pub inputs: Vec<InputFact>,
    pub outputs: OutputsFact,
    pub home_manager: Option<HomeManagerFact>,
    pub nixos: Option<NixosFact>,
    pub compatibility: CompatibilityFact,
    pub unknowns: Vec<UnknownFact>,
}

/// Input from the adapter: bounded bytes plus the read state.
#[derive(Debug, Clone)]
pub struct FileInput {
    pub path: PathBuf,
    pub state: FileState,
    pub text: Option<String>,
}

impl FileInput {
    #[must_use]
    pub fn found(path: PathBuf, text: String) -> Self {
        Self {
            path,
            state: FileState::Found,
            text: Some(text),
        }
    }
    #[must_use]
    pub fn state(path: PathBuf, state: FileState) -> Self {
        Self {
            path,
            state,
            text: None,
        }
    }
}

/// Parse both root files into the static snapshot. No file is read here.
#[must_use]
pub fn parse_snapshot(
    root: &Path,
    flake: FileInput,
    lock: &FileInput,
    host_arch: &str,
    host_os: &str,
) -> FlakeSnapshot {
    let mut unknowns = Vec::new();
    let (lock_fact, mut lock_unknowns) = parse_lock(lock);
    unknowns.append(&mut lock_unknowns);
    let text = flake.text.as_deref().unwrap_or("");
    let mut flake_state = flake.state.clone();
    if matches!(flake_state, FileState::Found) && !rnix::Root::parse(text).errors().is_empty() {
        flake_state = FileState::Malformed {
            code: "syntax_error".to_string(),
            line: None,
            detail: "flake.nix is not valid Nix".to_string(),
        };
    }
    let parsed = parse_text(root, text, &flake_state, &mut unknowns);
    let mapped_state = mapped_file_state(&flake_state);
    if let Some(unknown) = file_unknown(&flake_state, "flake.nix") {
        unknowns.push(unknown);
    }
    let lock_state = mapped_file_state(&lock_fact.state);
    if lock_fact.state != FileState::Found {
        if let Some(unknown) = file_unknown(&lock_fact.state, "flake.lock") {
            unknowns.push(unknown);
        }
    }
    let outputs_state = combine_state(
        mapped_state.clone(),
        if parsed.dynamic {
            FactState::Partial
        } else {
            FactState::Found
        },
    );
    let compatibility_state = combine_state(outputs_state.clone(), lock_state.clone());
    let inputs = merge_inputs(&parsed.inputs, &lock_fact, &flake_state, &mut unknowns);
    let nixpkgs_revision = inputs
        .get("nixpkgs")
        .and_then(|input| input.locked.as_ref())
        .and_then(|locked| locked.revision.clone());
    let home_manager_revision = inputs
        .get("home-manager")
        .and_then(|input| input.locked.as_ref())
        .and_then(|locked| locked.revision.clone());
    let mut declared_systems = parsed.systems;
    declared_systems.sort_unstable();
    declared_systems.dedup();
    let compatibility = CompatibilityFact {
        host_arch: host_arch.to_string(),
        host_os: host_os.to_string(),
        host_provenance: Provenance::host_fact(),
        declared_systems,
        nixpkgs_revision,
        home_manager_revision,
        flake_provenance: Provenance::static_fact(),
        provenance: Provenance {
            source: FactSource::Host,
            evaluated: false,
        },
        state: compatibility_state,
        unknowns: unknowns.clone(),
    };
    let outputs = OutputsFact {
        attribute_names: parsed
            .output_names
            .into_iter()
            .map(|name| OutputFact {
                name,
                state: if parsed.dynamic {
                    FactState::Partial
                } else {
                    FactState::Found
                },
                detail: None,
                provenance: Provenance::static_fact(),
            })
            .collect(),
        state: outputs_state,
        provenance: Provenance::static_fact(),
        unknowns: unknowns.clone(),
    };
    let home_manager = parsed.home_attr.map(|attr| HomeManagerFact {
        attr: Some(attr),
        main_file: parsed.home_main.clone(),
        references_home_nix: parsed.references_home_nix,
        modules: parsed.home_modules.clone(),
        state: if mapped_state == FactState::Found && !parsed.dynamic && !parsed.home_partial {
            FactState::Found
        } else {
            FactState::Partial
        },
        provenance: Provenance::static_fact(),
        unknowns: if parsed.home_partial || parsed.dynamic {
            vec![unknown(
                if parsed.home_partial {
                    UnknownCode::UnsupportedSyntax
                } else {
                    UnknownCode::DynamicExpression
                },
                "home_manager",
                if parsed.home_partial {
                    "the module list contains a non-literal item"
                } else {
                    "the module shape is not fully static"
                },
            )]
        } else {
            Vec::new()
        },
    });
    let nixos = parsed.nixos_host.map(|host| NixosFact {
        host: Some(host),
        main_file: parsed.nixos_main.clone(),
        home_manager_module: parsed.nixos_hm,
        state: if mapped_state == FactState::Found && !parsed.dynamic && !parsed.nixos_partial {
            FactState::Found
        } else {
            FactState::Partial
        },
        provenance: Provenance::static_fact(),
        unknowns: if parsed.nixos_partial || parsed.dynamic {
            vec![unknown(
                if parsed.nixos_partial {
                    UnknownCode::UnsupportedSyntax
                } else {
                    UnknownCode::DynamicExpression
                },
                "nixos",
                if parsed.nixos_partial {
                    "the module list contains a non-literal item"
                } else {
                    "the module shape is not fully static"
                },
            )]
        } else {
            Vec::new()
        },
    });
    FlakeSnapshot {
        format_version: FLAKE_FORMAT_VERSION,
        root: root.to_path_buf(),
        flake_nix: FileFact {
            path: flake.path,
            state: flake_state,
            provenance: Provenance::static_fact(),
        },
        flake_lock: lock_fact,
        inputs: inputs.into_values().collect(),
        outputs,
        home_manager,
        nixos,
        compatibility,
        unknowns,
    }
}

struct ParsedText {
    inputs: BTreeMap<String, InputFact>,
    output_names: Vec<String>,
    home_attr: Option<String>,
    home_main: Option<PathBuf>,
    home_modules: Vec<PathBuf>,
    home_partial: bool,
    references_home_nix: Option<bool>,
    nixos_host: Option<String>,
    nixos_main: Option<PathBuf>,
    nixos_modules: Vec<PathBuf>,
    nixos_partial: bool,
    nixos_hm: Option<bool>,
    systems: Vec<String>,
    dynamic: bool,
}

fn parse_text(
    root: &Path,
    text: &str,
    state: &FileState,
    unknowns: &mut Vec<UnknownFact>,
) -> ParsedText {
    let mut parsed = ParsedText {
        inputs: BTreeMap::new(),
        output_names: Vec::new(),
        home_attr: None,
        home_main: None,
        home_modules: Vec::new(),
        home_partial: false,
        references_home_nix: None,
        nixos_host: None,
        nixos_main: None,
        nixos_modules: Vec::new(),
        nixos_partial: false,
        nixos_hm: None,
        systems: Vec::new(),
        dynamic: false,
    };
    if !matches!(state, FileState::Found) {
        return parsed;
    }
    let root_ast = rnix::Root::parse(text);
    if !root_ast.errors().is_empty() {
        unknowns.push(unknown(
            UnknownCode::UnsupportedSyntax,
            "flake.nix",
            "syntax error",
        ));
        return parsed;
    }
    let Some(expr) = root_ast.tree().expr() else {
        return parsed;
    };
    let mut bindings = Vec::new();
    collect_bindings(&expr, &mut Vec::new(), &mut bindings, &mut parsed.dynamic);
    for (path, value) in bindings {
        let joined = path.join(".");
        for segment in &path {
            if matches!(
                segment.as_str(),
                "x86_64-linux" | "aarch64-linux" | "x86_64-darwin" | "aarch64-darwin"
            ) {
                parsed.systems.push(segment.clone());
            }
        }
        if path.first().is_some_and(|segment| segment == "inputs") {
            if path.len() == 3 && path[2] == "url" {
                if let Some(raw) = literal_string(&value) {
                    add_input(&mut parsed, &path[1], raw, false);
                }
            } else if path.last().is_some_and(|segment| segment == "follows") {
                if let Some(target) = literal_string(&value) {
                    add_input(&mut parsed, &path[1], target, true);
                }
            } else if path.len() > 3
                && path[2] == "inputs"
                && path.last().is_some_and(|segment| segment == "follows")
            {
                if let Some(target) = literal_string(&value) {
                    add_input(&mut parsed, &path[1], target, true);
                }
            }
        }
        if path.first().is_some_and(|segment| segment == "outputs") {
            if path.len() == 1 {
                collect_system_literals(&value, &mut parsed.systems);
            }
            if path.len() >= 2 {
                let name = path[1].clone();
                if !parsed.output_names.contains(&name) {
                    parsed.output_names.push(name.clone());
                }
                if name == "homeConfigurations" && path.len() >= 3 {
                    parsed.home_attr = Some(path[2].clone());
                    if path
                        .last()
                        .is_some_and(|segment| segment == "imports" || segment == "modules")
                    {
                        if !list_fully_literal(&value) {
                            parsed.home_partial = true;
                            unknowns.push(unknown(
                                UnknownCode::UnsupportedSyntax,
                                "home_manager",
                                "a module list contains a non-literal item",
                            ));
                        }
                        for item in literal_list(&value) {
                            if let Some(module) = relative_path(root, &item) {
                                parsed.home_modules.push(module);
                            }
                            if item.ends_with("home.nix") {
                                parsed.references_home_nix = Some(true);
                                parsed.home_main = relative_path(root, &item);
                            }
                        }
                    }
                }
                if name == "nixosConfigurations" && path.len() >= 3 {
                    parsed.nixos_host = Some(path[2].clone());
                    if path
                        .last()
                        .is_some_and(|segment| segment == "imports" || segment == "modules")
                    {
                        if !list_fully_literal(&value) {
                            parsed.nixos_partial = true;
                            unknowns.push(unknown(
                                UnknownCode::UnsupportedSyntax,
                                "nixos",
                                "a module list contains a non-literal item",
                            ));
                        }
                        for item in literal_list(&value) {
                            if let Some(module) = relative_path(root, &item) {
                                parsed.nixos_modules.push(module);
                            }
                        }
                    }
                    if expr_mentions_home_manager(&value) {
                        parsed.nixos_hm = Some(true);
                    }
                }
            }
            if path.last().is_some_and(|segment| segment == "systems") {
                parsed.systems.extend(literal_list(&value));
            }
        }
        if path.last().is_some_and(|segment| segment == "systems") {
            parsed.systems.extend(literal_list(&value));
        }
        if joined.contains("imports") || joined.contains("modules") {
            for item in literal_list(&value) {
                if item.ends_with("home.nix") {
                    parsed.references_home_nix = Some(true);
                    parsed.home_main = relative_path(root, &item);
                }
            }
        }
    }
    parsed.home_modules.sort_unstable();
    parsed.home_modules.dedup();
    parsed.nixos_modules.sort_unstable();
    parsed.nixos_modules.dedup();
    parsed.nixos_main = parsed
        .nixos_modules
        .iter()
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name == "configuration.nix")
        })
        .cloned()
        .or_else(|| parsed.nixos_modules.first().cloned());
    if parsed.home_attr.is_some() && parsed.references_home_nix.is_none() {
        parsed.references_home_nix = Some(false);
    }
    parsed.systems.sort_unstable();
    parsed.systems.dedup();
    parsed.output_names.sort_unstable();
    parsed.output_names.dedup();
    if parsed.dynamic {
        unknowns.push(unknown(
            UnknownCode::DynamicExpression,
            "outputs",
            "an unsupported or dynamic output shape was not evaluated",
        ));
    }
    parsed
}

fn collect_bindings(
    expr: &rnix::ast::Expr,
    prefix: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, rnix::ast::Expr)>,
    dynamic: &mut bool,
) {
    use rnix::ast;
    match expr {
        ast::Expr::AttrSet(set) => {
            for binding in set.attrpath_values() {
                let Some(attrpath) = binding.attrpath() else {
                    continue;
                };
                let mut path = prefix.clone();
                for attr in attrpath.attrs() {
                    let segment = attr.to_string().trim_matches('"').to_string();
                    if segment.contains("${") {
                        *dynamic = true;
                    }
                    path.push(segment);
                }
                if let Some(value) = binding.value() {
                    out.push((path.clone(), value.clone()));
                    collect_bindings(&value, &mut path, out, dynamic);
                }
            }
        }
        ast::Expr::Lambda(lambda) => {
            if let Some(body) = lambda.body() {
                collect_bindings(&body, prefix, out, dynamic);
            }
        }
        ast::Expr::Paren(paren) => {
            if let Some(inner) = paren.expr() {
                collect_bindings(&inner, prefix, out, dynamic);
            }
        }
        ast::Expr::Apply(apply) => {
            *dynamic = true;
            if let Some(lambda) = apply.lambda() {
                collect_bindings(&lambda, prefix, out, dynamic);
            }
            if let Some(argument) = apply.argument() {
                collect_bindings(&argument, prefix, out, dynamic);
            }
        }
        ast::Expr::BinOp(binop) => {
            *dynamic = true;
            if let Some(lhs) = binop.lhs() {
                collect_bindings(&lhs, prefix, out, dynamic);
            }
            if let Some(rhs) = binop.rhs() {
                collect_bindings(&rhs, prefix, out, dynamic);
            }
        }
        ast::Expr::LetIn(let_in) => {
            if let Some(body) = let_in.body() {
                collect_bindings(&body, prefix, out, dynamic);
            }
        }
        _ => {}
    }
}

const KNOWN_SYSTEMS: [&str; 4] = [
    "x86_64-linux",
    "aarch64-linux",
    "x86_64-darwin",
    "aarch64-darwin",
];

fn collect_system_literals(expr: &rnix::ast::Expr, systems: &mut Vec<String>) {
    use rnix::ast;
    match expr {
        ast::Expr::Select(select) => {
            if let Some(attrpath) = select.attrpath() {
                for attr in attrpath.attrs() {
                    let name = attr.to_string();
                    let name = name.trim_matches('"');
                    if KNOWN_SYSTEMS.contains(&name) {
                        systems.push(name.to_string());
                    }
                }
            }
            if let Some(inner) = select.expr() {
                collect_system_literals(&inner, systems);
            }
        }
        ast::Expr::AttrSet(set) => {
            for binding in set.attrpath_values() {
                if let Some(attrpath) = binding.attrpath() {
                    let name = attrpath.to_string();
                    if name == "description" {
                        continue;
                    }
                }
                if let Some(value) = binding.value() {
                    collect_system_literals(&value, systems);
                }
            }
        }
        ast::Expr::List(list) => {
            for item in list.items() {
                if let Some(value) = literal_value(&item) {
                    if KNOWN_SYSTEMS.contains(&value.as_str()) {
                        systems.push(value);
                    }
                } else {
                    collect_system_literals(&item, systems);
                }
            }
        }
        ast::Expr::Lambda(lambda) => {
            if let Some(body) = lambda.body() {
                collect_system_literals(&body, systems);
            }
        }
        ast::Expr::Apply(apply) => {
            if let Some(lambda) = apply.lambda() {
                collect_system_literals(&lambda, systems);
            }
            if let Some(argument) = apply.argument() {
                collect_system_literals(&argument, systems);
            }
        }
        ast::Expr::Paren(paren) => {
            if let Some(inner) = paren.expr() {
                collect_system_literals(&inner, systems);
            }
        }
        ast::Expr::BinOp(binop) => {
            if let Some(lhs) = binop.lhs() {
                collect_system_literals(&lhs, systems);
            }
            if let Some(rhs) = binop.rhs() {
                collect_system_literals(&rhs, systems);
            }
        }
        ast::Expr::LetIn(let_in) => {
            if let Some(body) = let_in.body() {
                collect_system_literals(&body, systems);
            }
        }
        ast::Expr::Str(_)
        | ast::Expr::PathAbs(_)
        | ast::Expr::PathRel(_)
        | ast::Expr::PathHome(_)
        | ast::Expr::PathSearch(_) => {
            if let Some(value) = literal_value(expr) {
                if KNOWN_SYSTEMS.contains(&value.as_str()) {
                    systems.push(value);
                }
            }
        }
        _ => {}
    }
}

fn add_input(parsed: &mut ParsedText, name: &str, value: String, follows: bool) {
    let entry = parsed
        .inputs
        .entry(name.to_string())
        .or_insert_with(|| empty_input(name));
    if follows {
        entry.follows.push(FollowEdge {
            input: name.to_string(),
            target: value,
            state: FactState::Found,
        });
    } else {
        entry.kind = input_kind(&value);
        entry.original = Some(InputRef {
            raw: value,
            input_type: Some(format!("{:?}", entry.kind).to_lowercase()),
        });
        entry.state = FactState::Found;
    }
}

fn literal_string(expr: &rnix::ast::Expr) -> Option<String> {
    let raw = expr.to_string();
    if raw.starts_with('"') && raw.ends_with('"') && !raw.contains("${") {
        Some(raw.get(1..raw.len() - 1)?.to_string())
    } else {
        None
    }
}

fn list_fully_literal(expr: &rnix::ast::Expr) -> bool {
    let rnix::ast::Expr::List(list) = expr else {
        return false;
    };
    list.items().all(|item| literal_value(&item).is_some())
}

fn literal_list(expr: &rnix::ast::Expr) -> Vec<String> {
    let rnix::ast::Expr::List(list) = expr else {
        return Vec::new();
    };
    list.items()
        .filter_map(|item| literal_value(&item))
        .collect()
}

fn literal_value(expr: &rnix::ast::Expr) -> Option<String> {
    match expr {
        rnix::ast::Expr::PathAbs(_)
        | rnix::ast::Expr::PathRel(_)
        | rnix::ast::Expr::PathHome(_)
        | rnix::ast::Expr::PathSearch(_) => Some(expr.to_string()),
        _ => literal_string(expr),
    }
}

fn expr_mentions_home_manager(expr: &rnix::ast::Expr) -> bool {
    use rnix::ast;
    match expr {
        ast::Expr::Str(_)
        | ast::Expr::PathAbs(_)
        | ast::Expr::PathRel(_)
        | ast::Expr::PathHome(_)
        | ast::Expr::PathSearch(_) => expr.to_string().contains("home-manager"),
        ast::Expr::AttrSet(set) => set.attrpath_values().any(|binding| {
            binding
                .value()
                .is_some_and(|value| expr_mentions_home_manager(&value))
        }),
        ast::Expr::List(list) => list.items().any(|item| expr_mentions_home_manager(&item)),
        ast::Expr::Lambda(lambda) => lambda
            .body()
            .is_some_and(|body| expr_mentions_home_manager(&body)),
        ast::Expr::Apply(apply) => {
            apply
                .lambda()
                .is_some_and(|value| expr_mentions_home_manager(&value))
                || apply
                    .argument()
                    .is_some_and(|value| expr_mentions_home_manager(&value))
        }
        ast::Expr::Paren(paren) => paren
            .expr()
            .is_some_and(|inner| expr_mentions_home_manager(&inner)),
        _ => false,
    }
}

fn relative_path(root: &Path, literal: &str) -> Option<PathBuf> {
    if literal.starts_with('/') {
        return Some(PathBuf::from(literal));
    }
    let relative = literal.strip_prefix("./").unwrap_or(literal);
    Some(root.join(relative))
}

fn empty_input(name: &str) -> InputFact {
    InputFact {
        name: name.to_string(),
        original: None,
        locked: None,
        follows: Vec::new(),
        kind: InputKind::Unknown,
        state: FactState::Unknown,
        provenance: Provenance::static_fact(),
        unknowns: Vec::new(),
    }
}

fn input_kind(value: &str) -> InputKind {
    if value.starts_with("path:") || value.starts_with("./") || value.starts_with("../") {
        InputKind::Path
    } else if value.starts_with("git") || value.starts_with("github:") {
        InputKind::Git
    } else if value.starts_with("flake:") {
        InputKind::Flake
    } else {
        InputKind::Unknown
    }
}

fn unknown(code: UnknownCode, scope: &str, detail: &str) -> UnknownFact {
    UnknownFact {
        code,
        scope: scope.to_string(),
        detail: detail.to_string(),
        provenance: Provenance::static_fact(),
    }
}

fn merge_inputs(
    flake: &BTreeMap<String, InputFact>,
    lock: &LockFact,
    flake_state: &FileState,
    unknowns: &mut Vec<UnknownFact>,
) -> BTreeMap<String, InputFact> {
    let mut out = flake.clone();
    if matches!(flake_state, FileState::Missing) {
        out.clear();
        return out;
    }
    if matches!(
        lock.state,
        FileState::Missing | FileState::Malformed { .. } | FileState::Unsupported { .. }
    ) {
        for input in out.values_mut() {
            input.state = if matches!(lock.state, FileState::Missing) {
                FactState::MissingLock
            } else {
                FactState::Unknown
            };
            input.locked = None;
        }
    }
    for edge in &lock.root_inputs {
        let node = edge
            .node
            .as_ref()
            .and_then(|id| lock.nodes.iter().find(|node| &node.id == id));
        let entry = out
            .entry(edge.name.clone())
            .or_insert_with(|| empty_input(&edge.name));
        entry.locked = node.and_then(|node| node.locked.clone());
        if entry.original.is_none() {
            entry.original = node
                .and_then(|node| node.original.as_ref())
                .map(|original| InputRef {
                    raw: original.raw.clone().unwrap_or_default(),
                    input_type: original.input_type.clone(),
                });
        }
        entry.state = if node.is_some() {
            FactState::Found
        } else {
            FactState::Unknown
        };
        if node.is_none() {
            unknowns.push(unknown(
                UnknownCode::MissingLockEntry,
                "flake.lock",
                "the input is not present in the lock file",
            ));
        }
    }
    out
}

fn parse_lock(input: &FileInput) -> (LockFact, Vec<UnknownFact>) {
    let mut unknowns = Vec::new();
    let mut lock = LockFact {
        path: input.path.clone(),
        state: input.state.clone(),
        version: None,
        root_node: None,
        root_inputs: Vec::new(),
        nodes: Vec::new(),
        unmatched_nodes: Vec::new(),
        provenance: Provenance::static_fact(),
    };
    if !matches!(input.state, FileState::Found) {
        return (lock, unknowns);
    }
    let Some(text) = input.text.as_deref() else {
        return (lock, unknowns);
    };
    let value: serde_json::Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            lock.state = FileState::Malformed {
                code: "invalid_json".to_string(),
                line: None,
                detail: error.to_string(),
            };
            return (lock, unknowns);
        }
    };
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    lock.version = version;
    if version != Some(7) {
        lock.state = FileState::Unsupported {
            code: "unsupported_lock_version".to_string(),
            detail: "only flake.lock version 7 is supported".to_string(),
        };
        return (lock, unknowns);
    }
    lock.root_node = value
        .get("root")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    let Some(nodes) = value.get("nodes").and_then(serde_json::Value::as_object) else {
        lock.state = FileState::Malformed {
            code: "missing_nodes".to_string(),
            line: None,
            detail: "flake.lock has no nodes object".to_string(),
        };
        return (lock, unknowns);
    };
    let order = ordered_node_ids(text);
    for (id, node) in nodes {
        let original = node
            .get("original")
            .and_then(serde_json::Value::as_object)
            .map(parse_original);
        let locked = node
            .get("locked")
            .and_then(serde_json::Value::as_object)
            .map(parse_locked);
        let mut edges = Vec::new();
        if let Some(inputs) = node.get("inputs").and_then(serde_json::Value::as_object) {
            for (name, edge) in inputs {
                let (node_id, follows, edge_state) = match edge {
                    serde_json::Value::String(id) => (Some(id.clone()), None, FactState::Found),
                    serde_json::Value::Array(parts) if parts.len() == 2 => {
                        let node_id = parts
                            .first()
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string);
                        let follow = parts
                            .get(1)
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string);
                        let state = if node_id.is_some()
                            && (follow.is_some()
                                || parts.get(1).is_some_and(serde_json::Value::is_null))
                        {
                            FactState::Found
                        } else {
                            FactState::Unknown
                        };
                        (node_id, follow, state)
                    }
                    _ => (None, None, FactState::Unknown),
                };
                if edge_state == FactState::Unknown {
                    unknowns.push(unknown(
                        UnknownCode::UnsupportedSyntax,
                        "flake.lock",
                        "an input edge is not a string or a two-element array",
                    ));
                }
                edges.push(LockInputEdge {
                    name: name.clone(),
                    node: node_id,
                    follows,
                    state: edge_state,
                });
            }
        }
        let follows = edges
            .iter()
            .filter_map(|edge| {
                edge.follows.clone().map(|target| FollowEdge {
                    input: edge.name.clone(),
                    target,
                    state: FactState::Found,
                })
            })
            .collect();
        let unknown_edges = edges
            .iter()
            .filter(|edge| edge.state == FactState::Unknown)
            .count();
        let node_state = if unknown_edges == 0 {
            FactState::Found
        } else if unknown_edges == edges.len() {
            FactState::Unknown
        } else {
            FactState::Partial
        };
        lock.nodes.push(LockNode {
            id: id.clone(),
            original,
            locked,
            inputs: edges,
            follows,
            state: node_state,
            provenance: Provenance::static_fact(),
        });
    }
    lock.nodes.sort_by_key(|node| {
        order
            .iter()
            .position(|id| id == &node.id)
            .unwrap_or(usize::MAX)
    });
    validate_lock(&mut lock, &mut unknowns);
    if let Some(root) = &lock.root_node {
        if let Some(node) = lock.nodes.iter().find(|node| &node.id == root) {
            lock.root_inputs.clone_from(&node.inputs);
        }
    }
    (lock, unknowns)
}

fn validate_lock(lock: &mut LockFact, unknowns: &mut Vec<UnknownFact>) {
    let root = lock.root_node.clone();
    let Some(root_id) = root else {
        unknowns.push(unknown(
            UnknownCode::MissingLockEntry,
            "flake.lock",
            "the lock has no root node",
        ));
        lock.state = FileState::Malformed {
            code: "missing_root".to_string(),
            line: None,
            detail: "the lock has no root node".to_string(),
        };
        lock.root_inputs.clear();
        return;
    };
    let ids: std::collections::BTreeSet<String> =
        lock.nodes.iter().map(|node| node.id.clone()).collect();
    if !ids.contains(&root_id) {
        unknowns.push(unknown(
            UnknownCode::MissingLockEntry,
            "flake.lock",
            "the root node is absent from nodes",
        ));
        lock.state = FileState::Malformed {
            code: "root_absent".to_string(),
            line: None,
            detail: "the root node is absent from nodes".to_string(),
        };
        lock.root_inputs.clear();
        return;
    }
    for index in 0..lock.nodes.len() {
        for edge_index in 0..lock.nodes[index].inputs.len() {
            let target = lock.nodes[index].inputs[edge_index].node.clone();
            if target.as_ref().is_some_and(|target| !ids.contains(target)) {
                lock.nodes[index].inputs[edge_index].state = FactState::Unknown;
                unknowns.push(unknown(
                    UnknownCode::MissingLockEntry,
                    "flake.lock",
                    "a lock edge names a node that is absent",
                ));
            }
        }
    }
    let adjacency: std::collections::BTreeMap<String, Vec<String>> = lock
        .nodes
        .iter()
        .map(|node| {
            (
                node.id.clone(),
                node.inputs
                    .iter()
                    .filter_map(|edge| edge.node.clone())
                    .collect(),
            )
        })
        .collect();
    let mut reachable = std::collections::BTreeSet::new();
    let mut stack = vec![root_id.clone()];
    while let Some(id) = stack.pop() {
        if !reachable.insert(id.clone()) {
            continue;
        }
        if let Some(edges) = adjacency.get(&id) {
            stack.extend(edges.iter().cloned());
        }
    }
    for node in &lock.nodes {
        if !reachable.contains(&node.id) {
            lock.unmatched_nodes.push(node.id.clone());
            unknowns.push(unknown(
                UnknownCode::UnmatchedLockNode,
                "flake.lock",
                "a node is not reachable from the root",
            ));
        }
    }
    fn visit(
        id: &str,
        adjacency: &std::collections::BTreeMap<String, Vec<String>>,
        visiting: &mut Vec<String>,
        done: &mut std::collections::BTreeSet<String>,
        cycle: &mut bool,
    ) {
        if done.contains(id) {
            return;
        }
        if visiting.iter().any(|seen| seen == id) {
            *cycle = true;
            return;
        }
        visiting.push(id.to_string());
        if let Some(edges) = adjacency.get(id) {
            for target in edges {
                visit(target, adjacency, visiting, done, cycle);
            }
        }
        visiting.pop();
        done.insert(id.to_string());
    }
    let mut cycle = false;
    let mut done = std::collections::BTreeSet::new();
    for id in adjacency.keys() {
        visit(id, &adjacency, &mut Vec::new(), &mut done, &mut cycle);
    }
    if cycle {
        unknowns.push(unknown(
            UnknownCode::LockCycle,
            "flake.lock",
            "a node cycle was detected",
        ));
    }
}

fn ordered_node_ids(text: &str) -> Vec<String> {
    let Some(nodes_at) = text.find("\"nodes\"") else {
        return Vec::new();
    };
    let Some(colon) = text[nodes_at..].find(':') else {
        return Vec::new();
    };
    let Some(brace) = text[nodes_at + colon..].find('{') else {
        return Vec::new();
    };
    let start = nodes_at + colon + brace + 1;
    let bytes = text.as_bytes();
    let mut depth = 1usize;
    let mut index = start;
    let mut keys = Vec::new();
    while index < bytes.len() && depth > 0 {
        match bytes.get(index).copied() {
            Some(b'{') => {
                depth += 1;
                index += 1;
            }
            Some(b'}') => {
                depth -= 1;
                index += 1;
            }
            Some(b'"') => {
                let key_start = index + 1;
                let mut end = key_start;
                while end < bytes.len() && bytes.get(end) != Some(&b'"') {
                    end += 1;
                }
                let key = &text[key_start..end];
                if depth == 1 {
                    let mut after = end + 1;
                    while after < bytes.len()
                        && bytes.get(after).is_some_and(u8::is_ascii_whitespace)
                    {
                        after += 1;
                    }
                    if bytes.get(after) == Some(&b':') {
                        keys.push(key.to_string());
                    }
                }
                index = end + 1;
            }
            Some(_) => index += 1,
            None => break,
        }
    }
    keys
}

fn mapped_file_state(state: &FileState) -> FactState {
    match state {
        FileState::Found => FactState::Found,
        FileState::Missing | FileState::Unreadable { .. } => FactState::Unknown,
        FileState::Malformed { .. } => FactState::Unsupported,
        FileState::Unsupported { .. } => FactState::Unsupported,
        FileState::TooLarge { .. } => FactState::TooLarge,
    }
}

fn file_unknown(state: &FileState, scope: &str) -> Option<UnknownFact> {
    match state {
        FileState::Found => None,
        FileState::Missing => Some(unknown(UnknownCode::Unknown, scope, "the file is missing")),
        FileState::Unreadable { code, detail } => Some(unknown(
            UnknownCode::Unreadable,
            scope,
            &format!("{code}: {detail}"),
        )),
        FileState::Malformed { code, detail, .. } => Some(unknown(
            UnknownCode::UnsupportedSyntax,
            scope,
            &format!("{code}: {detail}"),
        )),
        FileState::Unsupported { code, detail } => Some(unknown(
            UnknownCode::UnsupportedSyntax,
            scope,
            &format!("{code}: {detail}"),
        )),
        FileState::TooLarge { limit } => Some(unknown(
            UnknownCode::TooLarge,
            scope,
            &format!("file exceeds {limit} bytes"),
        )),
    }
}

fn state_rank(state: &FactState) -> u8 {
    match state {
        FactState::Found => 0,
        FactState::Partial => 1,
        FactState::Unknown => 2,
        FactState::MissingLock => 3,
        FactState::Unsupported => 4,
        FactState::TooLarge => 5,
    }
}

fn combine_state(left: FactState, right: FactState) -> FactState {
    if state_rank(&left) >= state_rank(&right) {
        left
    } else {
        right
    }
}

fn parse_original(value: &serde_json::Map<String, serde_json::Value>) -> LockOriginal {
    LockOriginal {
        input_type: string(value, "type"),
        owner: string(value, "owner"),
        repo: string(value, "repo"),
        path: string(value, "path"),
        rev: string(value, "rev"),
        reference: string(value, "ref"),
        url: string(value, "url"),
        raw: serde_json::to_string(value).ok(),
    }
}
fn parse_locked(value: &serde_json::Map<String, serde_json::Value>) -> LockedRef {
    LockedRef {
        revision: string(value, "rev"),
        nar_hash: string(value, "narHash"),
        last_modified: value
            .get("lastModified")
            .and_then(serde_json::Value::as_u64),
        locked_type: string(value, "type"),
        owner: string(value, "owner"),
        repo: string(value, "repo"),
        path: string(value, "path"),
        reference: string(value, "ref"),
        url: string(value, "url"),
        raw: serde_json::to_string(value).ok(),
    }
}
fn string(value: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}
