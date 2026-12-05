#![allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use tempfile::tempdir;

use super::{EditEngine, StateLayout};
use crate::fs::{SystemFs, WriteFs};
use crate::test_support::{Fault, Flaky};

/// A failure on the middle file must not touch the files the plan never reached.
///
/// This is the real-filesystem half of the edit-engine failure test: it lives
/// in the crate's unit tests because `WriteFs` is sealed and only `SystemFs`
/// may write the real tree.
#[test]
fn a_failure_does_not_touch_files_the_plan_never_reached() {
    let dir = tempdir().expect("temp dir");
    let root = dir.path().join("config");
    SystemFs.create_dir_all(&root).expect("config tree");
    let paths: Vec<PathBuf> = ["a.nix", "b.nix", "c.nix"]
        .iter()
        .map(|name| root.join(name))
        .collect();
    for path in &paths {
        SystemFs.write(path, b"{\n}\n").expect("seed");
    }
    let inodes_before: Vec<u64> = paths
        .iter()
        .map(|path| std::fs::metadata(path).expect("stat").ino())
        .collect();

    let fs = Flaky::new(SystemFs, Fault::RenameInto("b.nix"));
    let engine = EditEngine::new(
        &fs,
        StateLayout {
            state_dir: dir.path().join("state"),
            config_root: root.clone(),
        },
    );

    let new_text = "{\n  x = 1;\n}\n";
    let plan = engine.plan(
        paths
            .iter()
            .map(|path| engine.stage(path, new_text).expect("stage"))
            .collect(),
    );
    engine.commit(&plan).expect_err("must fail on b.nix");

    let inode_after = std::fs::metadata(&paths[2]).expect("stat").ino();
    assert_eq!(
        inode_after, inodes_before[2],
        "c.nix was never written, so it must not have been replaced"
    );
    assert_eq!(std::fs::read_to_string(&paths[2]).expect("read"), "{\n}\n");
    assert_eq!(
        std::fs::read_to_string(&paths[0]).expect("read"),
        "{\n}\n",
        "a.nix must be restored to its original content"
    );
}
