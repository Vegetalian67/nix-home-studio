//! Turning a selection into a reviewable plan.
//!
//! This is the step every front end needs and none of them should reimplement:
//! render or rewrite the sidecar module, add the import line to the user's main
//! file, and stage both so the diff can be shown. It was written for the CLI
//! (M3–M4) and moved here in M6.2 so the GUI calls the same code instead of a
//! copy — the alternative was two implementations of the same safety rules.
//!
//! Nothing here writes: [`EditEngine::stage`] reads and hashes, and the returned
//! [`Prepared::plan`] is what a front end shows before anything is committed.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::discovery::Layout;
use crate::edit::{EditEngine, EditError, Plan, StateLayout};
use crate::fs::{FsView, SystemFs, WriteFs};
use crate::import::{inject_sidecar, ImportError};
use crate::module::{
    self, Inventory, InventoryProblem, ModuleError, ModuleSpec, Setting, Style, Target,
};

pub use crate::module::SettingsMode;

/// Why a desired set cannot be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesiredSetError {
    /// An explicit removal names an attribute the fresh inventory does not
    /// manage. The file changed outside NHS, so the user must re-check instead of
    /// removing something they did not read.
    RemovalNotManaged { attr: String },
}

impl std::fmt::Display for DesiredSetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RemovalNotManaged { attr } => write!(
                f,
                "`{attr}` is no longer in the NHS-managed package block, so it cannot be \
                 removed. Re-check the configuration first"
            ),
        }
    }
}

impl std::error::Error for DesiredSetError {}

/// Build the package set a plan should write, from the fresh managed block and
/// the two explicit user sets.
///
/// `DesiredPackages = (managed − removals) ∪ additions`, compared by exact
/// attribute string, sorted by byte value and de-duplicated. An addition that is
/// also managed (for example it appeared externally after the snapshot) collapses
/// to one copy. A removal outside `managed` is refused: nothing outside the
/// inventory may be removed.
///
/// # Errors
/// [`DesiredSetError::RemovalNotManaged`] when `removals` is not a subset of
/// `managed`.
pub fn desired_packages(
    managed: &[String],
    additions: &[String],
    removals: &[String],
) -> Result<Vec<String>, DesiredSetError> {
    let managed_set: BTreeSet<&str> = managed.iter().map(String::as_str).collect();
    for removal in removals {
        if !managed_set.contains(removal.as_str()) {
            return Err(DesiredSetError::RemovalNotManaged {
                attr: removal.clone(),
            });
        }
    }
    let mut desired: BTreeSet<String> = managed_set
        .iter()
        .filter(|attr| !removals.iter().any(|removal| removal == **attr))
        .map(|attr| (*attr).to_string())
        .collect();
    for addition in additions {
        desired.insert(addition.clone());
    }
    Ok(desired.into_iter().collect())
}

/// Shown when discovery found no Home Manager configuration. It is a hint, not
/// an action: nothing here creates a file.
pub const NO_CONFIG_HINT: &str = "create ~/.config/home-manager/home.nix (classic) or ~/.config/home-manager/flake.nix (flake), or run `home-manager init` to generate a starter configuration";

/// Whether an `Unknown` reason means "no configuration exists" rather than an
/// ambiguity or read failure. `discover` and `plan` must use the same test.
#[must_use]
pub fn is_missing_configuration_reason(reason: &str) -> bool {
    reason.contains("no Home Manager configuration found")
}

/// What the user picked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// Package attribute paths, relative to `pkgs`.
    pub packages: Vec<String>,
    pub settings: Vec<Setting>,
    /// Whether the settings block is rewritten or preserved. Defaults to
    /// [`SettingsMode::KeepExisting`] because a selection that does not name
    /// settings must not erase them.
    pub settings_mode: SettingsMode,
}

/// Everything a front end needs after planning.
#[derive(Debug)]
pub struct Prepared {
    pub layout: Layout,
    pub config_root: PathBuf,
    pub main_file: PathBuf,
    pub module_file: PathBuf,
    pub state_dir: PathBuf,
    pub plan: Plan,
}

/// Where a layout's sidecar module and its import line live.
///
/// One resolver for [`prepare`] and the read-only inventory, so the file a plan
/// rewrites and the file the window lists cannot drift apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sidecar {
    pub config_root: PathBuf,
    pub main_file: PathBuf,
    pub module_file: PathBuf,
    /// The literal to put in the main file's `imports` list.
    pub import_path: String,
}

/// Resolve the sidecar location for an editable layout.
///
/// `module` overrides the default `<config_root>/modules/nhs-packages.nix`.
pub fn sidecar(layout: &Layout, module: Option<&Path>) -> Result<Sidecar, PrepareError> {
    let (config_root, main_file) = editable_root(layout)?;
    let module_file = module.map_or_else(
        || config_root.join("modules").join("nhs-packages.nix"),
        Path::to_path_buf,
    );
    // The import line is a relative path, so a module outside the tree has no
    // representable import. Refuse here rather than letting the engine report a
    // forbidden target later.
    if !module_file.starts_with(&config_root) {
        return Err(PrepareError::ModuleOutsideTree {
            module: module_file.clone(),
            root: config_root.clone(),
        });
    }
    let import_path =
        import_path(&main_file, &module_file).ok_or_else(|| PrepareError::ModuleOutsideTree {
            module: module_file.clone(),
            root: config_root.clone(),
        })?;
    Ok(Sidecar {
        config_root,
        main_file,
        module_file,
        import_path,
    })
}

/// Read a sidecar and report what it says about NHS ownership. Never writes.
///
/// `Absent` is "the resolved sidecar path does not exist". `Invalid` is "it
/// exists but is not a supported managed block, cannot be read, or is not
/// imported by the main file". A valid block is reported with its attributes
/// sorted; the caller decides how to display it.
#[must_use]
pub fn inventory(fs: &dyn FsView, target: &Sidecar) -> Inventory {
    if !fs.exists(&target.module_file) {
        return Inventory::Absent;
    }
    let text = match fs.read_to_string(&target.module_file) {
        Ok(text) => text,
        Err(error) => {
            return Inventory::Invalid(InventoryProblem::Unreadable {
                path: target.module_file.clone(),
                reason: error.to_string(),
            })
        }
    };
    let block = match module::inventory(&text) {
        Ok(block) => block,
        Err(problem) => return Inventory::Invalid(problem),
    };
    let main = match fs.read_to_string(&target.main_file) {
        Ok(text) => text,
        Err(error) => {
            return Inventory::Invalid(InventoryProblem::Unreadable {
                path: target.main_file.clone(),
                reason: error.to_string(),
            })
        }
    };
    match crate::import::sidecar_imported(&main, &target.import_path) {
        Ok(true) => Inventory::Valid(block),
        Ok(false) => Inventory::Invalid(InventoryProblem::NotImported),
        Err(error) => Inventory::Invalid(InventoryProblem::NotSupported {
            detail: error.to_string(),
        }),
    }
}

/// Why planning did not produce a plan.
#[derive(Debug)]
pub enum PrepareError {
    /// This layout is not one this application may edit.
    UnsupportedLayout { kind: String, reason: String },
    /// The sidecar module would live outside the configuration tree, so its
    /// import could not be expressed as a relative path.
    ModuleOutsideTree { module: PathBuf, root: PathBuf },
    /// A file could not be read.
    Read { path: PathBuf, source: io::Error },
    /// The module could not be rendered or rewritten safely.
    Module(ModuleError),
    /// The import could not be added safely.
    Import(ImportError),
    /// The plan could not be staged.
    Edit(EditError),
}

impl PrepareError {
    /// True when the answer is "this application will not do that", false when
    /// something broke. Front ends map these to different exit codes or banners.
    #[must_use]
    pub fn is_refusal(&self) -> bool {
        match self {
            Self::Read { .. } => false,
            Self::UnsupportedLayout { .. }
            | Self::ModuleOutsideTree { .. }
            | Self::Module(_)
            | Self::Import(_) => true,
            Self::Edit(error) => matches!(
                error,
                EditError::Conflict { .. }
                    | EditError::InvalidNix { .. }
                    | EditError::StateInsideConfig { .. }
                    | EditError::DanglingSymlink { .. }
                    | EditError::DuplicatePath { .. }
                    | EditError::InconsistentPlan { .. }
                    | EditError::NoopNotOnDisk { .. }
                    | EditError::ForbiddenTarget { .. }
                    | EditError::AlreadyExists { .. }
            ),
        }
    }
}

impl std::fmt::Display for PrepareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedLayout { kind, reason } => {
                write!(f, "cannot plan a `{kind}` configuration: {reason}")?;
                if kind == "unknown" && is_missing_configuration_reason(reason) {
                    write!(f, "\nhint: {NO_CONFIG_HINT}")?;
                }
                Ok(())
            }
            Self::ModuleOutsideTree { module, root } => write!(
                f,
                "{} is outside the configuration tree at {}, so it cannot be imported",
                module.display(),
                root.display()
            ),
            Self::Read { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::Module(error) => write!(f, "{error}"),
            Self::Import(error) => write!(f, "{error}"),
            Self::Edit(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for PrepareError {}

/// Render or rewrite the sidecar, inject the import, and stage both changes.
///
/// `module` overrides the default `<config_root>/modules/nhs-packages.nix`.
pub fn prepare_on_system(
    layout: &Layout,
    state_dir: &Path,
    module: Option<&Path>,
    selection: &Selection,
) -> Result<Prepared, PrepareError> {
    static SYSTEM: SystemFs = SystemFs;
    prepare(&SYSTEM, layout, state_dir, module, selection)
}

pub fn prepare(
    fs: &dyn WriteFs,
    layout: &Layout,
    state_dir: &Path,
    module: Option<&Path>,
    selection: &Selection,
) -> Result<Prepared, PrepareError> {
    let Sidecar {
        config_root,
        main_file,
        module_file,
        import_path,
    } = sidecar(layout, module)?;

    let spec = ModuleSpec {
        packages: selection.packages.clone(),
        settings: selection.settings.clone(),
    };
    let target = Target::for_layout(layout);
    module::check_target(&spec, target).map_err(PrepareError::Module)?;

    let engine = EditEngine::new(
        fs,
        StateLayout {
            state_dir: state_dir.to_path_buf(),
            config_root: config_root.clone(),
        },
    );
    // A state directory inside the tree is a layout mistake, not a build problem:
    // refuse it while the user is still looking at a plan.
    engine.check_layout().map_err(PrepareError::Edit)?;

    let mut changes = Vec::new();
    if fs.exists(&module_file) {
        let existing = read_text(fs, &module_file)?;
        let text = module::rewrite_with(&existing, &spec, target, selection.settings_mode)
            .map_err(PrepareError::Module)?;
        changes.push(
            engine
                .stage(&module_file, &text)
                .map_err(PrepareError::Edit)?,
        );
    } else {
        let text =
            module::render(&spec, &Style::default(), target).map_err(PrepareError::Module)?;
        changes.push(
            engine
                .stage_create(&module_file, &text)
                .map_err(PrepareError::Edit)?,
        );
    }

    let main_text = read_text(fs, &main_file)?;
    let with_import = inject_sidecar(&main_text, &import_path).map_err(PrepareError::Import)?;
    changes.push(
        engine
            .stage(&main_file, &with_import)
            .map_err(PrepareError::Edit)?,
    );

    Ok(Prepared {
        layout: layout.clone(),
        config_root,
        main_file,
        module_file,
        state_dir: state_dir.to_path_buf(),
        plan: engine.plan(changes),
    })
}

/// The configuration root and main file of a layout this application may edit.
fn editable_root(layout: &Layout) -> Result<(PathBuf, PathBuf), PrepareError> {
    match layout {
        Layout::FlakeHome {
            root, main_file, ..
        } => Ok((root.clone(), main_file.clone())),
        Layout::ClassicHome { main_file } => Ok((
            main_file
                .parent()
                .map_or_else(|| PathBuf::from("/"), Path::to_path_buf),
            main_file.clone(),
        )),
        Layout::FlakeNixos { .. } => Err(PrepareError::UnsupportedLayout {
            kind: "flake-nixos".to_string(),
            reason: "NixOS integration is read-only in this version".to_string(),
        }),
        Layout::ProfileOnly { .. } => Err(PrepareError::UnsupportedLayout {
            kind: "profile-only".to_string(),
            reason: "no Home Manager configuration was found, so there is nothing to plan"
                .to_string(),
        }),
        Layout::Unknown { reason } => Err(PrepareError::UnsupportedLayout {
            kind: "unknown".to_string(),
            reason: reason.clone(),
        }),
    }
}

fn read_text(fs: &dyn WriteFs, path: &Path) -> Result<String, PrepareError> {
    fs.read_to_string(path)
        .map_err(|source| PrepareError::Read {
            path: path.to_path_buf(),
            source,
        })
}

/// The `./modules/x.nix` string to put in the user's file.
///
/// Lexical on purpose: both paths come from the same layout, and the result must
/// stay a plain relative path so it can be written into a Nix list.
fn import_path(main_file: &Path, module_file: &Path) -> Option<String> {
    let from = main_file.parent()?;
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = module_file.components().collect();
    let common = from_parts
        .iter()
        .zip(to_parts.iter())
        .take_while(|(left, right)| left == right)
        .count();
    if common == 0 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from_parts.len() {
        parts.push("..".to_string());
    }
    for component in to_parts.iter().skip(common) {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("./{}", parts.join("/")))
    }
}
