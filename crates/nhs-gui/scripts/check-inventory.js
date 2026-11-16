#!/usr/bin/env node
// M7 (hm) WP3.1: the read-only Managed by NHS panel.
//
// Valid, Absent and Invalid must stay three different sentences, a managed
// attribute outside the curated catalogue must still be listed, and Re-check
// must ask the backend to run discovery again instead of reusing the snapshot.
//
// Run: node crates/nhs-gui/scripts/check-inventory.js

const { load, Node, findAll, find, distDir } = require("./dom-stub");

const calls = [];
function base(inventory) {
  return {
    version: sandbox.__stateVersion,
    app: { name: "Nix Home Studio", version: "0.1.0", identifier: "dev.local.nhs.studio" },
    step: "catalog",
    additions: [],
    removals: [],
    desired: [],
    reviewed: false,
    busy: null,
    capabilities: { catalog: true, plan: true, validate: true, apply: true },
    catalog: { query: "", total: 0, searched: false, hits: [] },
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
    inventory,
    readiness: null,
    switch: { available: false, reason_code: "switch_disabled", reason: "disabled" },
  };
}

const sandbox = load(distDir, {
  invoke: async (command, args) => {
    calls.push({ command, args });
    return base({ state: "absent", packages: [], detail: null });
  },
});

function fail(message) {
  console.error(message);
  process.exit(1);
}

function render(inventory, lang = "en") {
  sandbox.__setLang(lang);
  const panel = new Node("section");
  sandbox.__renderContent(base(inventory), panel);
  return panel;
}

// --- valid -----------------------------------------------------------------

const valid = render({
  state: "valid",
  packages: ["firefox", "myLocalPackage"],
  detail: null,
});
const validText = valid.textContent;
if (!validText.includes("Managed by NHS")) fail("valid: heading is missing");
if (!validText.includes("2 package(s) managed by NHS")) fail("valid: count is missing");
for (const attr of ["firefox", "myLocalPackage"]) {
  if (!validText.includes(attr)) fail(`valid: ${attr} is not listed`);
}
if (validText.includes("cannot be read")) fail("valid: invalid notice was rendered");
const list = find(valid, (node) => node.tagName === "UL" && node.getAttribute("aria-label") === "Managed by NHS");
if (!list) fail("valid: managed list has no accessible name");
if (findAll(list, (node) => node.tagName === "LI").length !== 2) {
  fail("valid: expected two list items");
}
// A valid snapshot can still need a re-read after an external edit; the
// control must exist without waiting for an invalid block.
if (
  !find(
    valid,
    (node) => node.tagName === "BUTTON" && node.dataset.focus === "inventory-recheck",
  )
) {
  fail("valid: Re-check button is missing");
}

// --- absent ----------------------------------------------------------------

const absent = render({ state: "absent", packages: [], detail: null });
if (!absent.textContent.includes("No NHS-managed packages yet.")) {
  fail("absent: sentence is missing");
}
if (absent.textContent.includes("empty package list")) {
  fail("absent: must not be described as a valid empty block");
}

// --- valid, empty ----------------------------------------------------------

const empty = render({ state: "valid", packages: [], detail: null });
if (!empty.textContent.includes("NHS manages an empty package list.")) {
  fail("valid empty: sentence is missing");
}
if (empty.textContent.includes("No NHS-managed packages yet.")) {
  fail("valid empty: must not be described as absent");
}

// --- invalid ---------------------------------------------------------------

const detail = "the managed package block, line 6: `pkgs.firefox` appears twice";
const invalid = render({ state: "invalid", packages: [], detail });
const invalidText = invalid.textContent;
for (const phrase of [
  "The NHS-managed package block cannot be read",
  "The file was not modified",
  detail,
  "Re-check",
]) {
  if (!invalidText.includes(phrase)) fail(`invalid: missing ${JSON.stringify(phrase)}`);
}
const alert = find(invalid, (node) => node.getAttribute("role") === "alert");
if (!alert) fail("invalid: the notice is not announced as an alert");
const recheck = find(
  invalid,
  (node) => node.tagName === "BUTTON" && node.dataset.focus === "inventory-recheck",
);
if (!recheck) fail("invalid: Re-check button is missing");

// --- none ------------------------------------------------------------------

const none = render(null);
if (none.textContent.includes("Managed by NHS")) {
  fail("none: a layout without a sidecar must not render an inventory");
}

// --- Chinese ---------------------------------------------------------------

const zh = render({ state: "valid", packages: ["firefox"], detail: null }, "zh");
if (!zh.textContent.includes("NHS 管理的软件包")) fail("zh: heading is missing");
if (!zh.textContent.includes("NHS 管理 1 个软件包")) fail("zh: count is missing");

// --- Re-check dispatches a fresh discovery ---------------------------------

(async () => {
  recheck.click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  const event = calls.find((call) => call.command === "dispatch");
  if (!event) fail("Re-check did not dispatch an event");
  if (!event.args || !event.args.event || event.args.event.kind !== "discover") {
    fail(`Re-check dispatched ${JSON.stringify(event.args)} instead of discovery`);
  }

  console.log(
    "inventory ok: valid/absent/invalid/none render distinctly, out-of-catalogue attr listed, Re-check re-discovers",
  );
})();
