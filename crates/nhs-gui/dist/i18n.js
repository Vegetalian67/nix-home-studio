// Every visible string, in one table. Adding a language means adding one object
// and nothing else. Engine-produced text (the `switch` refusal, discovery errors)
// is shown verbatim in both languages and is not translated here.

const I18N = {
  en: {
    app_title: "Nix Home Studio",
    language: "中文",
    language_label: "Switch to Chinese",
    skip_to_content: "Skip to content",

    nav_label: "Steps",
    nav_discover: "Discover",
    nav_catalog: "Packages",
    nav_plan: "Plan & diff",
    nav_validation: "Validate",
    nav_confirm: "Confirm",
    nav_log: "Build log",
    nav_history: "History",
    nav_locked: "Not implemented by the backend",
    nav_not_rendered: "This screen arrives in a later stage",

    catalog_heading: "Packages",
    search_placeholder: "Search the curated catalogue",
    search: "Search",
    search_hint: "Type a word and press Enter. This tier is offline.",
    no_matches: "No packages match.",
    catalog_page: "Page {page} of {pages} · {total} result(s)",
    catalog_prev: "Previous",
    catalog_next: "Next",
    uncategorised: "uncategorised",
    licence_unknown: "unknown",
    licence: "licence",
    changes_count: "{a} added · {r} removed",
    build_plan: "Build plan · {n} package(s) after",
    no_selection: "Add or remove at least one package to build a plan.",
    inventory_heading: "Managed by NHS",
    inventory_count: "{n} package(s) managed by NHS",
    inventory_absent: "No NHS-managed packages yet.",
    inventory_empty: "NHS manages an empty package list.",
    inventory_remove_note:
      "Removing changes only the NHS-managed Home Manager block. It never uninstalls a system package.",
    inventory_invalid_title: "The NHS-managed package block cannot be read",
    inventory_invalid_desc:
      "The file was not modified. Repair it outside Nix Home Studio, then re-check.",
    inventory_recheck: "Re-check",
    inventory_unavailable_hint: "Re-check the managed packages before adding or removing.",
    package_action: "action",
    package_add: "Add",
    package_undo_add: "Undo add",
    package_remove: "Remove",
    package_removed: "Removed",
    package_restore: "Restore",
    package_managed: "Managed",
    notices_heading: "Package conflicts",
    notice_already_managed:
      "{attr} is already managed by NHS. Use Remove in the managed list.",
    notice_already_added: "{attr} is already in this plan.",
    notice_same_name:
      "{attr} has the same display name as managed package {related}; they are different packages.",
    notice_not_managed: "{attr} is not in the NHS-managed block; nothing was removed.",
    package_locked: "Package editing is unavailable until the managed block is readable.",
    package_locked_short: "unavailable",
    desired_count: "{n} package(s) after this plan",
    validation_heading: "Validation",
    validation_running: "Validating in a scratch copy…",
    validation_command: "Command",
    validation_success:
      "The build succeeds in the scratch copy. Nothing was written to your configuration.",
    validation_failed_title: "The build failed",
    validation_why: "What this means",
    validation_hint: "What to do",
    validation_location: "Location",
    validation_scratch: "Kept for inspection",
    validation_next_step: "Open {location} in your configuration, fix the problem, then validate again.",
    validation_next_step_copy:
      "The reported location is in the validation copy: {location}. Do not edit the copy; fix the corresponding file in your configuration, then validate again.",
    validation_next_step_outside:
      "The reported location is not in your configuration: {location}. Check the validation copy or the build output, then fix the corresponding file.",
    validation_log: "Build output",
    validation_log_tail: "Showing the last {shown} of {total} lines.",
    validation_next: "Next: review and apply.",
    readiness_already_applied: "This exact plan has already been applied.",

    confirm_heading: "Confirm",
    confirm_warning:
      "This writes the files listed below to your configuration. It does not activate them. Files are replaced atomically and a backup is kept, but the change is real.",
    files_changed: "Files to write",
    apply_build_only: "Apply (build only)",
    cancel_apply: "Cancel",

    log_heading: "Build log",
    log_empty: "(no output yet)",
    applied_snapshot: "Applied snapshot {snapshot} ({n} files). Nothing was activated.",
    apply_failed: "Applying failed",
    history_button: "History",

    history_heading: "History",
    history_read_only: "Rolling back is not available in this version. These lists are read-only.",
    history_generations: "Home Manager generations",
    history_generations_count: "Home Manager generations ({n})",
    history_snapshots_count: "Edit snapshots from this application ({n})",
    history_col_current: "current",
    history_current_yes: "current",
    history_current_no: "—",
    history_snapshots: "Edit snapshots from this application",
    history_no_generations: "No generations were found for this layout.",
    history_cross_check_agree:
      "home-manager generations agrees: ids {ids}; current {current}.",
    history_cross_check_unavailable:
      "home-manager generations unavailable: {reason}.",
    history_cross_check_unknown: "no detail",
    history_no_snapshots: "Nothing has been applied from here yet.",
    history_col_id: "id",
    history_col_link: "link",
    history_col_target: "target",
    history_col_outcome: "outcome",
    history_col_files: "files",
    not_validated: "Not validated yet.",
    empty_log: "(no output yet)",

    diagnosis_interrupted: "Interrupted",
    diagnosis_interrupted_hint: "Nothing was applied. Run the build again when you are ready.",
    diagnosis_unfree_package: "Unfree package",
    diagnosis_unfree_package_hint: "Allow it explicitly, or choose a free alternative.",
    diagnosis_hash_mismatch: "Hash mismatch",
    diagnosis_hash_mismatch_hint: "The content does not match its recorded hash. Do not trust this build until it is corrected.",
    diagnosis_undefined_option: "Unknown option",
    diagnosis_undefined_option_hint: "The installed Home Manager does not know this option; remove or rename it.",
    diagnosis_missing_attribute: "Missing attribute",
    diagnosis_missing_attribute_hint: "The configuration refers to a package or option that does not exist.",
    diagnosis_undefined_variable: "Undefined variable",
    diagnosis_undefined_variable_hint: "A name is used before it is defined; check the imports and the spelling.",
    diagnosis_syntax_error: "Syntax error",
    diagnosis_syntax_error_hint: "Fix the Nix syntax at the reported location.",
    diagnosis_missing_file: "Missing file",
    diagnosis_missing_file_hint: "A path the configuration refers to does not exist; create it or correct the path.",
    diagnosis_network: "Network problem",
    diagnosis_network_hint: "The build needed the network and could not reach it; check the connection and retry.",
    diagnosis_permission_denied: "Permission denied",
    diagnosis_permission_denied_hint: "A file or directory refused the operation; check its owner and permissions.",
    diagnosis_disk_full: "Disk full",
    diagnosis_disk_full_hint: "Free space on the filesystem, then run the build again.",
    diagnosis_builder_failed: "Build failed",
    diagnosis_builder_failed_hint: "A package's build script failed; the detail below comes from the builder.",
    diagnosis_evaluation: "Evaluation failed",
    diagnosis_evaluation_hint: "Nix could not evaluate the configuration; the detail below is the first error.",
    diagnosis_unknown: "Build failed",
    diagnosis_unknown_hint: "The build failed for a reason this version does not recognise; the detail below is the raw output.",
    plan_heading: "Plan and diff",
    plan_backup_note:
      "A backup of the pre-apply bytes is kept outside your configuration tree. It restores file contents, not a Home Manager generation; rollback is still unavailable.",
    no_plan: "No plan yet — choose packages first.",
    plan_pending: "Building the plan…",
    plan_failed_title: "The plan could not be built",
    plan_failed_desc: "Nothing was written. Fix the cause above first.",
    plan_error_inventory_invalid:
      "The NHS-managed package block cannot be read. Repair it outside Nix Home Studio, then re-check.",
    plan_error_inventory_changed:
      "The managed block changed outside this application, so a package you removed is no longer listed. Re-check before planning again.",
    plan_error_plan_failed: "The plan was refused; nothing was written.",
    note: "note",
    reviewed: "I have read this diff",
    validate: "Validate in a scratch copy",
    show_diff: "Show the diff ({n} lines)",
    folded_note: "{n} lines in total.",
    discover_heading: "Discover",
    discover_lede:
      "This reads your Home Manager configuration. It does not change anything.",
    layout: "Layout",
    editable: "Editable",
    editable_yes: "yes",
    editable_no: "no (read-only)",
    root: "Configuration root",
    main_file: "Main file",
    generations: "Generations",
    current_generation: "Generation (resolved or inferred)",
    current_generation_link: "Generation link",
    generation_resolution_note:
      "The generation is resolved from the home-manager profile link. If that link is missing or cannot be matched, the highest generation id is shown and is inferred, not confirmed.",
    none: "—",
    loading: "Loading…",
    nothing_found: "Nothing was detected on this machine.",
    detect: "Detect",
    refresh: "Refresh",
    retrying: "Retrying…",

    kind_classic_home: "classic Home Manager layout",
    kind_flake_home: "Home Manager flake",
    kind_flake_nixos: "NixOS flake",
    kind_profile_only: "no Home Manager configuration",
    kind_unknown: "unrecognised layout",
    explain_classic_home:
      "A home.nix was found without a flake. This is the classic layout: NHS can edit it after the usual diff and validation steps.",
    explain_flake_home:
      "Home Manager is defined in a flake. NHS edits the configuration the flake references; reading flake inputs and outputs is the next stage (M8).",
    flake_assessment_heading: "Flake Home Manager assessment (read-only)",
    flake_attr: "homeConfigurations attribute: {attr}",
    flake_references_home_nix: "flake.nix references home.nix: {value}",
    flake_yes: "yes",
    flake_no: "no",
    flake_unknown: "unknown",
    flake_m8_boundary:
      "Inputs and outputs are not parsed here; that belongs to M8 Flake Foundation. No flake metadata is evaluated and no flake file is written.",
    explain_flake_nixos:
      "This is a system NixOS flake. NHS only reads it here; system configuration is outside this application's scope.",
    explain_profile_only:
      "No Home Manager configuration file was found. Only the installed generations are visible; create home.nix or flake.nix to start a configuration.",
    explain_unknown:
      "NHS refused to guess between the paths tried below. Nothing is editable until the layout is unambiguous.",

    read_only_title: "Read-only layout",
    notice_profile_only:
      "No editable Home Manager configuration (home.nix or flake.nix) was found for this user. Installed generations are still visible in History; create a configuration file to edit packages.",
    notice_flake_nixos:
      "This looks like a NixOS system configuration. NixOS integration is read-only in this version.",
    notice_unknown:
      "The configuration layout could not be classified, so editing is disabled to stay safe.",

    switch_disabled:
      "Activating the configuration (switch) is not available in this version. This build only reads the layout and, later, writes files.",

    action_discover: "Discovery",
    action_validation: "Validation",
    action_search: "Search",
    action_plan: "Plan building",
    action_review: "Diff review",
    action_validate: "Validation",
    action_confirm: "Confirmation",
    action_apply: "Applying",
    action_cancel_confirmation: "Cancelling",
    action_history: "History",
    action_unknown: "This action",
    action_step: "Navigation",

    error_bad_event: "The interface sent something the application does not understand.",
    error_bad_event_hint: "This is a bug in the interface, not something you did.",
    error_not_available: "This action is not available in this build.",
    error_not_available_hint:
      "This milestone only reads the Home Manager layout. Catalog, plan and apply come next.",
    error_cancel_unavailable: "Cancel is not available in this build.",
    error_cancel_unavailable_hint: "Nothing was running, so nothing was cancelled.",
    error_internal: "The application hit an internal error.",
    error_internal_hint: "Restart the application. If it happens again, report the details below.",
    error_refused: "The application refused this action.",
    error_refused_hint: "The reason is shown with the action it belongs to.",
    error_busy: "A background job is still running.",
    error_busy_hint: "Wait for it to finish, or cancel it first.",
    error_state_version: "The interface and the application disagree about the state format.",
    error_state_version_hint: "Update both together; nothing was changed.",
    error_unknown: "Something went wrong.",
    error_unknown_hint: "Nothing was changed. Report the details below.",
    error_detail: "Details:",

    activation_title: "Activation",
    discovery_failed_title: "Detection failed",
    discovery_failed_desc: "The configuration could not be read. Nothing was changed.",
    error_title: "Something went wrong",
    error_code: "Code",
    error_hint: "What to do",
    retry: "Retry",

    step_discover: "discover",
    step_catalog: "catalog",
    step_plan: "plan",
    step_validation: "validation",
    step_confirm: "confirm",
    step_log: "build log",
    step_history: "history",

    readiness_empty_selection: "Select at least one package first.",
    readiness_no_plan: "Build a plan first.",
    readiness_plan_not_ready: "The plan is not ready yet.",
    readiness_not_validated: "Validate the plan before applying it.",
    readiness_validation_failed: "Validation failed; fix the reported problem first.",
    readiness_diff_not_reviewed: "Read the diff and mark it as reviewed.",
    readiness_not_confirmed: "Confirm the change before applying it.",
    readiness_layout_not_editable: "This configuration is read-only here.",
    readiness_inventory_invalid:
      "The NHS-managed package block cannot be read; repair it and re-check.",
    readiness_inventory_pending: "The package inventory is still being read.",
    readiness_inventory_changed:
      "The managed block changed; re-check before planning again.",
    footer: "step: {step} · packages: {selected} · {mode}",
    busy_running: "running {kind}…",
    cancel_running: "Cancel",
    cancelled_notice: "The job was cancelled. Nothing was written.",
    footer_read_only: "read-only",
    footer_ready: "ready to apply",
  },

  zh: {
    app_title: "Nix 家庭工作室",
    language: "EN",
    language_label: "切换到英文",
    skip_to_content: "跳到主要内容",

    nav_label: "步骤",
    nav_discover: "发现",
    nav_catalog: "软件包",
    nav_plan: "计划与差异",
    nav_validation: "校验",
    nav_confirm: "确认",
    nav_log: "构建日志",
    nav_history: "历史",
    nav_locked: "后端尚未实现",
    nav_not_rendered: "该界面在后续阶段提供",

    catalog_heading: "软件包",
    search_placeholder: "在精选目录中搜索",
    search: "搜索",
    search_hint: "输入关键词后回车。此层完全离线。",
    no_matches: "没有匹配的软件包。",
    catalog_page: "第 {page} / {pages} 页 · 共 {total} 个结果",
    catalog_prev: "上一页",
    catalog_next: "下一页",
    uncategorised: "未分类",
    licence_unknown: "未知",
    licence: "许可",
    changes_count: "添加 {a} 个 · 移除 {r} 个",
    build_plan: "生成计划 · 完成后 {n} 个软件包",
    no_selection: "请先添加或移除至少一个软件包，才能生成计划。",
    inventory_heading: "NHS 管理的软件包",
    inventory_count: "NHS 管理 {n} 个软件包",
    inventory_absent: "还没有由 NHS 管理的软件包。",
    inventory_empty: "NHS 管理的软件包列表为空。",
    inventory_remove_note: "移除只修改 NHS 管理的 Home Manager 软件包块，不会卸载任何系统软件。",
    inventory_invalid_title: "无法读取 NHS 管理的软件包块",
    inventory_invalid_desc: "文件未被修改。请在 Nix Home Studio 之外修复该文件，然后重新检查。",
    inventory_recheck: "重新检查",
    inventory_unavailable_hint: "在添加或移除软件包之前，请重新检查 NHS 管理的软件包。",
    package_action: "操作",
    package_add: "添加",
    package_undo_add: "撤销添加",
    package_remove: "移除",
    package_removed: "已移除",
    package_restore: "恢复",
    package_managed: "已管理",
    notices_heading: "软件包冲突",
    notice_already_managed: "{attr} 已由 NHS 管理。如需移除，请使用管理列表中的“移除”。",
    notice_already_added: "{attr} 已在本次计划中。",
    notice_same_name:
      "{attr} 与已管理软件包 {related} 的显示名称相同，但它们是不同的软件包。",
    notice_not_managed: "{attr} 不在 NHS 管理的软件包块中，未移除任何内容。",
    package_locked: "在 NHS 管理的软件包块可读之前，无法添加或移除软件包。",
    package_locked_short: "不可用",
    desired_count: "本次计划后共 {n} 个软件包",
    validation_heading: "校验",
    validation_running: "正在临时副本中校验……",
    validation_command: "命令",
    validation_success: "在临时副本中构建成功。没有改动你的配置。",
    validation_failed_title: "构建失败",
    validation_why: "这意味着",
    validation_hint: "该怎么办",
    validation_location: "位置",
    validation_scratch: "保留的副本",
    validation_next_step: "打开配置中的 {location}，修正问题，然后重新校验。",
    validation_next_step_copy:
      "报告的位置在临时校验副本中：{location}。不要修改副本；请修正真实配置中的对应文件，然后重新校验。",
    validation_next_step_outside:
      "报告的位置不在你的配置中：{location}。请查看临时副本或构建输出，然后修正对应文件。",
    validation_log: "构建输出",
    validation_log_tail: "显示最后 {shown} 行，共 {total} 行。",
    validation_next: "下一步：审查并应用。",
    readiness_already_applied: "这份计划已经应用过了。",

    confirm_heading: "确认",
    confirm_warning:
      "这一步会把下面列出的文件写入你的配置，但不会激活它们。文件是原子替换的，并保留备份，但改动是真实的。",
    files_changed: "将写入的文件",
    apply_build_only: "应用（仅构建）",
    cancel_apply: "取消",

    log_heading: "构建日志",
    log_empty: "（暂无输出）",
    applied_snapshot: "已应用快照 {snapshot}（{n} 个文件）。未执行任何激活。",
    apply_failed: "应用失败",
    history_button: "历史",

    history_heading: "历史",
    history_read_only: "此版本不支持回滚，这些列表仅作只读展示。",
    history_generations: "Home Manager 代数",
    history_generations_count: "Home Manager 代数（{n}）",
    history_snapshots_count: "本应用的编辑快照（{n}）",
    history_col_current: "当前",
    history_current_yes: "当前",
    history_current_no: "—",
    history_snapshots: "本应用的编辑快照",
    history_no_generations: "此布局下没有找到代数。",
    history_cross_check_agree:
      "home-manager generations 一致：id {ids}；当前 {current}。",
    history_cross_check_unavailable:
      "home-manager generations 不可用：{reason}。",
    history_cross_check_unknown: "无详情",
    history_no_snapshots: "尚未从这里应用过任何改动。",
    history_col_id: "编号",
    history_col_link: "链接",
    history_col_target: "目标",
    history_col_outcome: "结果",
    history_col_files: "文件数",
    not_validated: "尚未校验。",
    empty_log: "（暂无输出）",

    diagnosis_interrupted: "已中断",
    diagnosis_interrupted_hint: "没有写入任何东西。准备好后可以重新构建。",
    diagnosis_unfree_package: "非自由软件包",
    diagnosis_unfree_package_hint: "需要显式允许该许可，或改用自由许可的替代品。",
    diagnosis_hash_mismatch: "哈希不匹配",
    diagnosis_hash_mismatch_hint: "内容与记录的哈希不一致。修正之前不要信任这次构建。",
    diagnosis_undefined_option: "未知选项",
    diagnosis_undefined_option_hint: "已安装的 Home Manager 不认识这个选项，请删除或改名。",
    diagnosis_missing_attribute: "属性不存在",
    diagnosis_missing_attribute_hint: "配置引用的软件包或选项不存在。",
    diagnosis_undefined_variable: "变量未定义",
    diagnosis_undefined_variable_hint: "变量在定义前被使用，请检查导入与拼写。",
    diagnosis_syntax_error: "语法错误",
    diagnosis_syntax_error_hint: "请修正报告位置处的 Nix 语法。",
    diagnosis_missing_file: "文件不存在",
    diagnosis_missing_file_hint: "配置引用的路径不存在，请创建它或修正路径。",
    diagnosis_network: "网络问题",
    diagnosis_network_hint: "构建需要网络但无法访问，请检查连接后重试。",
    diagnosis_permission_denied: "权限不足",
    diagnosis_permission_denied_hint: "文件或目录拒绝了操作，请检查所有者与权限。",
    diagnosis_disk_full: "磁盘已满",
    diagnosis_disk_full_hint: "请先释放磁盘空间，然后重新构建。",
    diagnosis_builder_failed: "构建失败",
    diagnosis_builder_failed_hint: "某个软件包的构建脚本失败，下面的详细信息来自构建器。",
    diagnosis_evaluation: "求值失败",
    diagnosis_evaluation_hint: "Nix 无法求值该配置，下面的详细信息是第一条错误。",
    diagnosis_unknown: "构建失败",
    diagnosis_unknown_hint: "此版本无法识别的失败原因，下面的详细信息是原始输出。",
    plan_heading: "计划与差异",
    plan_backup_note:
      "应用前会把文件原始内容备份到配置目录之外。它恢复的是文件内容，不是 Home Manager generation；rollback 仍不可用。",
    no_plan: "还没有计划——请先选择软件包。",
    plan_pending: "正在生成计划……",
    plan_failed_title: "无法生成计划",
    plan_failed_desc: "没有写入任何内容。请先处理上面的原因。",
    plan_error_inventory_invalid:
      "NHS 管理的软件包块无法读取。请先在 Nix Home Studio 之外修复文件，然后重新检查。",
    plan_error_inventory_changed:
      "管理块已在外部发生变化，你移除的软件包已不在列表中。请重新检查后再生成计划。",
    plan_error_plan_failed: "计划被拒绝，没有写入任何内容。",
    note: "说明",
    reviewed: "我已阅读这份差异",
    validate: "在临时副本中校验",
    show_diff: "展开差异（{n} 行）",
    folded_note: "共 {n} 行。",
    discover_heading: "发现",
    discover_lede: "这里只读取你的 Home Manager 配置，不会改动任何东西。",
    layout: "布局",
    editable: "可编辑",
    editable_yes: "是",
    editable_no: "否（只读）",
    root: "配置根目录",
    main_file: "主文件",
    generations: "代数",
    current_generation: "代数（解析或推断）",
    current_generation_link: "代数链接",
    generation_resolution_note:
      "代数由 home-manager profile 链接解析。若链接缺失或无法匹配，则显示最高代数 id，该值是推断值，不是已确认的当前代数。",
    none: "—",
    loading: "加载中……",
    nothing_found: "未在这台机器上检测到配置。",
    detect: "检测",
    refresh: "刷新",
    retrying: "正在重试……",

    kind_classic_home: "经典 Home Manager 布局",
    kind_flake_home: "Home Manager flake",
    kind_flake_nixos: "NixOS flake",
    kind_profile_only: "没有 Home Manager 配置",
    kind_unknown: "无法识别的布局",
    explain_classic_home:
      "找到没有 flake 的 home.nix。这是经典布局：NHS 可以在 diff 与校验之后编辑它。",
    explain_flake_home:
      "Home Manager 定义在 flake 中。NHS 编辑 flake 引用的配置；flake inputs/outputs 的读取属于下一阶段（M8）。",
    flake_assessment_heading: "Flake Home Manager 评估（只读）",
    flake_attr: "homeConfigurations 属性：{attr}",
    flake_references_home_nix: "flake.nix 是否引用 home.nix：{value}",
    flake_yes: "是",
    flake_no: "否",
    flake_unknown: "未知",
    flake_m8_boundary:
      "这里不解析 inputs/outputs；那属于 M8 Flake Foundation。不会求值 flake 元数据，也不会写入 flake 文件。",
    explain_flake_nixos:
      "这是系统级 NixOS flake。NHS 在这里只读取；系统配置不在本应用范围内。",
    explain_profile_only:
      "没有找到 Home Manager 配置文件，只能看到已安装的 generation。创建 home.nix 或 flake.nix 才能开始配置。",
    explain_unknown:
      "NHS 不会在下面这些路径之间猜测。布局不明确之前，不会启用编辑。",

    read_only_title: "只读布局",
    notice_profile_only:
      "这个用户下没有找到可编辑的 Home Manager 配置（home.nix 或 flake.nix）。已安装的 generation 仍可在 History 中查看；创建配置文件后才能编辑包。",
    notice_flake_nixos:
      "这看起来是 NixOS 系统配置。此版本对 NixOS 只读。",
    notice_unknown: "无法识别配置布局，为保证安全已禁用编辑。",

    switch_disabled:
      "此版本不支持激活配置（switch）。当前版本只读取布局，之后的版本才会写入文件。",

    action_discover: "检测",
    action_validation: "校验",
    action_search: "搜索",
    action_plan: "生成计划",
    action_review: "审阅差异",
    action_validate: "校验",
    action_confirm: "确认",
    action_apply: "应用",
    action_cancel_confirmation: "取消",
    action_history: "历史",
    action_unknown: "此操作",
    action_step: "页面切换",

    error_bad_event: "界面发送了应用无法理解的事件。",
    error_bad_event_hint: "这是界面本身的错误，不是你的操作问题。",
    error_not_available: "此版本还不支持这个操作。",
    error_not_available_hint:
      "当前里程碑只读取 Home Manager 布局，软件目录、计划和应用会在后续版本提供。",
    error_cancel_unavailable: "此版本没有实现取消。",
    error_cancel_unavailable_hint: "当前没有正在运行的操作，所以什么也没有取消。",
    error_internal: "应用发生了内部错误。",
    error_internal_hint: "请重启应用；如果再次出现，请附上下面的详细信息反馈。",
    error_refused: "应用拒绝了这次操作。",
    error_refused_hint: "原因会与对应的操作一起显示。",
    error_busy: "还有后台任务在运行。",
    error_busy_hint: "请等它结束，或先取消。",
    error_state_version: "界面与应用对状态格式的理解不一致。",
    error_state_version_hint: "请把两者更新到同一版本；本次没有改动任何东西。",
    error_unknown: "出错了。",
    error_unknown_hint: "没有改动任何东西。请附上下面的详细信息反馈。",
    error_detail: "详细信息：",

    activation_title: "激活",
    discovery_failed_title: "检测失败",
    discovery_failed_desc: "无法读取配置。没有改动任何东西。",
    error_title: "出错了",
    error_code: "代码",
    error_hint: "该怎么办",
    retry: "重试",

    step_discover: "发现",
    step_catalog: "软件包",
    step_plan: "计划",
    step_validation: "校验",
    step_confirm: "确认",
    step_log: "构建日志",
    step_history: "历史",

    readiness_empty_selection: "请先选择至少一个软件包。",
    readiness_no_plan: "请先生成计划。",
    readiness_plan_not_ready: "计划还没准备好。",
    readiness_not_validated: "应用前请先校验。",
    readiness_validation_failed: "校验失败，请先修复报告的问题。",
    readiness_diff_not_reviewed: "请阅读差异并标记为已读。",
    readiness_not_confirmed: "应用前请先确认改动。",
    readiness_layout_not_editable: "此配置在这里是只读的。",
    readiness_inventory_invalid: "NHS 管理的软件包块无法读取；请先修复并重新检查。",
    readiness_inventory_pending: "软件包清单仍在读取中。",
    readiness_inventory_changed: "管理块已变化；请重新检查后再生成计划。",
    footer: "步骤：{step} · 软件包：{selected} · {mode}",
    busy_running: "正在执行{kind}……",
    cancel_running: "取消",
    cancelled_notice: "任务已取消，没有写入任何东西。",
    footer_read_only: "只读",
    footer_ready: "可以应用",
  },
};

const LANG_KEY = "nhs.language";
let LANG = "en";

function t(key, values = {}) {
  const table = I18N[LANG] || I18N.en;
  let text = table[key] ?? I18N.en[key] ?? key;
  for (const [name, value] of Object.entries(values)) {
    text = text.split(`{${name}}`).join(String(value));
  }
  return text;
}

function applyLanguage(lang) {
  LANG = I18N[lang] ? lang : "en";
  document.documentElement.lang = LANG === "zh" ? "zh-CN" : "en";
  try {
    localStorage.setItem(LANG_KEY, LANG);
  } catch {
    // A blocked storage must not break the application.
  }
}

function initialLanguage() {
  try {
    const saved = localStorage.getItem(LANG_KEY);
    if (saved && I18N[saved]) return saved;
  } catch {
    // ignore
  }
  return "en";
}

function toggleLanguage() {
  applyLanguage(LANG === "en" ? "zh" : "en");
  return LANG;
}
