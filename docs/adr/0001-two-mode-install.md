# ADR 0001 — 双模式安装与声明式提升事务

Date: 2026-12-10
Status: **Proposed**（方向已确认；M13 实现前需设计评审）
Related: `docs/product-strategy.md` §4, `docs/adr/0002-activation-boundary.md`

## Context

Nix 用户有两条现实路径：

1. `nix profile add`：立即可用，不需要现有 Home Manager 配置，但不在声明式
   配置里，换机不复现，且可能与 `home.packages` 重复。
2. 写入 `home.packages`：可读、可复现、可版本控制，但需要配置根与一次激活。

非 NixOS 新手通常还没有 Home Manager 配置，直接要求声明式会把门槛抬得过高；
只做 profile 又无法兑现“可复现环境”的产品承诺。因此两种模式都必须存在，且必须
能安全地从 A 升到 B。

## Decision

产品同时提供：

- **模式 A**：通过 Nix profile 安装包；记录包名、来源、store path，供提升使用。
- **模式 B**：把包写入受管块 `home.packages = [ ... ];`，经 diff、校验、确认、
  写入，再由独立的激活步骤执行。

**提升（promotion）是一个事务**，顺序固定：

1. 读取现有受管块，生成候选模块；
2. 在 scratch 副本校验；
3. 展示 diff、将执行的激活命令、预计 generation；
4. 用户确认后写入配置（经 `EditEngine::commit`）；
5. 执行一次显式激活（见 ADR 0002）；
6. 激活成功且校验通过后，从 profile 移除同一包，确认声明式接管；
7. 任一步失败：保留 profile 包，按本次快照恢复已写入的文件，状态记为
   `promotion_failed`，不得留下“两处都装”的静默状态。

判定同一包必须同时比较 derivation/store path 与包名；同名不同来源视为不同包，
只提示、不静默覆盖。

## Alternatives considered

- **只做 profile**：实现快，但不能兑现复现承诺；否决。
- **只做声明式**：对没有 HM 配置的新手门槛过高；否决。
- **先删 profile 再写声明式**：中途失败会让用户既没有 profile 包也没有声明式
  配置；否决。
- **写入后不自动移除 profile**：留下双重安装，后续版本漂移无法解释；否决。

## Consequences

- M13 需要受管块编辑、快照、激活、profile 移除四个能力协同，不能拆成互不
  知情的按钮。
- profile 移除只能在激活成功后执行，且必须能在失败时给出可读状态。
- 测试必须覆盖：写入失败、校验失败、激活失败、profile 移除失败四条失败路径，
  以及成功路径的最终状态。
- 在 M13 完成前，README 与界面不得宣称支持“自动提升”。
