# Nix Home Studio

[English](README.md) | 简体中文

**给非 NixOS 用户的 Nix 环境管理器。** 在任何 Linux 发行版上使用 Nix 的软件库，
生成一份能读懂的 Home Manager 配置，审查精确 diff，并保留每次应用的记录。

状态：**0.1.0 技术预览**，仅 Linux `x86_64-linux`。它会写配置，但**尚不激活**；
激活是下一个里程碑。macOS 已规划，0.1.0 不支持。

## 为什么需要它

Ubuntu / Fedora 的官方仓库软件有限，家目录容易变乱；Nix 能同时解决可复现与软件
数量问题，但它的入口是语言、命令行和一堆约定。Nix Home Studio 补上常用场景的
图形界面：

- 不用先学 `nix search` 就能找包；
- 不用手写 Nix 就能把包加入 Home Manager 模块；
- 写入前看到 diff，并在 scratch 副本里校验；
- 只读查看 generation 与快照历史；
- 导出机器档案，用于比较与迁移规划（从档案重建机器是 M18，不在 0.1.0）。

产品面向**所有 Linux 发行版**；NixOS 系统配置不在范围内。

## 今天能做什么

| 能力 | 入口 | 状态 |
| --- | --- | --- |
| 环境发现（Nix、Home Manager、profile、布局） | GUI + `nhs discover` | 可用 |
| 精选包目录（129 个包，12 类） | GUI + `nhs search` | 可用 |
| 全量 nixpkgs 搜索快照（可选，体积大） | `nhs search --full` | 可用，仅 CLI |
| 模块生成、逐文件 diff、审查门禁 | GUI + CLI | 可用 |
| scratch 副本校验 | GUI + CLI | 可用 |
| 带快照的受控写入（不激活） | GUI + `nhs apply` | 可用；本机无可编辑 HM 配置，真实写路径未验证 |
| generation / 快照历史 | GUI | 只读 |
| Flake 视图（静态解析） | GUI | L2 验证；不做求值 |
| Nix Doctor（nixfmt/statix/deadnix；nixd/nil 仅探测） | GUI | L2 验证；需要 HM 配置根 |
| 机器档案 JSON | `nhs profile --json` | L2，部分 L3 |
| 跨机迁移比较与计划 | GUI | 只读；L3 延后 |
| 锁定 / 导出 | `nhs export --json` | 仅 stdout；restore 拒绝 |

“L2”指 fixture 与只读验证，不等于真机验收；具体缺口见英文 README 的
Verification 一节。

## 0.1.0 明确不做

- **不执行 `home-manager switch`**；`nhs apply --switch` 以退出码 3 拒绝。
  激活将在 M13 以显式、可审查的方式加入。
- **不执行回滚**；历史只读。
- **不改 NixOS 系统配置**；不提供 `sudo` / `nixos-rebuild`。
- **尚不支持 profile → 声明式的自动提升**；该事务设计见
  [`docs/adr/0001-two-mode-install.md`](docs/adr/0001-two-mode-install.md)，M13 实现。
- **没有 macOS 构建**。
- **不提供 deb / AppImage / Flatpak**；分发依赖 Nix。

## 试用

需要已启用 flakes 的 Nix、Linux `x86_64-linux` 和桌面会话：

```sh
git clone https://github.com/Vegetalian67/nix-home-studio
cd nix-home-studio
nix run .#nhs-gui
nix run .#nhs-cli -- discover --json
```

GUI 是包装过的 Nix 包，GTK/WebKitGTK 由 Nix store 提供，宿主发行版无需安装。

## 安装

0.1.0 安装到 Nix profile：

```sh
nix profile add .#nhs-gui        # 应用、桌面项与图标
nix profile add .#nhs-cli        # `nhs` 命令
# 旧版 Nix 用 `nix profile install`。
```

声明式安装目前需要手动添加 flake input：

```nix
{
  inputs.nix-home-studio.url = "github:Vegetalian67/nix-home-studio";
  # ...
  home.packages = [ inputs.nix-home-studio.packages.${pkgs.system}.nhs-gui ];
}
```

带引导的提升（写入、校验、激活成功后再移除 profile 副本）**不在 0.1.0**；
设计见 ADR 0001，失败时保留 profile 安装。

## 安全边界

- 单一写入路径：GUI → app → core → adapter；测试扫描 GUI 源码，证明它不直接
  碰文件、不直接起进程。
- Apply 需要已构建的计划、对同一 revision 的校验成功、已确认的 diff；确认时
  重新检查门禁，同一 revision 不能写两次。
- 校验总在 scratch 副本进行；失败保留副本与记录。
- 外部进程来自封闭白名单：`nix`、`home-manager`、`nixfmt`、`statix`、`deadnix`；
  无 shell，无 `nix-env`。
- Nix Doctor 的格式化修复会重读并校验哈希，再走同一编辑引擎。
- 导出不写文件：只输出到 stdout，`--restore` 拒绝。

## 验证状态

- Rust 测试：708 个（workspace 663 + GUI 45），2026-12-05。
- CI：run `47541852318`，`gates` 与 `nix flake` 通过。
- Nix 构建：`x86_64-linux`，CachyOS 主机与 Ubuntu 24.04 容器已验证。
- 原生桌面：CachyOS 已验证；**Ubuntu 桌面未验证**。
- 真实 Home Manager 写路径：本机无可编辑配置，未验证；只有 scratch 副本与 fixture。
- Nix Doctor / Flake：L2；真实工具、真实配置桌面 L3 未跑。
- 机器档案 / 导出：部分 L3；迁移 L3 延后。
- `aarch64-linux`：仅 flake 求值，未构建、未测试。

## 路线

权威路线见 [`docs/product-roadmap.md`](docs/product-roadmap.md) 与
[`docs/product-strategy.md`](docs/product-strategy.md)。下一步是 M13（激活 +
双模式安装），随后是首次运行向导、dotfiles/XDG、Ubuntu 原生验收；macOS 延后。

## 许可证

Apache-2.0（`LICENSE`）。`NOTICE` 记录来自 NixBox 的代码，以及
`nix-home-manager-gui` 仅作设计参考、未包含其代码。图标使用 Larry Ewing 的
Tux，署名见 `crates/nhs-gui/icons/README.md`。
