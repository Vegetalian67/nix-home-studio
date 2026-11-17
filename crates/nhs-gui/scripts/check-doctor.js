#!/usr/bin/env node
// M9: Doctor is read-only, honest about absent tools and never offers a write.

const { load, Node, find, findAll, distDir } = require("./dom-stub");

const sandbox = load(distDir);
sandbox.__setLang("en");

function base(doctor) {
  return {
    version: sandbox.__stateVersion,
    app: { name: "Nix Home Studio", version: "0.1.0", identifier: "dev.local.nhs.studio" },
    step: "doctor",
    additions: [],
    removals: [],
    desired: [],
    notices: [],
    reviewed: false,
    busy: null,
    capabilities: { catalog: true, plan: true, validate: true, apply: true, flake: false, doctor: true },
    catalog: { query: "", total: 0, searched: false, hits: [] },
    plan: null,
    validation: null,
    apply: { state: "idle", snapshot: null, written: [], message: null },
    log: { status: null, lines: [] },
    history: null,
    flake: null,
    doctor,
    discovery: {
      kind: "classic-home",
      editable: true,
      root: "/home/tester/.config/home-manager",
      main_file: "/home/tester/.config/home-manager/home.nix",
      flake_attr: null,
      flake_references_home_nix: null,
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

function report() {
  const file = "/home/tester/.config/home-manager/home.nix";
  return {
    format_version: 1,
    root: "/home/tester/.config/home-manager",
    generated_unix_secs: 1,
    state: "partial",
    tools: [
      {
        id: "nixfmt",
        availability: { state: "found", path: "/usr/bin/nixfmt", version: "unknown" },
        run: { state: "clean" },
        command: null,
        elapsed_ms: 1,
      },
      {
        id: "statix",
        availability: { state: "found", path: "/usr/bin/statix", version: "unknown" },
        run: { state: "findings" },
        command: null,
        elapsed_ms: 1,
      },
      {
        id: "deadnix",
        availability: { state: "found", path: "/usr/bin/deadnix", version: "unknown" },
        run: { state: "tool-error", code: "bad_output", detail: "invalid JSON" },
        command: null,
        elapsed_ms: 0,
      },
      {
        id: "nixd",
        availability: { state: "absent" },
        run: { state: "not-run" },
        command: null,
        elapsed_ms: 0,
      },
      {
        id: "nil",
        availability: { state: "found", path: "/usr/bin/nil", version: "unknown" },
        run: { state: "not-run" },
        command: null,
        elapsed_ms: 0,
      },
    ],
    files: [
      { path: file, state: { state: "checked", bytes: 12 } },
      {
        path: "/home/tester/.config/home-manager/other.nix",
        state: { state: "skipped", code: "budget_exhausted", detail: "budget stopped" },
      },
      {
        path: "/home/tester/.config/home-manager/bad.nix",
        state: { state: "unreadable", detail: "denied" },
      },
    ],
    diagnostics: [
      {
        tool: "statix",
        code: "W04",
        severity: "warning",
        message: "use inherit",
        file,
        line: 2,
        column: 3,
        end_line: null,
        end_column: null,
        fixable: false,
      },
    ],
    previews: [
      {
        file,
        changed: true,
        expected_sha256: "0".repeat(64),
        diff: "--- old\n+++ new\n",
      },
    ],
    limits: {
      max_files: 128,
      max_file_bytes: 2097152,
      max_total_bytes: 16777216,
      per_tool_timeout_ms: 10000,
      total_budget_ms: 30000,
      max_capture_bytes: 2097152,
    },
    unknowns: [{ code: "unsupported_output", tool: "deadnix", detail: "json missing" }],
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

const complete = base({
  state: "complete",
  attempt: 1,
  has_root: true,
  error: null,
  report: report(),
});
const panel = render(complete);
const text = panel.textContent;
for (const needle of [
  "Nix Doctor",
  "Configuration root:",
  "Tools",
  "nixfmt",
  "found at /usr/bin/nixfmt",
  "not found",
  "version unknown",
  "bad_output",
  "budget_exhausted",
  "unreadable",
  "W04",
  "statix",
  "home.nix:2:3",
  "Unknowns",
  "unsupported_output",
  "Limits: 128 files",
  "Formatting previews",
]) {
  if (!text.includes(needle)) fail(`Doctor page missing ${JSON.stringify(needle)}`);
}
if (findAll(panel, (node) => node.tagName === "BUTTON").length !== 0) {
  fail("the Doctor page must not offer edit/fix/apply buttons");
}

// A format control exists only for a changed preview and an available nixfmt.
const formatState = base({
  state: "complete",
  attempt: 1,
  has_root: true,
  format_available: true,
  error: null,
  report: report(),
});
const formatPanel = render(formatState);
const formatButton = find(
  formatPanel,
  (node) => node.tagName === "BUTTON" && node.textContent === "Format file",
);
if (!formatButton) fail("changed preview must offer a Format file control");
if (findAll(formatPanel, (node) => node.tagName === "BUTTON").length !== 1) {
  fail("the preview must not offer statix/deadnix fix controls");
}

const planView = {
  state: "ready",
  error: null,
  notes: [],
  files: [
    {
      path: "/home/tester/.config/home-manager/home.nix",
      kind: "replace",
      added: 1,
      removed: 1,
      diff: "--- old\n+++ new\n",
      noop: false,
    },
  ],
};
const fixBase = (state, reviewed = false) => {
  const value = base({
    state: "complete",
    attempt: 1,
    has_root: true,
    format_available: true,
    error: null,
    report: report(),
  });
  value.doctor_fix = {
    state,
    attempt: 1,
    file: "/home/tester/.config/home-manager/home.nix",
    reviewed,
    error: null,
    plan: planView,
    validation: null,
  };
  return value;
};
const readyPanel = render(fixBase("ready", false));
const validateButton = find(
  readyPanel,
  (node) => node.tagName === "BUTTON" && node.textContent === "Validate formatting",
);
if (!validateButton || !validateButton.disabled) {
  fail("validate must be disabled before reviewing the formatting diff");
}
if (find(readyPanel, (node) => node.tagName === "BUTTON" && node.textContent === "Apply formatting")) {
  fail("apply must not appear before validation");
}
const reviewedPanel = render(fixBase("ready", true));
const enabledValidate = find(
  reviewedPanel,
  (node) => node.tagName === "BUTTON" && node.textContent === "Validate formatting",
);
if (!enabledValidate || enabledValidate.disabled) {
  fail("validate must be enabled after reviewing");
}
const validatedPanel = render(fixBase("validated", true));
if (
  !find(validatedPanel, (node) => node.tagName === "BUTTON" && node.textContent === "Apply formatting")
) {
  fail("validated formatting must offer Apply");
}
const unavailablePanel = render(fixBase("validation_unavailable", true));
if (!unavailablePanel.textContent.includes("Validation is unavailable")) {
  fail("validation-unavailable formatting state missing");
}
if (find(unavailablePanel, (node) => node.tagName === "BUTTON" && node.textContent === "Apply formatting")) {
  fail("validation-unavailable formatting must not offer Apply");
}
const failedFix = fixBase("failed", false);
failedFix.doctor_fix.error = "format_error: nixfmt failed";
const failedPanel = render(failedFix);
if (!failedPanel.textContent.includes("format_error")) fail("format-error detail missing");
if (find(failedPanel, (node) => node.tagName === "BUTTON" && node.textContent === "Apply formatting")) {
  fail("failed formatting must not offer Apply");
}
const stalePanel = render(fixBase("stale", false));
if (!stalePanel.textContent.includes("re-run Doctor")) fail("stale formatting state missing");
if (find(stalePanel, (node) => node.tagName === "BUTTON" && node.textContent === "Apply formatting")) {
  fail("stale formatting must not offer Apply");
}

const absentReport = JSON.parse(JSON.stringify(report()));
absentReport.state = "complete";
absentReport.diagnostics = [];
for (const tool of absentReport.tools) {
  tool.availability = { state: "absent" };
  tool.run = { state: "not-run" };
}
const absentPanel = render(
  base({ state: "tools_absent", attempt: 1, has_root: true, error: null, report: absentReport }),
);
if (!absentPanel.textContent.includes("No diagnostic tool ran")) {
  fail("all-tools-absent must say no tool ran");
}
if (absentPanel.textContent.includes("No diagnostics.")) {
  fail("all-tools-absent must not look like a clean result");
}

// Every stable GUI state from the design table must render its own message.
for (const state of [
  "idle",
  "running",
  "complete",
  "partial",
  "cancelled",
  "failed",
  "no_config_root",
  "system_root_not_supported",
  "tools_absent",
  "tool_error",
  "bad_output",
  "unsupported_output",
  "output_truncated",
  "budget_exhausted",
  "format_error",
]) {
  const rendered = render(base({ state, attempt: 1, has_root: true, error: null, report: null }));
  if (!rendered.textContent.includes(state.replaceAll("_", " "))) {
    // translated text is allowed; assert that the page did not silently use a
    // different top-level code.
    const fallback = sandbox.__t(`doctor_state_${state}`);
    if (!rendered.textContent.includes(fallback)) {
      fail(`state ${state} did not render its message`);
    }
  }
}

const noRoot = base({
  state: "no_config_root",
  attempt: 1,
  has_root: false,
  error: null,
  report: null,
});
const noRootPanel = render(noRoot);
if (!noRootPanel.textContent.includes("No user configuration root")) {
  fail("no root state message missing");
}

// A system root disables the nav entry with a truthful reason.
const system = base({
  state: "system_root_not_supported",
  attempt: 1,
  has_root: false,
  error: null,
  report: null,
});
system.step = "discover";
system.capabilities.doctor = false;
system.discovery = { ...system.discovery, kind: "flake-nixos", root: "/etc/nixos" };
sandbox.__render(system);
const doctorButton = find(
  sandbox.document.getElementById("steps"),
  (node) => node.tagName === "BUTTON" && node.textContent === "Doctor",
);
if (!doctorButton) fail("Doctor nav button missing");
if (!doctorButton.disabled) fail("Doctor must be disabled for a system root");
if (!String(doctorButton.title).includes("NixOS system roots")) {
  fail(`system-root doctor tooltip must explain the boundary, got ${doctorButton.title}`);
}

const zh = render(complete, "zh");
if (!zh.textContent.includes("诊断")) fail("zh Doctor heading missing");

console.log("doctor ok: states, tools, diagnostics, skipped files, unknowns, no controls");
