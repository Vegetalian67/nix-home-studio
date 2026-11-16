#!/usr/bin/env node
// M8: the Flake page is static, read-only and honest about unknowns.

const { load, Node, find, findAll, distDir } = require("./dom-stub");

const sandbox = load(distDir);
sandbox.__setLang("en");

function provenance(source) {
  return { source, evaluated: false };
}

function base(flake) {
  return {
    version: sandbox.__stateVersion,
    app: { name: "Nix Home Studio", version: "0.1.0", identifier: "dev.local.nhs.studio" },
    step: "flake",
    additions: [],
    removals: [],
    desired: [],
    notices: [],
    reviewed: false,
    busy: null,
    capabilities: { catalog: true, plan: true, validate: true, apply: true, flake: true },
    catalog: { query: "", total: 0, searched: false, hits: [] },
    plan: null,
    validation: null,
    apply: { state: "idle", snapshot: null, written: [], message: null },
    log: { status: null, lines: [] },
    history: null,
    flake,
    discovery: {
      kind: "flake-home",
      editable: true,
      root: "/home/t/flake",
      main_file: "/home/t/flake/flake.nix",
      flake_attr: "tester",
      flake_references_home_nix: true,
      generations: 0,
      reason: null,
      current_generation: null,
      current_generation_link: null,
    },
    discovery_error: null,
    inventory: null,
    readiness: null,
    switch: { available: false, reason_code: "switch_disabled", reason: "disabled" },
  };
}

function snapshot() {
  return {
    format_version: 1,
    root: "/home/t/flake",
    flake_nix: { path: "/home/t/flake/flake.nix", state: "found", provenance: provenance("static") },
    flake_lock: {
      path: "/home/t/flake/flake.lock",
      state: "found",
      version: 7,
      root_node: "root",
      root_inputs: [{ name: "nixpkgs", node: "nixpkgs", follows: null, state: "found" }],
      nodes: [
        { id: "root", original: null, locked: null, inputs: [], follows: [], state: "found", provenance: provenance("static") },
        { id: "nixpkgs", original: null, locked: null, inputs: [], follows: [], state: "found", provenance: provenance("static") },
      ],
      unmatched_nodes: [],
      provenance: provenance("static"),
    },
    inputs: [
      { name: "home-manager", original: { raw: "github:nix-community/home-manager", input_type: "git" }, locked: { revision: "def", nar_hash: null, last_modified: null, locked_type: "github", owner: null, repo: null, path: null, reference: null, url: null, raw: null }, follows: [], kind: "git", state: "found", provenance: provenance("static"), unknowns: [{ code: "missing_lock_entry", scope: "flake.lock", detail: "example", provenance: provenance("static") }] },
      { name: "nixpkgs", original: null, locked: { revision: "abc", nar_hash: null, last_modified: null, locked_type: "github", owner: null, repo: null, path: null, reference: null, url: null, raw: null }, follows: [], kind: "git", state: "found", provenance: provenance("static"), unknowns: [] },
    ],
    outputs: {
      attribute_names: [{ name: "homeConfigurations", state: "found", detail: null, provenance: provenance("static") }],
      state: "partial",
      provenance: provenance("static"),
      unknowns: [],
    },
    home_manager: { attr: "tester", main_file: "/home/t/flake/home.nix", references_home_nix: true, modules: ["/home/t/flake/modules/common.nix"], state: "partial", provenance: provenance("static"), unknowns: [{ code: "unsupported_syntax", scope: "home_manager", detail: "dynamic module", provenance: provenance("static") }] },
    nixos: { host: "box", main_file: "/home/t/flake/hosts/box/default.nix", home_manager_module: null, state: "partial", provenance: provenance("static"), unknowns: [] },
    compatibility: {
      host_arch: "x86_64",
      host_os: "linux",
      host_provenance: provenance("host"),
      declared_systems: ["x86_64-linux"],
      nixpkgs_revision: "abc",
      home_manager_revision: "def",
      flake_provenance: provenance("static"),
      provenance: provenance("host"),
      state: "found",
      unknowns: [],
    },
    unknowns: [{ code: "dynamic_expression", scope: "outputs", detail: "not evaluated", provenance: provenance("static") }],
  };
}

function render(state, lang = "en") {
  sandbox.__setLang(lang);
  const panel = new Node("section");
  sandbox.__renderContent(state, panel);
  return panel;
}

function fail(message) {
  console.error(message);
  process.exit(1);
}

const panel = render(base(snapshot()));
const text = panel.textContent;
for (const needle of [
  "Static, not evaluated",
  "Overview",
  "Inputs",
  "Outputs",
  "Home Manager",
  "NixOS",
  "Compatibility",
  "home-manager",
  "nixpkgs",
  "Lock nodes (file order): root, nixpkgs",
  "dynamic_expression",
  "homeConfigurations.tester",
]) {
  if (!text.includes(needle)) fail(`flake page missing ${JSON.stringify(needle)}`);
}
if (findAll(panel, (node) => node.tagName === "BUTTON").length !== 0) {
  fail("the Flake page must not offer edit/update buttons");
}
if (!text.includes("host: x86_64/linux")) fail("host provenance facts missing");

const malformed = snapshot();
malformed.flake_nix.state = { malformed: { code: "syntax_error", line: 4, detail: "bad" } };
const malformedPanel = render(base(malformed));
if (!malformedPanel.textContent.includes("malformed:4")) {
  fail("malformed file line is not shown");
}

const unavailable = render(base(null));
if (!unavailable.textContent.includes("No flake root")) fail("empty flake state missing");

// No flake root in this layout: the nav entry is disabled and says why. It must
// not claim the backend is unimplemented when M8 is simply not applicable.
const noFlake = base(snapshot());
noFlake.capabilities.flake = false;
noFlake.step = "discover";
sandbox.__render(noFlake);
const steps = sandbox.document.getElementById("steps");
const flakeButton = find(
  steps,
  (node) => node.tagName === "BUTTON" && node.textContent === "Flake",
);
if (!flakeButton) fail("Flake nav button missing when capability is false");
if (!flakeButton.disabled) fail("Flake nav button must be disabled without a flake root");
if (!String(flakeButton.title).includes("No flake root")) {
  fail(`Flake nav tooltip must explain the missing root, got ${flakeButton.title}`);
}

const zh = render(base(snapshot()), "zh");
if (!zh.textContent.includes("静态读取，未求值")) fail("zh static badge missing");

console.log("flake ok: six sections, static badge, lock order, unknowns, no controls");
