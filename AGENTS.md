# Nix Home Studio — Agent Instructions

## Mission
Build a beginner-friendly Nix environment manager for Linux (macOS planned) that
brings Nix's package library and reproducible environments to users of any
distribution. The product surface includes package discovery, Home Manager
module generation, safe configuration editing, validation, explicit activation,
generation history, migration and export. Current code does not activate or roll
back; those are roadmap items, not shipped capabilities.

## Current assignment: product phase — follow `docs/product-roadmap.md`

The upstream audit is finished (`docs/upstream-audit.md`) and the application is
implemented through `M12` at L2 (M8 read-only flake foundation and M9 Nix Doctor
were L2-accepted on 2026-11-17; M10–M12 were L2-accepted on 2026-11-22/12-05).
`M7-gens` generations are read-only; there is no rollback execution. Do not
re-run the audit.

The authoritative route is **`docs/product-roadmap.md`** (effective 2026-11-08):
`M6.6` interaction/accessibility (closed out 2026-11-09: skip link and
1100×700 default window; environment verification gaps remain), `M7` books the
Home Manager daily experience, then
`M8` read-only Flake Foundation, `M9` Nix Doctor, `M10` Machine Profile,
`M11` Migration, `M12` Lock & Export, then the 0.2 productisation route
(`M13` activation + two-mode install, `M14` onboarding, `M15` dotfiles/XDG,
`M16` Ubuntu-native acceptance, `M19` macOS) in `docs/product-roadmap.md` §21
and `docs/product-strategy.md`.

Rules that override any local instinct:

- Do not start a milestone that the roadmap has not reached; each new domain
  (roadmap §5, B–E) needs its own design and boundary review first.
- `M8` is read-only understanding of flakes — no flake editor, no input updates,
  no migration work.
- Do not expand a closed milestone's verification scope. The closed generations
  stage is cited as `M7-gens`; the roadmap's `M7` is Home Manager experience.
- Keep the core/adapter/GUI layering and the single write path; no new
  abstraction framework in advance.
- Report what was inspected, which tests ran, and what remains unverified. Do
  not present fixture, container or Xvfb results as real-machine acceptance.

## Safety constraints
- Treat upstream clones as read-only reference material. Do not edit their files or commits.
- Do not inspect, print, copy, or modify secrets, API keys, tokens, browser profiles, or unrelated personal files.
- Do not modify the user's existing Home Manager/NixOS configuration or any system configuration.
- Do not run `home-manager switch`, `nixos-rebuild switch`, package installation/removal, privileged commands, or destructive commands.
- Do not change global Git configuration, shell configuration, Orca/StudyBridge configuration, or the user's desktop.
- Do not claim a feature is supported without locating the relevant source or tests. Separate verified facts from assumptions.
- Do not merge code merely because both projects use Rust/Tauri. Check actual module boundaries, data models, dependencies, licenses, and testability.
- Preserve existing project files. Before editing a project file, inspect its current contents and Git status.

## Repository map

| 路径 | 内容 |
|---|---|
| `crates/nhs-core/` | 业务规则：包目录、模块生成、diff、校验、应用、历史（不依赖 GUI） |
| `crates/nhs-adapter/` | Nix / Home Manager / 外部进程适配层 |
| `crates/nhs-cli/` | 命令行入口 |
| `crates/nhs-gui/` | Tauri 2 + WebKitGTK 主 GUI |
| `crates/nhs-gui-spike-*/` | 早期 iced / Tauri 原型，**不是产品路径** |
| `crates/nhs-app/` | 应用装配层 |
| `docs/` | 路线图、架构、逐里程碑验收记录 |
| `upstream/` | 上游只读参考，禁止修改 |
| `nix/`、`flake.nix` | 打包与开发环境 |

单一写入路径：GUI → app → core → adapter。不要为了让某个界面“直接改文件”而新建旁路。

## Commands

```bash
CARGO_TARGET_DIR=/var/tmp/nhs-target cargo test --workspace
CARGO_TARGET_DIR=/var/tmp/nhs-gui-target cargo test --manifest-path crates/nhs-gui/Cargo.toml
CARGO_TARGET_DIR=/var/tmp/nhs-gui-target cargo run  --manifest-path crates/nhs-gui/Cargo.toml
```

`CARGO_TARGET_DIR` 指向 `/var/tmp` 是刻意的（避免仓库内 target 膨胀），沿用即可。

E2E 隔离脚本：`scripts/test-e2e-isolation.sh`、`scripts/e2e-home-manager.sh`。
它们只在隔离环境跑，**不等于真机验收**。

## Current state (2026-12-10)

- 0.1.0 技术预览，代码实现到 `M12`；产品路线以 `docs/product-roadmap.md` 为准。
- `M8`/`M9` 为 L2（真实工具、真实配置桌面未跑）；`M10`/`M12` 为 L2 + partial L3；
  `M11` L3 DEFERRED。不要把这些写成 L4 `CLOSED` 或真机全通过。
- 产品仍**不执行** `home-manager switch`、不执行 rollback、不改系统配置；
  激活与双模式安装是 `M13` 的设计范围。
- 进行中的改动以 `git status` 为准，不要根据本文缓存判断工作区；不要 revert 进行中的内容。

## Audit checklist (completed — historical reference only)
For each upstream, inspect README, license, manifests, directory structure, CI, tests, and the relevant implementation for:
- package search/install/remove and Nix invocation;
- Home Manager module generation and imports;
- parsing and editing existing Nix files;
- diff, backup, conflict detection, and recovery;
- generation listing and rollback;
- build/apply/error handling;
- packaging and Linux runtime dependencies.

## Audit deliverables (completed — historical reference only)
`docs/upstream-audit.md`:
- verified feature matrix with source paths and test references;
- license and dependency notes;
- reusable code vs design-only reference vs rewrite recommendation;
- unresolved questions and risk ranking.

`docs/architecture.md`:
- recommended stack and component boundaries;
- configuration ownership/data model;
- package catalog and module-generation pipeline;
- safe edit/validate/apply/rollback flow;
- failure recovery and portability boundaries.

`docs/implementation-plan.md`:
- small, ordered milestones;
- objective acceptance tests for each milestone;
- explicit non-goals and safety gates.

At the end of that (completed) audit the report covered what was inspected,
which tests were run, what remained unverified, and the recommended minimal
viable version. That gate has been passed; current work follows
`docs/product-roadmap.md`.
