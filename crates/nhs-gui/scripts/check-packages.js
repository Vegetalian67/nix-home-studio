#!/usr/bin/env node
// M7 (hm) WP3.2: explicit Add, Remove and Restore.
//
// Add and Remove are separate operations (there is no toggle), a removed row
// restores through the add event, a managed row shows its state instead of an
// Add control (so no click dispatches a plan-invalidating no-op), and neither
// control is executable when the managed inventory is unreadable or
// unavailable. The plan button follows the same gate.
//
// The fixture keeps the sets disjoint and exact: an addition never names a
// managed attr, and a removal always names one.
//
// Run: node crates/nhs-gui/scripts/check-packages.js

const { load, findAll, find, distDir } = require("./dom-stub");

const calls = [];
let current = null;

const sandbox = load(distDir, {
  invoke: async (command, args) => {
    calls.push({ command, args });
    return current;
  },
});
sandbox.__setLang("en");

function hit(attr, name, description, flags = {}) {
  return {
    attr,
    name,
    description,
    category: null,
    license: null,
    added: false,
    managed: false,
    removed: false,
    ...flags,
  };
}

function base(overrides = {}) {
  return {
    version: sandbox.__stateVersion,
    app: { name: "Nix Home Studio", version: "0.1.0", identifier: "dev.local.nhs.studio" },
    step: "catalog",
    reviewed: false,
    busy: null,
    capabilities: { catalog: true, plan: true, validate: true, apply: true },
    catalog: {
      query: "",
      total: 6,
      searched: true,
      hits: [
        // A plain candidate: neither managed nor added.
        hit("neovim", "Neovim", "Text editor"),
        // An explicit addition: not managed, so Undo add is the way back.
        hit("zoxide", "zoxide", "Directory jumper", { added: true }),
        // Managed: the row shows the state and offers no control.
        hit("firefox", "Firefox", "Web browser", { managed: true }),
        // Managed and explicitly removed: Restore cancels the removal.
        hit("oldpkg", "Old package", "Legacy tool", { managed: true, removed: true }),
        // Managed and not added: the plain managed case again, to show the
        // label is not a one-off.
        hit("ripgrep", "ripgrep", "Search tool", { managed: true }),
        // An addition that became managed externally: the catalogue still
        // shows the state, and one Remove on the managed row resolves it.
        hit("sync", "Sync", "Overlapped attr", { managed: true, added: true }),
      ],
    },
    plan: null,
    validation: null,
    apply: { state: "idle", snapshot: null, written: [], message: null },
    log: { status: null, lines: [] },
    history: null,
    discovery: {
      kind: "classic-home",
      editable: true,
      root: "/home/t/.config/home-manager",
      main_file: "/home/t/.config/home-manager/home.nix",
      generations: 0,
      reason: null,
      current_generation: null,
      current_generation_link: null,
    },
    discovery_error: null,
    inventory: {
      state: "valid",
      packages: ["firefox", "ripgrep", "oldpkg", "sync"],
      detail: null,
    },
    additions: ["sync", "zoxide"],
    removals: ["oldpkg"],
    desired: ["firefox", "ripgrep", "sync", "zoxide"],
    notices: [],
    readiness: null,
    switch: { available: false, reason_code: "switch_disabled", reason: "disabled" },
    ...overrides,
  };
}

function fail(message) {
  console.error(message);
  process.exit(1);
}

function render(state, lang = "en") {
  sandbox.__setLang(lang);
  current = state;
  sandbox.__render(state);
  return sandbox.document.getElementById("panel-content");
}

function control(key) {
  return find(
    sandbox.document.getElementById("panel-content"),
    (node) => node.dataset && node.dataset.focus === key,
  );
}

function actionButton(key) {
  return find(
    sandbox.document.getElementById("actions"),
    (node) => node.dataset && node.dataset.focus === key,
  );
}

async function clickAndWait(node) {
  calls.length = 0;
  node.click();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

async function expectEvent(node, kind, attr, label) {
  await clickAndWait(node);
  const event = calls.find((call) => call.command === "dispatch");
  if (!event || event.args.event.kind !== kind || event.args.event.attr !== attr) {
    fail(`${label} dispatched ${JSON.stringify(event && event.args)}`);
  }
}

(async () => {
  // --- valid inventory: each row has exactly one appropriate control --------

  render(base());
  const add = control("add:neovim");
  if (!add) fail("a plain catalogue hit has no Add control");
  if (add.textContent !== "Add") fail(`Add label is ${JSON.stringify(add.textContent)}`);
  const undo = control("undo-add:zoxide");
  if (!undo) fail("an added hit has no Undo add control");
  if (undo.textContent !== "Undo add") {
    fail(`Undo add label is ${JSON.stringify(undo.textContent)}`);
  }
  if (
    control("add:firefox") ||
    control("add:ripgrep") ||
    control("add:oldpkg") ||
    control("add:sync")
  ) {
    fail("a managed row rendered an executable Add control");
  }
  if (!sandbox.document.getElementById("panel-content").textContent.includes("Managed")) {
    fail("a managed row does not show its state");
  }
  const catalogRestore = control("catalog-restore:oldpkg");
  if (!catalogRestore) fail("a removed catalogue row has no Restore control");
  if (catalogRestore.textContent !== "Restore") {
    fail(`catalogue Restore label is ${JSON.stringify(catalogRestore.textContent)}`);
  }
  const remove = control("remove:firefox");
  if (!remove) fail("a managed package has no Remove control");
  if (remove.textContent !== "Remove") {
    fail(`Remove label is ${JSON.stringify(remove.textContent)}`);
  }
  const restore = control("restore:oldpkg");
  if (!restore) fail("a removed package has no Restore control");
  if (restore.textContent !== "Restore") {
    fail(`Restore label is ${JSON.stringify(restore.textContent)}`);
  }

  const plan = actionButton("plan");
  if (!plan) fail("the plan button is missing");
  if (plan.disabled) fail("a plan with explicit changes must be available");
  if (!plan.textContent.includes("4 package(s) after")) {
    fail(`plan label does not count the desired set: ${JSON.stringify(plan.textContent)}`);
  }

  // --- the events they dispatch --------------------------------------------

  await expectEvent(add, "add", "neovim", "Add");
  await expectEvent(remove, "remove", "firefox", "Remove");
  const overlappedRemove = control("remove:sync");
  if (!overlappedRemove) fail("an overlapped managed attr has no Remove control");
  await expectEvent(overlappedRemove, "remove", "sync", "Overlapped Remove");
  await expectEvent(restore, "add", "oldpkg", "inventory Restore");
  await expectEvent(catalogRestore, "add", "oldpkg", "catalogue Restore");
  await expectEvent(undo, "remove", "zoxide", "Undo add");

  // --- conflict notices are visible and translated -------------------------

  const withNotices = render(
    base({
      notices: [
        { code: "already_managed", attr: "firefox", name: "Firefox", related_attrs: [] },
        { code: "already_added", attr: "zoxide", name: "zoxide", related_attrs: [] },
        {
          code: "same_name",
          attr: "firefox-bin",
          name: "Firefox",
          related_attrs: ["firefox"],
        },
        { code: "not_managed", attr: "ghost", name: null, related_attrs: [] },
      ],
    }),
  );
  const noticeText = withNotices.textContent;
  for (const phrase of [
    "already managed by NHS",
    "already in this plan",
    "same display name",
    "not in the NHS-managed block",
  ]) {
    if (!noticeText.includes(phrase)) fail(`notice: missing ${JSON.stringify(phrase)}`);
  }
  render(
    base({
      notices: [
        { code: "already_managed", attr: "firefox", name: "Firefox", related_attrs: [] },
      ],
    }),
    "zh",
  );
  if (!sandbox.document.getElementById("panel-content").textContent.includes("已由 NHS 管理")) {
    fail("zh: notice wording is missing");
  }

  // --- no explicit change: no plan -----------------------------------------

  render(base({ additions: [], removals: [], desired: ["firefox", "ripgrep", "oldpkg"] }));
  const idlePlan = actionButton("plan");
  if (!idlePlan || !idlePlan.disabled) fail("a plan with no explicit change must be disabled");

  // --- invalid inventory: no executable control, no plan -------------------

  render(
    base({
      inventory: {
        state: "invalid",
        packages: [],
        detail: "`pkgs.firefox` appears twice",
      },
    }),
  );
  if (!sandbox.document.getElementById("panel-content").textContent.includes(
    "cannot be read",
  )) {
    fail("invalid inventory: the repair notice is missing");
  }
  if (control("add:neovim") || control("undo-add:zoxide")) {
    fail("invalid inventory: an Add control was rendered");
  }
  if (control("remove:firefox") || control("restore:oldpkg") || control("catalog-restore:oldpkg")) {
    fail("invalid inventory: a Remove or Restore control was rendered");
  }
  const lockedPlan = actionButton("plan");
  if (!lockedPlan || !lockedPlan.disabled) {
    fail("invalid inventory: the plan button must be disabled");
  }
  if (!sandbox.document.getElementById("actions").textContent.includes("unavailable")) {
    fail("invalid inventory: the locked sentence is missing");
  }

  // --- inventory not read yet: same gate -----------------------------------

  render(base({ inventory: null }));
  if (control("add:neovim")) fail("pending inventory: an Add control was rendered");
  const pendingPlan = actionButton("plan");
  if (!pendingPlan || !pendingPlan.disabled) {
    fail("pending inventory: the plan button must be disabled");
  }
  // The screen that locks editing must still offer the re-read that unlocks
  // it, including after an apply whose fresh read produced nothing.
  const pendingRecheck = control("inventory-recheck");
  if (!pendingRecheck) fail("pending inventory: no Re-check control was rendered");
  await clickAndWait(pendingRecheck);
  const recheckEvent = calls.find((call) => call.command === "dispatch");
  if (
    !recheckEvent ||
    !recheckEvent.args ||
    !recheckEvent.args.event ||
    recheckEvent.args.event.kind !== "discover"
  ) {
    fail(`pending inventory: Re-check dispatched ${JSON.stringify(recheckEvent && recheckEvent.args)}`);
  }

  // --- a layout NHS may not edit: same gate --------------------------------

  render(
    base({
      discovery: {
        kind: "profile-only",
        editable: false,
        root: null,
        main_file: null,
        generations: 0,
        reason: "no configuration",
        current_generation: null,
        current_generation_link: null,
      },
      inventory: null,
    }),
  );
  if (control("add:neovim")) fail("a read-only layout: an Add control was rendered");

  // --- Chinese -------------------------------------------------------------

  render(base(), "zh");
  for (const [key, label] of [
    ["add:neovim", "添加"],
    ["undo-add:zoxide", "撤销添加"],
    ["remove:firefox", "移除"],
    ["restore:oldpkg", "恢复"],
    ["catalog-restore:oldpkg", "恢复"],
  ]) {
    const node = control(key);
    if (!node || node.textContent !== label) {
      fail(`zh: ${key} should read ${JSON.stringify(label)}`);
    }
  }
  if (!sandbox.document.getElementById("panel-content").textContent.includes("已管理")) {
    fail("zh: a managed row does not show its state");
  }

  console.log(
    "packages ok: add/undo/remove/restore dispatch distinct events; managed rows have no Add control; invalid, pending and read-only states offer no control and block the plan",
  );
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
