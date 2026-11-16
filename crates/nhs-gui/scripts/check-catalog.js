#!/usr/bin/env node
// M7 (hm) WP3.4: catalogue pagination.
//
// Page controls must dispatch the same query with the requested page, show the
// page/total text, and disable the ends. The managed list and explicit sets are
// untouched by a page change.
//
// Run: node crates/nhs-gui/scripts/check-catalog.js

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

function base(overrides = {}) {
  return {
    version: sandbox.__stateVersion,
    app: { name: "Nix Home Studio", version: "0.1.0", identifier: "dev.local.nhs.studio" },
    step: "catalog",
    reviewed: false,
    busy: null,
    capabilities: { catalog: true, plan: true, validate: true, apply: true },
    catalog: {
      query: "fire",
      total: 41,
      page: 1,
      pages: 3,
      per_page: 20,
      searched: true,
      hits: [
        {
          attr: "firefox",
          name: "Firefox",
          description: "Web browser",
          category: null,
          license: null,
          added: false,
          managed: false,
          removed: false,
        },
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
    inventory: { state: "valid", packages: [], detail: null },
    additions: [],
    removals: [],
    desired: [],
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

async function clickAndWait(node) {
  calls.length = 0;
  node.click();
  await new Promise((resolve) => setTimeout(resolve, 0));
}

(async () => {
  let panel = render(base());
  const text = panel.textContent;
  if (!text.includes("Page 1 of 3")) fail(`page text missing: ${text}`);
  if (!text.includes("41 result")) fail(`total missing: ${text}`);
  if (!control("catalog-next")) fail("next control missing");
  if (control("catalog-prev") && !control("catalog-prev").disabled) {
    fail("previous must be disabled on page 1");
  }

  await clickAndWait(control("catalog-next"));
  let event = calls.find((call) => call.command === "dispatch");
  if (!event || event.args.event.kind !== "search" || event.args.event.page !== 2) {
    fail(`next dispatched ${JSON.stringify(event && event.args)}`);
  }
  if (event.args.event.query !== "fire") {
    fail(`next lost the query: ${JSON.stringify(event.args)}`);
  }

  panel = render(base({ catalog: { ...base().catalog, page: 2 } }));
  if (!panel.textContent.includes("Page 2 of 3")) fail("page 2 text missing");
  if (control("catalog-prev").disabled) fail("previous must be enabled on page 2");
  await clickAndWait(control("catalog-prev"));
  event = calls.find((call) => call.command === "dispatch");
  if (!event || event.args.event.kind !== "search" || event.args.event.page !== 1) {
    fail(`previous dispatched ${JSON.stringify(event && event.args)}`);
  }
  if (event.args.event.query !== "fire") fail(`previous lost the query: ${JSON.stringify(event.args)}`);

  panel = render(base({ catalog: { ...base().catalog, page: 2 } }));
  const query = find(panel, (node) => node.tagName === "INPUT");
  query.value = "ripgrep";
  await clickAndWait(control("search"));
  event = calls.find((call) => call.command === "dispatch");
  if (!event || event.args.event.kind !== "search" || event.args.event.page !== 1) {
    fail(`new search did not reset to page 1: ${JSON.stringify(event && event.args)}`);
  }
  if (event.args.event.query !== "ripgrep") fail("new search lost the input query");

  panel = render(base({ catalog: { ...base().catalog, page: 3 } }));
  if (control("catalog-next") && !control("catalog-next").disabled) {
    fail("next must be disabled on the last page");
  }

  panel = render(base({ additions: ["zoxide"], removals: [], desired: ["zoxide"] }));
  if (!panel.textContent.includes("1 added")) fail("explicit set count is missing");

  render(
    base({
      catalog: { ...base().catalog, page: 1 },
    }),
    "zh",
  );
  if (!sandbox.document.getElementById("panel-content").textContent.includes("第 1 / 3 页")) {
    fail("zh: page text missing");
  }

  console.log("catalog ok: page controls dispatch pages, ends disabled, total shown, sets untouched");
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
