# NHS — Next Tasks（有序任务卡）

Date: 2026-12-05 · Planner: pi（规划工位）· Baseline: `HEAD = 01722d3`，M1–M9 已关闭，
工作区含未提交的 M10/M11/M12 L2 批次（46 改 + 1 删，+4664/−843；另有 16 个未跟踪文件，
其中 `docs/gate-levels.md`、`docs/m11-migration.md`、`docs/m12-lock-export.md`、
`project-reviews/` 属于本批，`.mcp.json` 与 `协作.md` 与本批无关，不得纳入提交）。

门禁依据 `docs/gate-levels.md`：L1 IMPLEMENTED / L2 READ-ONLY VERIFIED / L3 REAL-MACHINE / L4 CLOSED。
所有任务遵守 `docs/product-roadmap.md` §18 安全边界：不写用户配置，不执行
`home-manager switch` / rollback / GC，不 sudo，不提前开 §5 B–E 领域。
重活（跑门禁、写证据）派 Orca worker（OpenCode/pi/Codex）；CC 只做判断与审核；
提交/推送/真机操作需要用户授权，各卡已标注。

---

## T1（P0）M10 记账：L2 验收记录 + roadmap M10 行修正

- **Target**: M10 Machine Profile 的数据模型（`crates/nhs-core/src/profile.rs`、
  `machine_profile.rs`）与 CLI 出口（`nhs profile --json`）已在工作区实现，
  但 `docs/product-roadmap.md` §8 的 M10 行仍写“已定义，未开始”，且无任何 M10
  验收记录。M11 的 A11 已把 `nhs profile --json` 输出喂给
  `MachineProfileV1::decode` 作为 L2 证据，M10 实质已随 M11/M12 批次达到 L2。
- **Change**: 新增 `docs/m10-machine-profile.md`，按 `docs/gate-levels.md` §3
  报告格式写 M10 的 L2 验收记录：引用 M11/M12 批次中已覆盖 M10 命令的
  测试与日志（`profile_json_is_a_valid_machine_profile_and_does_not_write_fixture`、
  `nhs-m12-f-cli.log` 等，不重跑、不扩大范围），标注 **L2 ACCEPTED / L3 NOT RUN**；
  修改 `docs/product-roadmap.md` §8 的 M10 行为 L2 状态（格式与 M11/M12 行一致），
  §13 加 Status 行。
- **Constraints**: 只记账，不改 M10 代码；不得把 M11/M12 的 A 项重新写成 M10
  自己的新验证；L3 必须写“未跑”。
- **Ownership**: CC 判断 M10 边界（哪些证据算 M10 的、哪些只是被 M11 借用）→
  Orca worker 起草 `docs/m10-machine-profile.md` 与 roadmap 行 → OpenCode 只读审查 →
  CC 验收。
- **Acceptance**: `docs/m10-machine-profile.md` 存在且含命令/日志路径/日期/
  “L3 未跑”声明；roadmap §8 M10 行不再写“未开始”；§13 有 Status；不产生
  任何代码 diff。
- **Evidence level**: L2（记账卡本身不产生新级别；如实记录 M10 已达 L2）。
- **Depends on**: 无（文档卡，可与 T2 并行，但建议先于 T2 完成以便提交拆分时引用）。
- **Suggested output path**: `docs/m10-machine-profile.md` + `docs/product-roadmap.md`（§8/§13 行内修改）。
- **可直接执行**: 是（纯文档，无需用户授权）。

## T2（P0）roadmap 过期文字修正（§3 baseline、§20 当前阶段）

- **Target**: `docs/product-roadmap.md` 两处过期事实：§3 事实基线仍写
  “`75ef2c1`…已推送”（实际 HEAD=`01722d3`，M7–M9 已关闭）；§20 仍写
  “当前阶段为 `M7` (hm)”（实际 M8/M9 已关闭，M11/M12 L2 已验收，当前处于
  M10 记账与 M11/M12 的 L3 阶段）。
- **Change**: 在 §3 追加 2026-12-05 基线核对行（或更新既有行的状态列）：
  新 HEAD、M8/M9 关闭、M11/M12 L2 验收（2026-11-22）、门禁 `docs/gate-levels.md`
  生效（2026-11-19）；把 §3 标题的“事实基线（2026-11-10 核对）”标注为历史快照并
  指向新核对记录。修改 §20：把“当前阶段为 M7 (hm)”改为当前真实阶段表述
  （M7 只读收尾已于 2026-11-16 通过、M8/M9 已关闭、M10 待记账、M11/M12 L2 已验收
  待 L3）。历史文字保留，只标注状态。
- **Constraints**: 只改事实与状态，不改产品定位/边界章节（§1–§18 其余部分不动）；
  每处修改可对应到一条已存在的证据（m8/m9/m11/m12 文档），不引入新结论；
  不移动 `m6.4` 标签、不 force push。
- **Ownership**: Orca worker（pi）起草 diff → CC 核对每处与证据一致 → OpenCode 审查。
- **Acceptance**: 全文检索 roadmap，不再有“未开始”的 M10 行（与 T1 协调）、
  不再有“当前阶段为 M7”；§3 基线与 `git log` 实际一致；改动范围仅限
  `docs/product-roadmap.md` 的两节。
- **Evidence level**: 文档卡（维护 L2 记录的一致性），不涉及 L1–L4 升降。
- **Depends on**: T1（M10 行修改与 §3 核对应同批落地，避免 roadmap 被改两遍；
  若并行需约定 §8/§13 归 T1、§3/§20 归本卡）。
- **Suggested output path**: `docs/product-roadmap.md`（§3、§20 行内修改）。
- **可直接执行**: 是。

## T3（P0）未提交 L2 批次的提交准备（门禁重跑 + 提交拆分 + switch.rs 删除确认）

- **Target**: 工作区 M10/M11/M12 批次（46 改 + 1 删 + 16 未跟踪，其中
  `.mcp.json` 与 `协作.md` 排除）在 2026-11-22 验收后未提交；提交前需要
  在 `HEAD = 01722d3` 上重跑门禁确认批次可复现，并决定拆分与 `switch.rs`
  测试删除的合理性。
- **Change**:
  1. 顺序重跑（逐一、不并发，日志落 `/var/tmp/nhs-commit-*.log`）：
     workspace `cargo test`、GUI `cargo test`、双侧 clippy、`cargo fmt --check`、
     `sh scripts/test-e2e-isolation.sh`、`check-all.sh` ×2、`check-migration.js`、
     `check-i18n.js`、`nhs-core export` 纯度 grep；记录各条退出码（对照
     `docs/m11-migration.md`、`docs/m12-lock-export.md` 的命令表）。
  2. 提交拆分提案（只提案，不执行）：至少三段——
     (a) M10 profile/machine_profile + adapter profile + 相应测试；
     (b) M11 migration + `check-migration.js` + `docs/m11-migration.md` +
     NHS-M11-ACCEPTANCE + gate-levels + roadmap M11/M12/§19 行；
     (c) M12 export + `docs/m12-lock-export.md` + NHS-M12-ACCEPTANCE。
     每段自包含、可独立编译；`docs/gate-levels.md` 归 (b) 或独立第 0 段。
  3. `crates/nhs-core/tests/switch.rs` 删除确认：核对其覆盖是否已被
     `tests/safety.rs`（`switch_command`/Confirmation 源码扫描）与新批次吸收；
     `crates/nhs-core/src/switch.rs`（110 行新增）保留且仍拒绝 `--switch`。
     结论写成一小节证据（删了什么、哪条新测试接住了）。
- **Constraints**: 重跑只跑测试，不 `git commit`、不推送、不动 `m6.4` 标签；
  门禁任一条失败则停止并回报，不静默跳过；`.mcp.json`、`协作.md` 永不进入提交。
- **Ownership**: Orca worker（pi 或 Codex）执行重跑与拆分提案 → OpenCode 审查
  拆分边界与 switch.rs 删除论证 → CC 决定提交方案 → **提交/推送需用户明确授权**。
- **Acceptance**: 门禁重跑全绿且日志路径齐全；提交拆分提案（每段文件清单 +
  顺序 + commit message 草稿）；switch.rs 删除有“覆盖转移”证据；无门禁项失败
  或被跳过。
- **Evidence level**: L2（重跑产出可复现的 L2 证据；提交本身不改变级别）。
- **Depends on**: T1、T2（M10 记录与 roadmap 修正必须先入工作区，才能进提交段）。
- **可直接执行**: 重跑与提案可直接执行；**commit/push 需要用户授权**。

## T4（P1）M10/M12 本机真实 L3 只读验收

- **Target**: M10/M12 记录中 L3 NOT RUN 的第一半：在开发机（CachyOS，真实
  Nix 2.35.4、真实 HOME；Home Manager 仅有 profile generation、PATH 上无
  `home-manager` 二进制；本机无 flake 根、无 snapshot 历史）上用真实工具跑
  `nhs profile --json` 与 `nhs export --json`，按事实分项形成 L3 只读证据。
- **Change**: 新增 `docs/m10m12-l3-read-only.md`：环境说明（Nix 版本、HM 版本、
  真实 HOME 布局，不打印配置内容/密钥）、逐条命令 + 退出码 + 输出摘要 +
  日期；`nhs profile --json` 输出过 `MachineProfileV1::decode`；`nhs export --json`
  输出做 digest 自校验与脱敏清单核对（确认 excluded/cleared 报告存在）；
  真实 flake/lock 语料（如本机存在 flake HOME；不存在则明确写“本机无真实 flake
  根，profile 的 flake 维度为 Indeterminate/未求值”，不算失败）。更新
  M10/M12 记录的 “Real-machine status” 一节指向该文档（不改 L2 结论，只补 L3；
  M11 的 L3 归 T5，本卡不碰）。
- **Constraints**: 全程只读：只 `nix` 信息类/只读命令与 `nhs` 只读子命令；
  不写用户配置、不 `switch`/rollback/GC；输出摘要必须脱敏（无密钥、无
  absolute 用户路径全量）；真实桌面项（Tauri 窗口）若本会话无法启动，
  写“未验证”，不得用 Xvfb/fixture 充抵。
- **Ownership**: Orca worker（pi）跑证据 → OpenCode 只读审查脱敏与命令表 →
  CC 判定 L3 达成范围（profile / export / flake 语料分记）→
  **在真实用户 HOME 上运行命令需用户明确授权**。
- **Acceptance**: `docs/m10m12-l3-read-only.md` 按 `docs/gate-levels.md` §3 全字段；
  至少 3 条命令带真实退出码与日期；脱敏检查通过；M10 的 L3 只读验收结论单独成句
  （不得并入 M11/M12 的结论）。
- **Evidence level**: L3（real-machine，只读子集；L4 仍需第二台机器与真实桌面）。
- **Depends on**: T3（批次先落地为已知状态，避免在半提交工作区上跑 L3）。
- **可直接执行**: 流程可准备；**在本机真实 HOME 上执行需用户授权**。

## T5（P1）M11 L3 前置条件、阻塞记录与第二台机器验收清单

- **Target**: M11 的 L3 按 `docs/m11-migration.md` “Explicitly not verified” 需要
  真实第二台机器。现在没有第二台机器。本卡把它写成前置清单与阻塞记录，
  让 L3 随时可启动，且账本不会误写“已完成真机验收”。
- **Change**: 在 `docs/m11-migration.md` 追加 “L3 prerequisites” 一节（或在
  `docs/m11-m12-l3-checklist.md` 新建，二选一，建议新建独立清单文档避免膨胀
  验收记录）：① 第二台机器要求（Nix ≥ 版本、HM 安装方式、不同架构/发行版
  的价值说明）；② 语料要求（两边真实 HOME、真实 flake/lock）；③ 只读操作序列
  （在 B 机 `nhs profile --json` → 导入 A 机比较 → 真实桌面迁移页，全只读）；
  ④ 当前阻塞：无第二台机器（写 DEFERRED，不是 INVALID/UNKNOWN）；⑤ 授权要求：
  在真实用户 HOME 执行需授权。操作序列里的“导入”指 A 机 GUI 迁移页用
  `migration_source` / `migration_target` 选入两边 profile JSON——没有
  `nhs migrate` CLI，不得写成 CLI 导入比较。同步在 roadmap §14 的 M11 Status 下补一句
  “L3 阻塞：待第二台机器，见 <清单路径>”。
- **Constraints**: 不发明第二台机器上“已跑过”的证据；不写任何执行类操作
  （M11 本身无 Apply/execute）；阻塞状态词只用 `docs/gate-levels.md` §4 允许的词。
- **Ownership**: Orca worker 起草清单 → CC 确认阻塞表述 → OpenCode 审查。
- **Acceptance**: 清单存在且 5 项齐全；roadmap M11 行可定位到清单；全文检索
  不存在“M11 真机已验收”类表述；阻塞项标 DEFERRED。
- **Evidence level**: 不产生新证据级别；为 L3 建立可复述的前置（L3 仍 NOT RUN）。
- **Depends on**: T4（L3 只读先在本机把 profile/export 侧跑掉，清单里剩余部分
  才收敛为“仅第二台机器”一项）。
- **可直接执行**: 是（纯文档）；后续真机 L3 需用户授权 + 第二台机器到位。

## T6（P2）发布/打包产品化剩余项（0.1.0 release notes 刷新 + 打包审计遗留）

- **Target**: `docs/release-notes-0.1.0.md` 基线停在 `6f0e5c0`/远端 `f977b5a`，
  未覆盖 M8/M9/M10/M11/M12；`docs/m73-packaging-audit.md` 的遗留项（32×32 占位
  图标、flake meta/`nixfmt-rfc-style` P3 警告、CI 不构建 Nix flake outputs、
  Ubuntu 原生桌面未验证）在 0.1.0 发布前需要逐项定状态。
- **Change**: 刷新 release notes：新基线 commit（以 T3 提交后的 HEAD 为准）、
  新增能力摘要（Flake 只读页、Doctor、profile/export、迁移页）、安全边界段
  核对仍成立、验证状态段替换为 M7.4.2 之后的新证据链；建一张遗留项表
  （图标、P3 flake 警告、CI 缺口、Ubuntu 原生桌面），每项给
  “修复 / DEFERRED / 0.1.0 接受为已知限制”的处置建议。
- **Constraints**: 只做文档刷新与遗留项处置建议，不改 flake 构建、不补 CI、
  不做图标设计（那是独立设计任务）；发布/push/tag 一律需用户授权；
  不把 L2 证据写成 L3（沿用 release notes 既有的 support matrix 措辞）。
- **Ownership**: CC 定遗留项处置 → Orca worker 写文档 → OpenCode 审查。
  **0.1.0 发布（tag/push/构建产物分发）需用户明确授权**，本卡不含发布动作。
- **Acceptance**: release notes 基线 = 当前提交后 HEAD；遗留项表 4 项各有处置
  结论；Known limitations 与门禁证据一致（无“真机可用”越级表述）。
- **Evidence level**: 文档卡（L2 记录一致性）。
- **Depends on**: T3（提交后 HEAD 才确定）。
- **可直接执行**: 文档刷新可直接执行；发布动作不可（需授权）。

## T7（P2）文档一致性清理（路线图 / 验收记录 / 账本）

- **Target**: 收尾一致性：`docs/` 各验收文档、`project-reviews/NHS-M*-ACCEPTANCE.md`、
  roadmap §8/§14/§15/§19 之间的交叉引用与状态词统一；检查 `docs/m9-nix-doctor.md`
  的 L2/L3 表述是否已按 `docs/gate-levels.md` 回填。
- **Change**: 生成一份对照表（文档 × 状态词 × 交叉引用路径 × 是否过期），
  对过期项出最小修改 diff；重点：(a) 所有 “已验收/通过” 字样必须带
  级别与日期（L2 2026-11-22 等）；(b) M9 关闭表述符合 gate-levels §4
  （“M9 已关闭”不等于 L3，需写清 M9 的 L3 缺口：真实 nixfmt/statix/deadnix
  未跑——与 M11/M12 的 L3 缺口并列，不合并表述）；(c) 账本状态词只用
  `IMPLEMENTED_UNVERIFIED / VERIFIED_FIXED / CLOSED / DEFERRED / INVALID / UNKNOWN`。
- **Constraints**: 只改状态词与交叉引用，不新增事实、不改代码；
  不扩大已验收里程碑的验证范围；改动量控制在 <100 行。
- **Ownership**: Orca worker（pi）跑对照扫描 → CC 审核 → OpenCode 抽审。
- **Acceptance**: 对照表产出路径；过期项清零或明确标注 DEFERRED；
  全文无 “pass/已验证” 无命令与退出码的裸表述（gate-levels §3 反例检查）。
- **Evidence level**: 文档一致性（不产生新级别）。
- **Depends on**: T1–T5 全部落地后执行（避免边修边过期）。
- **可直接执行**: 是。

---

## 执行顺序与授权汇总

| 顺序 | 卡 | 可直接执行? | 需用户授权点 |
| --- | --- | --- | --- |
| 1 | T1 M10 记账 | 是 | 无 |
| 2 | T2 roadmap 修正 | 是 | 无 |
| 3 | T3 提交准备 | 门禁重跑/提案是 | **commit/push** |
| 4 | T4 M10/M12 L3 只读 | 准备是 | **真实 HOME 上运行命令** |
| 5 | T5 M11 L3 前置 | 是 | 后续第二台机器 L3 |
| 6 | T6 发布/打包剩余 | 文档是 | **0.1.0 tag/push/发布** |
| 7 | T7 一致性清理 | 是 | 无 |

需要用户决策的点（规划层面，非执行层面）：
1. M10 是否单独记 L2 验收卡（T1），还是并入 M11/M12 的 L3 清单统一处理？
   本规划按“单独记账”出卡。
2. 提交拆分粒度：三段（T3 方案）还是一段整批？
3. 第二台机器（T5）何时提供、用什么发行版/架构——影响 M11 L3 与
   跨发行版基线（roadmap §16）的验收顺序。

---

## CC review（2026-12-05，第一步审核）

### 门禁重跑

在 `HEAD = 01722d3` + 当前工作区上，按验收记录的顺序逐一重跑，10/10 退出码 0：

| 检查 | 结果 | 日志 |
| --- | --- | --- |
| workspace `cargo test` | 663 passed / 0 failed（36 suites） | `/var/tmp/nhs-review-20261205/01-workspace-test.log` |
| GUI `cargo test` | 45 passed / 0 failed（8 suites） | `/var/tmp/nhs-review-20261205/02-gui-test.log` |
| workspace / GUI clippy | 均 exit 0 | `03-*.log`、`04-*.log` |
| fmt（两个清单） | 均 exit 0 | `05-*.log`、`06-*.log` |
| 隔离 E2E | 55 passed / 0 failed / 1 skipped | `07-e2e.log` |
| `check-all.sh` | all checks passed | `08-check-all.log` |
| migration / i18n DOM | 九维、digest 门禁、436 keys | `09-*.log`、`10-*.log` |

结论：2026-11-22 的 L2 证据在当前工作区可复现，批次具备提交条件。

### 代码审核结论

- 新增 core 模块（`profile.rs`、`machine_profile.rs`、`migration.rs`、`export.rs`）
  无 `fs/process/env/SystemTime/Network`，I/O 只在 adapter/CLI；adapter 探测有
  2 s 超时、64 KiB 上限与 cancel token；`load_profile` 上限 4 MiB 且只读。
- 导出解码为严格 wire（`deny_unknown_fields` + 版本 + digest 重算）；脱敏清除
  user、flake URL/raw、snapshot 错误，无法清除的敏感串直接拒绝；`--restore`
  以 exit 3 拒绝；migration plan 的 digest 绑定双方 profile digest 与 steps，
  decline 后重算；无执行路径。
- `crates/nhs-core/tests/switch.rs` 删除是**有意收紧**：`switch_command` /
  `Confirmation` 改为 `pub(crate)`，原 4 个测试已迁移为 `crates/nhs-core/src/switch.rs`
  的 `#[cfg(test)] mod tests`（165–199 行）；`tests/safety.rs` 另有源码扫描确认
  这些 API 不再导出。不是覆盖丢失。
- 非阻断观察：`SnapshotStore::list_all/load` 没有单文件大小上限（仅本地状态目录）；
  `nhs profile --json` 会带真实用户名与路径，T4 的证据文档不得粘贴原始输出，
  只能给脱敏摘要。
- 未发现需要阻止提交的正确性或安全问题。

### 对 pi 任务卡的审核

计划整体可用，已直接修正三处：

1. T4 原先写“更新 M11/M12 记录”，但 M11 L3 需要第二台机器，T4 无法满足；
   已改为只更新 M10/M12，M11 归 T5。
2. T4 原先假设本机有真实 flake/lock 语料；实际只有 Nix 2.35.4、HM profile
   generation（PATH 无 `home-manager`）、无 flake 根、无 snapshot 历史。已改为
   按事实分项记录，不得把缺失项写成 L3 通过。
3. T5 的“导入 A 机比较”已注明是 GUI 迁移页的 `migration_source` /
   `migration_target` 路径选择，不存在 `nhs migrate` CLI。

保留意见：T3 的“三段提交、每段可独立编译”大概率做不到——`Cargo.lock`、
`lib.rs`、`app/lib.rs`、`bridge.rs`、i18n 与 roadmap 是跨里程碑共享文件，且
M11 依赖 M10 代码。建议改为 **两段（M10+M11 基础 / M12）或单批提交**，由用户决定。

### 待用户决策

- 提交拆分粒度：单批 / 两段 / 三段（T3）。
- 是否授权在本机真实 HOME 上跑 T4 的只读命令（`nhs profile --json`、
  `nhs export --json`）；不授权则 T4 保持未执行。
- M10 是否按 T1 单独记 L2（当前计划如此）。
- 第二台机器何时可用，决定 M11 L3 时间表。

## 执行记录（2026-12-05）

- T1/T2 完成：新增 `docs/m10-machine-profile.md`，修正 roadmap §3/§8/§13/§20 的 M10 与基线表述。
- T3 完成：门禁 10/10 退出码 0；按推荐单批提交为 `8490234`，已合并推送为 `master`/`origin/master` `8cd712a`；
  `switch.rs` 删除为有意收紧，4 个测试已迁入 `crates/nhs-core/src/switch.rs` 的单元测试。
- T4 部分完成：新增 `docs/m10-m12-l3-read-only.md`；M10/M12 的真实只读 L3 子集通过
  （`nhs profile --json`、`nhs export --json`），M11 L3 仍 NOT RUN。
- T5–T7 未开始。
- T5 完成（2026-12-05）：新增 `docs/m11-l3-prerequisites.md`，M11 L3 标 DEFERRED（无第二台机器），roadmap §14/§8 已链接。
- T6 完成（2026-12-05）：刷新 `docs/release-notes-0.1.0.md` 到批次基线 `8490234`，补 M8–M12 能力、L2/L3 缺口与打包遗留项；未跑 Nix build/CI，未发布。
- T7 部分完成（2026-12-05）：统一 M11 记录的 L3 状态词为 NOT RUN / DEFERRED 并链接前置清单；未做全量账本对照。
- M11 L3 候选机评估（2026-12-05）：iPad Pro 2022 + Henge macOS/nix-darwin 不满足当前 M11 L3（Linux HM 模型、GUI 仅 x86_64-linux、无 `nhs migrate` CLI），记为 not applicable；见 `docs/m11-l3-prerequisites.md`。
- CI Nix 构建（2026-12-06）：`.github/workflows/ci.yml` 新增 `nix` job（安装 Nix → 构建 `nhs-cli`/`nhs-gui` → `nix flake check`）；run `47541852318` 通过（nix 4m57s，gates 2m25s）。release notes 的旧限制已更新。
- 图标 + T7（2026-12-06）：多尺寸雪花+企鹅图标接入 Nix/Tauri（`nix build .#nhs-gui` exit 0，8 个 hicolor 尺寸）；对照表 `project-reviews/NHS-T7-CONSISTENCY.md`，状态词/基线/CI/图标一致性已清理，未改代码。
- 公开描述审计（2026-12-10）：重写 README（EN/zh-CN），修 release notes 的
  nixd/nil 措辞、roadmap M8/M9 状态词与 M9 桌面措辞、gate-levels 的 L2/L4
  冲突，统一 flake/desktop/AGENTS 定位；新增 `docs/product-strategy.md`、
  roadmap §21（M13–M21）与两份 ADR；更新 GitHub About/topics。证据见
  `project-reviews/NHS-AUDIT-2026-12-10.md`；未改代码、未推送、未打 tag。
