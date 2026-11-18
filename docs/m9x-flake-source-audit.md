# M9.x — Flake source input audit

Status: **read-only audit; no code, configuration or store change made**
Date: 2026-11-19
Trigger: the 2026-11-18 disk audit. The Nix store had grown to 19 GiB while the
project itself is a few megabytes; a garbage collection removed 1763 unreachable
paths and brought the store to 1.4 GiB. Most of the removed bytes were copies of
this repository.

## 1. What the store contained

Before collection:

| Fact | Value |
| --- | --- |
| Store size | 19 GiB |
| Store paths | 7337 (1763 dead, 5574 live) |
| `*-source` paths | 113 |
| `*-source` total (NAR size) | 13.97 GB, all dead |
| Typical copy size | 150–368 MB |

One sampled copy (`03vnj2…-source`, 357 MB) contained:

| Entry | Size |
| --- | --- |
| `target/` | 346 MB |
| `upstream/` | 4.3 MB |
| `.git/` | 3.7 MB |
| `crates/`, `docs/`, `AGENTS.md`, `flake.nix`, … | the rest |

That is a full worktree copy, including build output, git metadata and the
read-only upstream clones. The derivation `src` in `flake.nix` excludes exactly
those entries, and the six `-source` paths that remain after collection are 1–2
MB each — so the filter works; the waste came from the **flake self-copy**, which
is produced before evaluation and is not filtered by `cleanSourceWith`.

## 2. Verified copy semantics

A throwaway probe repo in `/var/tmp/nhs-flakeprobe` (tracked file, 5 MB
gitignored file, untracked file, `.git`) was resolved through each reference
form. Results are from `nix flake archive` / `nix flake metadata` on Nix 2.35.4:

| Reference | Copied into the store | Size |
| --- | --- | --- |
| `path:/var/tmp/nhs-flakeprobe` | whole tree: `.git`, gitignored file, untracked file | 5.2 MB |
| `git+file:///var/tmp/nhs-flakeprobe` | tracked files only (no `.git`, no ignored, no untracked) | 12 KB |
| `.` inside the repo | same as `git+file://` | 12 KB |
| absolute path `/var/tmp/nhs-flakeprobe` | same as `.` | 12 KB |

So only an explicit **path-type** source copies the whole worktree. `.`,
absolute paths and `git+file://` all use git semantics on a git repository.

Current repository check (2026-11-19, working tree dirty but no `target/`):

```
nix flake archive . --json   → 8gjg7y…-source, 2.7 MB, no .git/target/upstream
```

## 3. Attribution

Confirmed: the 13.97 GB of dead copies were full-worktree copies, which only
path-type sources produce.

Not established: which invocation produced them. The current repository has no
`path:` usage in `README.md`, `scripts/`, `crates/` or `flake.nix`; the only
`path:` in repository history is the M8 test fixture
`local.url = "path:./local"`. The plausible producers are one-off external
commands (for example `nix build path:.` or `nix store add-path .`) rather than
the documented `nix build .#nhs-cli` flow. Because those commands were not
recorded, this cannot be proven from surviving data.

The mechanism consequence is certain regardless of the caller: every
path-type evaluation of a working tree that contains `target/` stores another
~350 MB, and each worktree change produces a new hash and therefore a new copy.

## 4. Guardrails (proposed M9.x task; not implemented)

1. Standardise flake references: use `.` / `git+file://`; do not document or
   script `path:` builds.
2. Commit or stage files before builds: git semantics do not copy untracked
   files, so new files must be tracked to participate in a build.
3. Keep the Cargo target outside the repository (`CARGO_TARGET_DIR` under
   `/var/tmp`) as the existing project rule already requires.
4. Add an automated check — e.g. `scripts/check-source-boundary.sh` — that runs
   `nix flake archive .`, then asserts the self source is below a size bound and
   contains no `.git`, `target` or `upstream` entries.
5. Verify with a real build (clear the eval cache, build, inspect the new
   `-source` path) rather than only scanning configuration text.
6. Record the engineering lesson: a path flake copies the entire worktree,
   including gitignored build output; check free space on the target filesystem
   before a build.

## 5. Non-goals

- No change to `flake.nix`, build scripts or CI in this audit.
- No store, profile, snapshot or GC action.
- The 2026-11-18 store cleanup is out of scope; this document only explains why
  the store grew.

## 6. Open questions

- Was any external tooling (agent or ad-hoc command) using `path:` refs? If the
  answer cannot be recovered, the guard in §4.4 is the only reliable defence.
- Should the boundary check be part of the existing `check-all.sh` gate or a
  separate script? It requires `nix` and a store write, so it may not fit a
  GUI-side gate.
