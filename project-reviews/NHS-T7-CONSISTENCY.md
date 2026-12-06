# NHS T7 — 文档一致性清理

Date: 2026-12-06
Scope: T7 本身只改状态词与交叉引用；图标/打包是同一工作区的独立任务（见“验证”）。
不改产品代码、不新增验收事实、不改变里程碑级别。
Rule source: `docs/gate-levels.md` §2–§4（L1–L4、状态词映射、报告格式）。

## 方法

对 `docs/`、`project-reviews/`、`README.md` 做以下扫描，并逐条对照对应里程碑记录：

```sh
rg -n '^Status|^状态：|^Decision:' docs/*.md project-reviews/*.md README.md
rg -n 'L[1-4]|CLOSED|ACCEPTED|DEFERRED|NOT RUN|PARTIAL' docs/*.md project-reviews/*.md
rg -n -i 'placeholder|未开始|not started|pending user approval|no implementation has begun' docs README.md
rg -n '8cd712a|8490234' docs README.md project-reviews
git diff --check
```

判定标准：状态必须带级别与日期；真实环境证据缺失必须写 `L3 NOT RUN`；
fixture/container/Xvfb 只能算 L2；历史文档若保留旧措辞，必须能从标题或状态行看出
它是历史记录。

执行：CC 直接完成（现有文档改动 <100 行，另新增本对照表；未另派 Orca worker）。

## 对照表

| 文档 | 清理前 | 清理后 | 结果 |
| --- | --- | --- | --- |
| `docs/product-roadmap.md` | 基线 `8cd712a`；CI 记录停在 2026-11-10；当前阶段 2026-12-05 | 仓库基线 `093f9d9`；CI run `47541852318`；当前阶段 2026-12-06；补充分级适用说明 | 已修 |
| `README.md` | 图标为 32×32 占位；CI 不构建 Nix | 多尺寸图标；CI Nix 构建已核实 | 已修 |
| `docs/release-notes-0.1.0.md` | 基线 `8490234`/`8cd712a`；“未跑 Nix build”；图标仍是限制；CI Nix 列在限制中 | 仓库基线 `093f9d9`；图标列为首要能力；CI Nix 证据归入验证状态 | 已修 |
| `docs/m8-flake-foundation.md` | `implemented and read-only verified` | `L2 READ-ONLY VERIFIED` + `L3 NOT RUN` | 已修 |
| `docs/m8-flake-foundation-design.md` | 状态未写 L2；结尾仍写 “production code has not started” | 状态写 L2；结尾改为历史说明并链接实现记录 | 已修 |
| `docs/m9-nix-doctor.md` | `implemented and verified with fixtures`，未写级别 | `L2 READ-ONLY VERIFIED` + `L3 NOT RUN` | 已修 |
| `docs/m9-nix-doctor-design.md` | `implemented and fixture-verified` | `L2 READ-ONLY VERIFIED (fixtures)` + `L3 NOT RUN` | 已修 |
| `docs/m10-machine-profile.md` | `M10 L2 ACCEPTED — L3 PARTIAL` | 不变（与 roadmap/验收记录一致） | 一致 |
| `docs/m11-migration.md` | `M11 L2 ACCEPTED — L3 NOT RUN (DEFERRED)` | 不变 | 一致 |
| `docs/m11-l3-prerequisites.md` | base 写分支 `m10-m12-l2-batch` | 补合并点 `8cd712a` | 已修 |
| `docs/m12-lock-export.md` | `M12 L2 ACCEPTED — L3 PARTIAL`，但 A15/scope 仍写 “no real machine / L3 NOT RUN” | 状态保持；A15 与 scope 改为 partial L3 | 已修 |
| `docs/m10-m12-l3-read-only.md` | branch/HEAD 未写合并结果 | 补 `8490234` 已合并为 `8cd712a` | 已修 |
| `project-reviews/NHS-M11-ACCEPTANCE.md` | `ACCEPTED — M11 L2 only`；L3 NOT RUN | 不变 | 一致 |
| `project-reviews/NHS-M12-ACCEPTANCE.md` | `ACCEPTED — M12 L2 only`；A15 写 L3 NOT RUN | 改为 L2 + L3 PARTIAL 附录，并保留未验证项 | 已修 |
| `docs/architecture.md` | “proposal, pending approval; no implementation has begun” | 历史 phase-0 设计提案；实现状态指向 roadmap | 已修 |
| `docs/gui-decision.md` | “draft — prototypes still outstanding” | 历史 M6.2 决策记录；Tauri 已在 `crates/nhs-gui` 实现 | 已修 |
| `docs/repo-baseline.md` | “still has no history” 无历史标记 | 标明为首次提交前的历史基线 | 已修 |
| `docs/m73-packaging-audit.md`、`docs/m73-delivery-audit.md` | 记录 2026-11-06 的 32×32 图标 | 加历史注记并指向 `crates/nhs-gui/icons/`；正文保留 | 已修（历史注记） |
| `docs/implementation-plan.md`、M6/M7 记录、`docs/m7-hm-task-cards.md` | 含 “defined, not started” 等历史阶段文字 | 状态行已声明 historical；不改写历史 | 历史，保留 |
| `docs/gate-levels.md` | 分级规则本身 | 不变 | 规则源 |
| `project-reviews/NHS-NEXT-TASKS.md` | 执行记录停在 CI run | 追加图标 + T7 执行记录 | 已修 |

## 本轮未闭环（明确不计入清理成功）

- M11 L3：`DEFERRED`，无第二台真实机器；见 `docs/m11-l3-prerequisites.md`。
- M12 L3 缺口：真实 snapshot 语料、import/restore、GUI export 未跑；见
  `docs/m12-lock-export.md`、`docs/m10-m12-l3-read-only.md`。
- M9 L3：真实 nixfmt/statix/deadnix 与真实桌面未跑；M9 仍为 L2。
- M10 L3 缺口：真实 Home Manager 版本、真实 flake 语料、桌面未验证；仍为 L3 PARTIAL。
- Ubuntu 原生桌面、屏幕阅读器语音、125%/150%/200% 缩放未验证。
- M7 真实 Home Manager 写路径未验证（本机无可编辑配置）。
- `project-reviews/NHS-M12-ACCEPTANCE.md` 的 design 引用指向仓库外
  `/home/ysz/orca/projects/project-reviews/NHS-M12-DESIGN.md`；文件存在但未入库，
  发布归档前需决定是否复制进仓库。
- `0.1.0` tag/发布未执行，需用户明确授权。

## 验证

- `git diff --check`：exit 0。
- 现有文档改动 99 行（新增 54 / 删除 45），低于 T7 卡的 <100 行；另新增本对照表。
- 本轮未改 Rust 代码，未重跑 `cargo test`；图标打包由 `nix build .#nhs-gui` 验证
  （结果见下）。
- `nix build .#nhs-gui --no-link --print-build-logs`：exit 0；日志
  `/tmp/nhs-icon-build.log`（深色初版）与 `/tmp/nhs-icon-build2.log`（经典 Tux
  白底版）。产物含 16/24/32/48/64/128/256/512 八个 hicolor 尺寸，desktop entry
  的 `Icon=nix-home-studio` 可解析。
- 文档状态行已统一为“级别 + 日期 + 证据路径/未验证项”。
