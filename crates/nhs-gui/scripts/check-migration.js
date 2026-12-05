#!/usr/bin/env node
// M11 P3C: the migration page is read-only, renders all nine dimensions, and
// never trusts a front-end digest or offers an execution control.

const { load, Node, findAll, find, distDir } = require("./dom-stub");

const sandbox = load(distDir);
sandbox.__setLang("en");

function profile(arch) {
  return {
    format: "nhs-machine-profile",
    version: 1,
    arch,
    distribution: "cachyos 1",
    nix_version: "2.35.4",
    home_manager_version: "26.11",
    packages: 2,
    nix_profile_packages: 1,
    unknowns: 1,
    digest_available: true,
  };
}

const dimensions = [
  "architecture",
  "distribution",
  "nix_version",
  "home_manager_version",
  "flake",
  "config_layout",
  "nhs_sidecar_packages",
  "nix_profile_packages",
  "home_manager_packages",
];

function migration(digestValid = true) {
  return {
    stage: "planned",
    target: profile("x86_64"),
    source: profile("aarch64"),
    error: null,
    comparison: {
      overall: "indeterminate",
      dimensions: dimensions.map((dimension, index) => ({
        dimension,
        status: dimension === "home_manager_packages" ? "indeterminate" : index === 0 ? "incompatible" : "compatible",
        reason_code: `${dimension}_reason`,
        source_evidence: { profile: "source", field: null },
        target_evidence: { profile: "target", field: null },
      })),
      kernel: {
        source: { state: "known", value: "6.1.0" },
        target: { state: "known", value: "6.2.0" },
        info_only: true,
      },
      unknowns: [{ scope: "flake", code: "flake_unreadable", role: "source" }],
    },
    plan: {
      format: "nhs-migration-plan",
      version: 1,
      digest_version: 1,
      digest: "a".repeat(64),
      digest_valid: digestValid,
      refused: false,
      steps: [
        {
          id: "home_manager_packages",
          kind: "decision",
          dimension: "home_manager_packages",
          status: "proposed",
          requires_confirmation: true,
          reason_code: "needs_confirmation",
          depends_on: [],
          evidence: [],
        },
        {
          id: "architecture",
          kind: "decision",
          dimension: "architecture",
          status: "proposed",
          requires_confirmation: true,
          reason_code: "needs_confirmation",
          depends_on: ["home_manager_packages"],
          evidence: [],
        },
      ],
      unknowns: [],
    },
  };
}

function base(digestValid = true) {
  return {
    version: sandbox.__stateVersion,
    app: { name: "Nix Home Studio", version: "0.1.0", identifier: "dev.local.nhs.studio" },
    step: "migration",
    additions: [],
    removals: [],
    desired: [],
    notices: [],
    reviewed: false,
    busy: null,
    capabilities: {
      catalog: true,
      plan: true,
      validate: true,
      apply: true,
      flake: false,
      doctor: false,
      migration: true,
    },
    catalog: { query: "", total: 0, searched: false, hits: [] },
    plan: null,
    validation: null,
    apply: { state: "idle", snapshot: null, written: [], message: null },
    log: { status: null, lines: [] },
    history: null,
    flake: null,
    doctor: null,
    doctor_fix: null,
    discovery: null,
    discovery_error: null,
    inventory: null,
    readiness: null,
    switch: { available: false, reason_code: "switch_disabled", reason: "disabled" },
    migration: migration(digestValid),
  };
}

function render(digestValid = true) {
  const panel = new Node("section");
  sandbox.__renderContent(base(digestValid), panel);
  return panel;
}

function fail(message) {
  console.error(message);
  process.exit(1);
}

const panel = render(true);
const rows = findAll(panel, (node) => node.attributes["data-migration-dimension"]);
if (rows.length !== 9) fail(`expected 9 migration rows, found ${rows.length}`);
const order = rows.map((row) => row.attributes["data-migration-dimension"]);
if (JSON.stringify(order) !== JSON.stringify(dimensions)) {
  fail(`migration row order is ${JSON.stringify(order)}`);
}
const hm = rows.find((row) => row.attributes["data-migration-dimension"] === "home_manager_packages");
if (!hm || !hm.textContent.includes("Indeterminate")) {
  fail("Home Manager packages must render as Indeterminate");
}
if (hm && hm.textContent.toLowerCase().includes("compatible")) {
  fail("Indeterminate must not be rendered as Compatible");
}
const stepRows = findAll(panel, (node) => node.attributes["data-migration-step-id"]);
if (stepRows.length !== 2) fail(`expected 2 plan steps, found ${stepRows.length}`);
const headerText = findAll(panel, (node) => node.tagName === "TH").map((node) => node.textContent);
if (!headerText.includes("Depends on")) fail("plan header does not show Depends on");
const firstDepends = find(
  stepRows[0],
  (node) => Object.prototype.hasOwnProperty.call(node.attributes, "data-migration-step-depends-on"),
);
if (!firstDepends || firstDepends.attributes["data-migration-step-depends-on"] !== "") {
  fail("the first step must render an empty depends_on cell");
}
if (!firstDepends.textContent.includes("—")) fail("the first step must render the empty dependency marker");
const secondDepends = find(
  stepRows[1],
  (node) => Object.prototype.hasOwnProperty.call(node.attributes, "data-migration-step-depends-on"),
);
if (!secondDepends || secondDepends.attributes["data-migration-step-depends-on"] !== "home_manager_packages") {
  fail("the second step depends_on value is missing or wrong");
}
if (!secondDepends.textContent.includes("home_manager_packages")) {
  fail("the second step depends_on text is not visible");
}
const overall = find(panel, (node) => node.attributes["data-migration-overall"]);
if (!overall) fail("overall comparison banner missing");
if (overall.attributes["data-migration-overall"] !== "indeterminate") {
  fail("overall comparison is not Indeterminate");
}
if (!overall.classList || !String(overall.className).includes("warn")) {
  fail("Indeterminate overall result must use the warning style, not green");
}
if (overall.textContent.includes("Compatible")) {
  fail("overall Indeterminate result must not say Compatible");
}
if (!panel.textContent.includes("flake_unreadable")) fail("unknown code is not visible");
if (!panel.textContent.includes("Plan digest verified")) fail("valid digest is not shown");
if (panel.textContent.includes("Apply") && findAll(panel, (node) => node.tagName === "BUTTON" && /Apply|Execute|Switch|Rollback|GC/.test(node.textContent)).length > 0) {
  fail("migration page offers an execution control");
}
for (const forbidden of ["Apply", "Execute", "Switch", "Rollback", "GC"]) {
  const controls = findAll(panel, (node) => node.tagName === "BUTTON" && node.textContent.includes(forbidden));
  if (controls.length > 0) fail(`migration page has a ${forbidden} control`);
}
const stepBox = find(panel, (node) => node.tagName === "INPUT" && node.type === "checkbox");
if (!stepBox) fail("decline checkbox missing");
if (stepBox.disabled) fail("decline must be enabled for a verified digest");

const invalid = render(false);
if (!invalid.textContent.includes("could not be verified")) {
  fail("invalid digest is not stated");
}
const invalidBox = find(invalid, (node) => node.tagName === "INPUT" && node.type === "checkbox");
if (invalidBox && !invalidBox.disabled) fail("decline must be disabled for an invalid digest");

const old = base(true);
old.version = 8;
sandbox.__render(old);
const fatal = sandbox.document.getElementById("panel-content").textContent;
if (!fatal.includes("state format")) {
  fail("an old state version must be refused");
}

console.log("migration ok: nine dimensions, Indeterminate HM/overall, unknown code, digest gate, no execution control");
