// The whole UI: ask Rust for state, render it, send events back.
//
// Contract: `state` is read-only, `dispatch` is the only way anything changes, and
// the front end never decides *whether* an action is allowed — it only reflects the
// capabilities and refusals the backend reports. Focus is restored across renders
// by stable `data-focus` keys, the same pattern verified in the M6.2 prototype.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const STATE_VERSION = 9;

// What this build of the window can draw. The backend advertises every capability
// it implements (catalog, plan, validate, apply); a screen is only reachable once
// its rendering exists, so the two facts are kept apart on purpose.
const RENDERED = new Set(["discover", "catalog", "plan", "validation", "confirm", "log", "history", "flake", "doctor", "migration"]);

const STEPS = [
  { id: "discover", key: "nav_discover", capability: null },
  { id: "catalog", key: "nav_catalog", capability: "catalog" },
  { id: "plan", key: "nav_plan", capability: "plan" },
  { id: "validation", key: "nav_validation", capability: "validate" },
  { id: "confirm", key: "nav_confirm", capability: "apply" },
  { id: "log", key: "nav_log", capability: "apply" },
  { id: "history", key: "nav_history", capability: "catalog" },
  { id: "flake", key: "nav_flake", capability: "flake" },
  { id: "doctor", key: "nav_doctor", capability: "doctor" },
  { id: "migration", key: "nav_migration", capability: "migration" },
];

let last = null;
let busy = false;
let migrationSourcePath = "";

function el(tag, props = {}, children = []) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    // `aria-*` are attributes, not DOM properties: assigning the property does
    // nothing, so a label written that way never reaches the accessibility tree.
    if (key.startsWith("aria-") || key === "scope") node.setAttribute(key, value);
    else node[key] = value;
  }
  for (const child of children) node.append(child);
  return node;
}

function focusKey(node, key) {
  node.dataset.focus = key;
  return node;
}

function isTextControl(node) {
  return node instanceof HTMLInputElement && typeof node.selectionStart === "number";
}

function captureFocus() {
  const active = document.activeElement;
  if (!active || active === document.body || !active.dataset) return null;
  const key = active.dataset.focus || null;
  if (!key) return null;
  return {
    key,
    start: isTextControl(active) ? active.selectionStart : null,
    end: isTextControl(active) ? active.selectionEnd : null,
  };
}

function screenTitle() {
  const heading = document.getElementById("screen-title");
  if (heading) heading.focus();
}

// The `<main>` landmark is the fallback when a screen has no heading yet. It
// carries `tabindex="-1"` so programmatic focus works without adding it to the
// Tab order.
function skipToContent() {
  const heading = document.getElementById("screen-title");
  if (heading) {
    heading.focus();
    return;
  }
  const main = document.getElementById("main-content");
  if (main) main.focus();
}

function wireSkipLink() {
  const skip = document.getElementById("skip-to-content");
  if (!skip) return;
  skip.addEventListener("click", (event) => {
    event.preventDefault();
    skipToContent();
  });
}

function neighbourFocus(key) {
  const all = [...document.querySelectorAll("[data-focus]")];
  const index = all.findIndex((node) => node.dataset.focus === key);
  if (index < 0) return false;
  for (let offset = 1; offset < all.length; offset += 1) {
    const after = all[index + offset];
    if (after && !after.disabled && after.offsetParent !== null) {
      after.focus();
      return true;
    }
    const before = all[index - offset];
    if (before && !before.disabled && before.offsetParent !== null) {
      before.focus();
      return true;
    }
  }
  return false;
}

function restoreFocus(previous, previousStep, state) {
  if (!previous) return;
  if (previousStep !== state.step) {
    screenTitle();
    return;
  }
  const target = document.querySelector(`[data-focus="${CSS.escape(previous.key)}"]`);
  if (target && !target.disabled) {
    target.focus();
    if (isTextControl(target) && previous.start !== null) {
      const end = previous.end === null ? previous.start : previous.end;
      target.setSelectionRange(previous.start, end);
    }
    return;
  }
  if (previousStep !== state.step || !target) {
    screenTitle();
    return;
  }
  if (!neighbourFocus(previous.key)) screenTitle();
}

function showFatal(error) {
  const panel = document.getElementById("panel-content");
  if (!panel) return;
  panel.replaceChildren(renderError(error));
}

// Translate by stable code; fall back to the backend's English sentence only when
// this build has no translation for that code.
function translated(key, fallback) {
  const text = t(key);
  return text === key ? fallback : text;
}

function errorCopy(error) {
  const code = error && error.code ? error.code : "unknown";
  return {
    code,
    message: translated(`error_${code}`, (error && error.message) || String(error)),
    hint: translated(`error_${code}_hint`, (error && error.hint) || ""),
  };
}

// `not_available` carries a stable detail key: an action name, or `step:<id>`.
function detailText(detail) {
  if (!detail) return "";
  if (detail.startsWith("step:")) {
    const step = detail.slice("step:".length);
    return translated(`nav_${step}`, step);
  }
  return translated(`action_${detail}`, detail);
}

function renderError(error) {
  const copy = errorCopy(error);
  // A refusal carries a stable state-machine code; its explanation is the same
  // readiness text the UI already shows next to the disabled control.
  const detail =
    error && error.code === "refused" && error.detail
      ? translated(`readiness_${error.detail}`, error.detail)
      : detailText(error && error.detail);
  const box = el("div", { className: "notice error" }, [
    el("h3", { textContent: t("error_title") }),
    el("p", { textContent: detail ? `${copy.message} (${detail})` : copy.message }),
  ]);
  // A refused action must be announced, not just drawn above the fold.
  box.setAttribute("role", "alert");
  if (copy.hint) {
    box.append(el("p", { className: "muted", textContent: `${t("error_hint")}: ${copy.hint}` }));
  }
  box.append(
    el("p", {
      className: "muted",
      textContent: `${t("error_code")}: ${copy.code}`,
    }),
  );
  // Raw text from the operating system, if any, is shown as-is.
  const raw = error && error.code === "internal" ? error.detail : null;
  if (raw) box.append(el("p", { className: "path", textContent: raw }));
  return box;
}

function nav(state) {
  const nav = document.getElementById("steps");
  nav.replaceChildren();
  nav.setAttribute("aria-label", t("nav_label"));
  for (const step of STEPS) {
    const implemented =
      step.capability === null || Boolean(state.capabilities[step.capability]);
    // Confirmation is gated by the backend's readiness, not by a local rule:
    // `readiness === null` means the ticket is available right now.
    const gated = step.id === "confirm" ? state.readiness !== null : false;
    const rendered = RENDERED.has(step.id) && !gated;
    const button = focusKey(
      el("button", {
        type: "button",
        textContent: t(step.key),
        disabled: !implemented || !rendered,
      }),
      `nav:${step.id}`,
    );
    // A missing flake capability means this layout has no flake root, not that
    // the screen is unimplemented. Say the true reason.
    if (!implemented) {
      button.title =
        step.id === "flake"
          ? t("flake_unavailable")
          : step.id === "doctor"
            ? state.discovery && state.discovery.kind === "flake-nixos"
              ? t("doctor_unavailable_system")
              : t("doctor_unavailable")
            : t("nav_locked");
    }
    else if (!rendered) button.title = t("nav_not_rendered");
    if (state.step === step.id) button.setAttribute("aria-current", "step");
    button.addEventListener("click", () => {
      // History is a report, not just a screen: entering it must load the two
      // lists, otherwise a restart shows "Loading…" forever.
      if (step.id === "history") dispatch({ kind: "history" });
      else if (step.id === "flake") dispatch({ kind: "flake" });
      else if (step.id === "doctor") dispatch({ kind: "doctor" });
      else dispatch({ kind: "step", step: step.id });
    });
    nav.append(button);
  }
}

function render(state) {
  if (!state || state.version !== STATE_VERSION) {
    showFatal({
      code: "state_version",
      message: `The interface expects state version ${STATE_VERSION}, the application sent ${
        state && state.version
      }.`,
      hint: "Update the application and the interface together.",
    });
    return;
  }
  // The fields are part of version 5; older fixture states in tests may omit
  // them, and an empty set is the honest default (nothing explicit).
  state = {
    ...state,
    additions: state.additions || [],
    removals: state.removals || [],
    desired: state.desired || [],
    notices: state.notices || [],
    flake: state.flake || null,
    doctor: state.doctor || null,
    doctor_fix: state.doctor_fix || null,
    migration: state.migration || null,
  };

  const previous = captureFocus();
  const previousStep = last ? last.step : null;
  const wasBusy = last && last.busy ? last.busy.kind : null;
  last = state;

  document.getElementById("app-title").textContent = t("app_title");
  document.getElementById("app-version").textContent = `v${state.app.version}`;
  const lang = document.getElementById("lang");
  lang.textContent = t("language");
  lang.setAttribute("aria-label", t("language_label"));
  focusKey(lang, "lang");
  const skip = document.getElementById("skip-to-content");
  if (skip) skip.textContent = t("skip_to_content");
  lang.onclick = () => {
    toggleLanguage();
    render(last);
  };

  nav(state);

  const content = document.getElementById("panel-content");
  content.replaceChildren();
  if (state.busy) content.setAttribute("aria-busy", "true");
  else content.removeAttribute("aria-busy");
  renderContent(state, content);

  const heading = content.querySelector("h2");
  if (heading) {
    heading.id = "screen-title";
    heading.tabIndex = -1;
    focusKey(heading, "screen-title");
  }

  const actions = document.getElementById("actions");
  actions.replaceChildren();
  if (state.busy) {
    // While a job runs only cancellation is accepted; the backend refuses
    // anything else with `busy`. Applies cannot be interrupted, so no button is
    // offered for them rather than one that would fail.
    if (state.busy.kind !== "apply" && state.busy.kind !== "doctor_fix_apply") {
      actions.append(
        focusKey(
          el("button", {
            className: "ghost",
            type: "button",
            textContent: t("cancel_running"),
            onclick: () => cancelRunning(),
          }),
          "cancel",
        ),
      );
    }
  } else if (state.step === "discover") {
    const refresh = focusKey(
      el("button", {
        className: "action",
        type: "button",
        textContent: busy ? t("retrying") : t("refresh"),
        onclick: () => dispatch({ kind: "discover" }),
      }),
      "refresh",
    );
    actions.append(refresh);
  } else if (state.step === "catalog") {
    const changed = state.additions.length + state.removals.length;
    const editing = packageEditingAllowed(state);
    const plan = focusKey(
      el("button", {
        className: "action",
        type: "button",
        textContent: t("build_plan", { n: state.desired.length }),
        // A plan needs either an explicit change; without a readable inventory
        // there is no ownership to change, so the gate stays closed.
        disabled: changed === 0 || !editing,
        onclick: () => dispatch({ kind: "plan" }),
      }),
      "plan",
    );
    actions.append(plan);
    if (!editing) {
      actions.append(el("span", { className: "muted", textContent: t("package_locked") }));
    } else if (changed === 0) {
      actions.append(el("span", { className: "muted", textContent: t("no_selection") }));
    }
  } else if (state.step === "confirm") {
    const apply = focusKey(
      el("button", {
        className: "action",
        type: "button",
        textContent: t("apply_build_only"),
        onclick: () => dispatch({ kind: "apply" }),
      }),
      "apply",
    );
    const cancel = focusKey(
      el("button", {
        className: "ghost",
        type: "button",
        textContent: t("cancel_apply"),
        onclick: () => dispatch({ kind: "cancel" }),
      }),
      "cancel-apply",
    );
    actions.append(apply, cancel);
  } else if (state.step === "doctor") {
    const available = Boolean(state.capabilities && state.capabilities.doctor);
    actions.append(
      focusKey(
        el("button", {
          className: "action",
          type: "button",
          textContent: t("doctor_check"),
          disabled: !available,
          onclick: () => dispatch({ kind: "doctor" }),
        }),
        "doctor-check",
      ),
    );
    if (!available) {
      actions.append(el("span", { className: "muted", textContent: t("doctor_unavailable") }));
    }
  } else if (state.step === "log") {
    actions.append(
      focusKey(
        el("button", {
          className: "action",
          type: "button",
          textContent: t("history_button"),
          onclick: () => dispatch({ kind: "history" }),
        }),
        "history",
      ),
    );
  } else if (state.step === "plan") {
    const reviewed = focusKey(
      el("input", { type: "checkbox", checked: state.reviewed, id: "reviewed" }),
      "reviewed",
    );
    reviewed.addEventListener("change", () => dispatch({ kind: "reviewed" }));
    actions.append(
      el("div", { className: "row" }, [
        reviewed,
        el("label", { htmlFor: "reviewed", textContent: t("reviewed") }),
      ]),
    );
    const validate = focusKey(
      el("button", {
        className: "action",
        type: "button",
        textContent: t("validate"),
        disabled: !state.reviewed,
        onclick: () => dispatch({ kind: "validate" }),
      }),
      "validate",
    );
    actions.append(validate);
  }

  const mode = state.busy
    ? t("busy_running", { kind: translated(`action_${state.busy.kind}`, state.busy.kind) })
    : state.readiness
      ? translated(`readiness_${state.readiness.code}`, state.readiness.message)
      : t("footer_ready");
  document.getElementById("status").textContent = t("footer", {
    step: t(`step_${state.step}`) || state.step,
    selected: state.desired.length,
    mode,
  });

  restoreFocus(previous, previousStep, state);

  // A finished validation replaces the running text with a result. Move focus
  // to it so the result is read out; the user started the job, so this is not a
  // surprise focus grab.
  if (wasBusy === "validation" && !state.busy && state.validation) {
    const result = document.getElementById("validation-result");
    if (result) result.focus();
  }
}

function factRow(label, value) {
  const row = el("tr", {}, [
    el("th", { textContent: label, scope: "row" }),
    el("td", {}, [value]),
  ]);
  return row;
}

function renderContent(state, panel) {
  switch (state.step) {
    case "catalog":
      renderCatalog(state, panel);
      return;
    case "plan":
      renderPlan(state, panel);
      return;
    case "validation":
      renderValidation(state, panel);
      return;
    case "confirm":
      renderConfirm(state, panel);
      return;
    case "log":
      renderLog(state, panel);
      return;
    case "history":
      renderHistory(state, panel);
      return;
    case "flake":
      renderFlake(state, panel);
      return;
    case "doctor":
      renderDoctor(state, panel);
      return;
    case "migration":
      renderMigration(state, panel);
      return;
    default:
      renderDiscover(state, panel);
  }
}

// Add and Remove need an editable layout and a readable inventory. A pending,
// missing or invalid read is not "no packages yet", so the window offers no
// action until it knows what NHS owns.
function packageEditingAllowed(state) {
  const discovery = state.discovery;
  if (!discovery || !discovery.editable) return false;
  return !!state.inventory && state.inventory.state !== "invalid";
}

function renderNotices(state, panel) {
  const notices = state.notices || [];
  if (notices.length === 0) return;
  panel.append(el("h3", { textContent: t("notices_heading") }));
  const list = el("ul", { className: "notices", "aria-label": t("notices_heading") });
  for (const notice of notices) {
    const related = (notice.related_attrs || []).join(", ");
    list.append(
      el("li", {
        textContent: t(`notice_${notice.code}`, {
          attr: notice.attr,
          name: notice.name || notice.attr,
          related,
        }),
      }),
    );
  }
  panel.append(list);
}

// Read-only list of the packages the NHS sidecar says it manages.
// Rendered before search results so it stays put when the query changes.
function renderInventory(state, panel) {
  const inventory = state.inventory;
  if (!inventory) {
    // Editing is locked until a read completes. Keep a direct way to ask for
    // one, including after an apply whose fresh read produced nothing.
    if (state.discovery && state.discovery.editable) {
      panel.append(
        el("p", { className: "muted", textContent: t("inventory_unavailable_hint") }),
        el("div", { className: "panel-actions-inline" }, [
          focusKey(
            el("button", {
              className: "ghost",
              type: "button",
              textContent: t("inventory_recheck"),
              onclick: () => dispatch({ kind: "discover" }),
            }),
            "inventory-recheck",
          ),
        ]),
      );
    }
    return;
  }
  panel.append(el("h3", { textContent: t("inventory_heading") }));
  if (inventory.state === "invalid") {
    const box = el("div", { className: "notice error" }, [
      el("h3", { textContent: t("inventory_invalid_title") }),
      el("p", { textContent: t("inventory_invalid_desc") }),
    ]);
    if (inventory.detail) {
      box.append(el("p", { className: "muted", textContent: inventory.detail }));
    }
    const recheck = focusKey(
      el("button", {
        className: "action",
        type: "button",
        textContent: t("inventory_recheck"),
        onclick: () => dispatch({ kind: "discover" }),
      }),
      "inventory-recheck",
    );
    box.append(el("div", { className: "panel-actions-inline" }, [recheck]));
    // A read failure is a state the user must act on, not a quiet line.
    box.setAttribute("role", "alert");
    panel.append(box);
    return;
  }
  if (inventory.packages.length === 0) {
    panel.append(
      el("p", {
        className: "muted",
        textContent: t(inventory.state === "absent" ? "inventory_absent" : "inventory_empty"),
      }),
    );
  } else {
    panel.append(
      el("p", { textContent: t("inventory_count", { n: inventory.packages.length }) }),
    );
    panel.append(el("p", { className: "muted", textContent: t("inventory_remove_note") }));
    const removed = new Set(state.removals || []);
    const list = el("ul", { className: "managed", "aria-label": t("inventory_heading") });
    for (const attr of inventory.packages) {
      const isRemoved = removed.has(attr);
      const row = el("li", { className: isRemoved ? "managed-row removed" : "managed-row" }, [
        el("span", { textContent: attr }),
        el("span", {
          className: "muted",
          textContent: isRemoved ? t("package_removed") : "",
        }),
      ]);
      const button = focusKey(
        el("button", {
          className: isRemoved ? "ghost" : "action",
          type: "button",
          textContent: isRemoved ? t("package_restore") : t("package_remove"),
          onclick: () =>
            dispatch(
              isRemoved
                ? { kind: "add", attr }
                : { kind: "remove", attr },
            ),
        }),
        isRemoved ? `restore:${attr}` : `remove:${attr}`,
      );
      row.append(button);
      list.append(row);
    }
    panel.append(list);
    if (state.additions.length + state.removals.length > 0) {
      panel.append(
        el("p", { className: "muted", textContent: t("desired_count", { n: state.desired.length }) }),
      );
    }
  }
  // A re-read is how an explicit removal is reconciled after the sidecar was
  // edited elsewhere, so it stays reachable without leaving the catalogue.
  panel.append(
    el("div", { className: "panel-actions-inline" }, [
      focusKey(
        el("button", {
          className: "ghost",
          type: "button",
          textContent: t("inventory_recheck"),
          onclick: () => dispatch({ kind: "discover" }),
        }),
        "inventory-recheck",
      ),
    ]),
  );
}

function renderCatalog(state, panel) {
  panel.append(el("h2", { textContent: t("catalog_heading") }));

  const input = focusKey(
    el("input", {
      type: "search",
      placeholder: t("search_placeholder"),
      value: state.catalog.query,
      "aria-label": t("search_placeholder"),
    }),
    "query",
  );
  const submit = () => dispatch({ kind: "search", query: input.value, page: 1 });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") submit();
  });
  panel.append(
    el("div", { className: "row" }, [
      input,
      focusKey(
        el("button", {
          className: "action",
          type: "button",
          textContent: t("search"),
          onclick: submit,
        }),
        "search",
      ),
    ]),
  );
  panel.append(el("p", { className: "muted", textContent: t("search_hint") }));

  renderInventory(state, panel);
  renderNotices(state, panel);

  if (!state.catalog.searched) return;

  if (state.catalog.hits.length === 0) {
    panel.append(el("p", { textContent: t("no_matches") }));
    return;
  }

  const table = el("table", {
    className: "hits",
    "aria-label": t("catalog_heading"),
  }, [
    el("thead", {}, [
      el("tr", {}, [
        el("th", { textContent: t("package_action"), scope: "col" }),
        el("th", { textContent: t("catalog_heading"), scope: "col" }),
        el("th", { textContent: t("licence"), scope: "col" }),
      ]),
    ]),
  ]);
  const body = el("tbody");
  // No readable inventory means no ownership to change: the table still shows
  // what the catalogue has, but the action cell carries no control.
  const editing = packageEditingAllowed(state);
  for (const hit of state.catalog.hits) {
    // Add and Remove are different operations. An added candidate is undone
    // with a Remove event, which drops the addition; no toggle event exists.
    // A managed candidate has no Add control: the app would recognise it as a
    // no-op and still invalidate the plan, so the state is shown instead. A
    // removed candidate is restored with an Add event, which cancels the
    // removal without creating an addition.
    let action;
    if (!editing) {
      action = el("span", { className: "muted", textContent: t("package_locked_short") });
    } else if (hit.removed) {
      action = focusKey(
        el("button", {
          className: "ghost",
          type: "button",
          textContent: t("package_restore"),
          onclick: () => dispatch({ kind: "add", attr: hit.attr }),
        }),
        `catalog-restore:${hit.attr}`,
      );
    } else if (hit.managed) {
      action = el("span", { className: "muted", textContent: t("package_managed") });
    } else {
      action = focusKey(
        el("button", {
          className: hit.added ? "ghost" : "action",
          type: "button",
          textContent: hit.added ? t("package_undo_add") : t("package_add"),
          onclick: () =>
            dispatch(
              hit.added
                ? { kind: "remove", attr: hit.attr }
                : { kind: "add", attr: hit.attr },
            ),
        }),
        hit.added ? `undo-add:${hit.attr}` : `add:${hit.attr}`,
      );
    }
    body.append(
      el("tr", {}, [
        el("td", {}, [action]),
        el("td", {}, [
          el("span", { textContent: hit.name }),
          el("div", {
            className: "muted",
            textContent: `${hit.description} · ${hit.category || t("uncategorised")}`,
          }),
        ]),
        el("td", { textContent: hit.license || t("licence_unknown") }),
      ]),
    );
  }
  table.append(body);
  panel.append(table);

  const page = state.catalog.page || 1;
  const pages = state.catalog.pages || 1;
  const total = state.catalog.total || 0;
  panel.append(
    el("p", {
      className: "muted",
      textContent: t("catalog_page", { page, pages, total }),
    }),
  );
  if (pages > 1) {
    panel.append(
      el("div", { className: "row" }, [
        focusKey(
          el("button", {
            className: "ghost",
            type: "button",
            textContent: t("catalog_prev"),
            disabled: page <= 1,
            onclick: () =>
              dispatch({ kind: "search", query: state.catalog.query, page: page - 1 }),
          }),
          "catalog-prev",
        ),
        focusKey(
          el("button", {
            className: "ghost",
            type: "button",
            textContent: t("catalog_next"),
            disabled: page >= pages,
            onclick: () =>
              dispatch({ kind: "search", query: state.catalog.query, page: page + 1 }),
          }),
          "catalog-next",
        ),
      ]),
    );
  }

  panel.append(
    el("p", {
      className: "muted",
      textContent: t("changes_count", {
        a: state.additions.length,
        r: state.removals.length,
      }),
    }),
  );
}

const DIFF_LIMIT = 2000;

function renderPlan(state, panel) {
  panel.append(el("h2", { textContent: t("plan_heading") }));

  if (!state.plan) {
    panel.append(el("p", { className: "muted", textContent: t("no_plan") }));
    return;
  }
  if (state.plan.state === "pending") {
    panel.append(el("p", { textContent: t("plan_pending") }));
    return;
  }
  if (state.plan.state === "failed") {
    const error = state.plan.error;
    const box = el("div", { className: "notice error" }, [
      el("h3", { textContent: t("plan_failed_title") }),
    ]);
    if (error) {
      box.append(
        el("p", {
          textContent: translated(`plan_error_${error.code}`, t("plan_failed_desc")),
        }),
      );
      box.append(el("p", { className: "muted", textContent: error.detail }));
    } else {
      box.append(el("p", { textContent: t("plan_failed_desc") }));
    }
    box.setAttribute("role", "alert");
    panel.append(box);
    return;
  }

  for (const file of state.plan.files) {
    if (file.noop) continue;
    panel.append(
      el("h3", {
        textContent: `${file.path} (${file.kind}, +${file.added} −${file.removed})`,
      }),
    );
    const lines = file.diff.split("\n");
    if (lines.length > DIFF_LIMIT) {
      // Collapsed by default: a single huge file must not bury the actions or
      // the rest of the plan. <details> only hides the content — it is always
      // complete, so expanding shows the whole diff, not a prefix.
      const details = el("details", {}, [
        el("summary", { textContent: t("show_diff", { n: lines.length }) }),
        el("p", { className: "muted", textContent: t("folded_note", { n: lines.length }) }),
      ]);
      details.append(el("pre", { className: "diff", textContent: file.diff }));
      panel.append(details);
    } else {
      panel.append(el("pre", { className: "diff", textContent: file.diff }));
    }
  }

  panel.append(
    el("p", {
      className: "muted",
      textContent: t("plan_backup_note"),
    }),
  );

  for (const note of state.plan.notes) {
    panel.append(el("p", { className: "muted", textContent: `${t("note")}: ${note}` }));
  }
}

const LOG_TAIL = 200;

function renderLogLines(state, panel) {
  panel.append(el("h3", { textContent: t("validation_log") }));
  const lines = state.log.lines;
  if (lines.length === 0) {
    panel.append(el("p", { className: "muted", textContent: t("empty_log") }));
    return;
  }
  const shown = lines.slice(-LOG_TAIL);
  if (shown.length !== lines.length) {
    panel.append(
      el("p", {
        className: "muted",
        textContent: t("validation_log_tail", {
          shown: shown.length,
          total: lines.length,
        }),
      }),
    );
  }
  panel.append(
    el("pre", {
      className: "log",
      textContent: shown.map((line) => `[${line.stream}] ${line.text}`).join("\n"),
    }),
  );
}

function validationLocationStep(report, discovery) {
  if (!report.location) return null;
  const location = report.location;
  const root = discovery && discovery.root ? discovery.root.replace(/\/+$/, "") : null;
  if (root && (location === root || location.startsWith(`${root}/`))) {
    return { key: "validation_next_step", location };
  }

  if (report.scratch) {
    const scratch = report.scratch.replace(/\/+$/, "");
    const copyRoot = scratch.endsWith("/root") ? scratch : `${scratch}/root`;
    if (location.startsWith(`${copyRoot}/`)) {
      if (root) {
        return {
          key: "validation_next_step",
          location: `${root}/${location.slice(copyRoot.length + 1)}`,
        };
      }
      return { key: "validation_next_step_copy", location };
    }
    if (location.startsWith(`${scratch}/`)) {
      return { key: "validation_next_step_copy", location };
    }
  }
  return { key: "validation_next_step_outside", location };
}

function renderValidation(state, panel) {
  panel.append(el("h2", { textContent: t("validation_heading") }));

  if (state.busy && state.busy.kind === "validation") {
    panel.append(el("p", { textContent: t("validation_running") }));
    renderLogLines(state, panel);
    return;
  }

  if (!state.validation) {
    panel.append(el("p", { className: "muted", textContent: t("not_validated") }));
    return;
  }

  const report = state.validation;
  // Focusable result container: the worker finishing moves focus here so the
  // outcome is announced.
  const result = el("div", { id: "validation-result", tabIndex: -1 });
  result.append(
    el("p", {
      className: "muted",
      textContent: `${t("validation_command")}: ${report.command} · ${report.millis} ms`,
    }),
  );

  if (report.success) {
    result.append(
      el("div", { className: "notice ok" }, [
        el("p", { textContent: t("validation_success") }),
      ]),
    );
    result.append(el("p", { className: "muted", textContent: t("validation_next") }));
    panel.append(result);
    renderLogLines(state, panel);
    return;
  }

  // Diagnosis codes are stable kebab-case strings from core; translate by code
  // and keep the engine's summary as raw detail.
  const code = report.kind ? report.kind.code.replaceAll("-", "_") : "unknown";
  const label = translated(`diagnosis_${code}`, report.kind ? report.kind.label : "");
  const hint = translated(`diagnosis_${code}_hint`, report.hint || "");

  const block = el("div", { className: "notice error" }, [
    el("h3", { textContent: t("validation_failed_title") }),
    el("p", { textContent: label }),
  ]);
  if (report.summary) {
    block.append(el("p", { className: "path", textContent: report.summary }));
  }
  if (hint) {
    block.append(el("p", { textContent: `${t("validation_hint")}: ${hint}` }));
  }
  if (report.location) {
    const step = validationLocationStep(report, state.discovery);
    block.append(
      el("p", { className: "muted", textContent: `${t("validation_location")}: ${report.location}` }),
    );
    block.append(
      el("p", {
        textContent: t(step.key, { location: step.location }),
      }),
    );
  }
  if (report.scratch) {
    block.append(
      el("p", { className: "muted", textContent: `${t("validation_scratch")}: ${report.scratch}` }),
    );
  }
  result.append(block);
  panel.append(result);
  renderLog(state, panel);
}

function renderConfirm(state, panel) {
  panel.append(el("h2", { textContent: t("confirm_heading") }));
  panel.append(el("div", { className: "notice warn" }, [
    el("p", { textContent: t("confirm_warning") }),
  ]));

  panel.append(el("h3", { textContent: t("files_changed") }));
  if (state.plan) {
    const list = el("ul", { className: "paths" });
    for (const file of state.plan.files) {
      if (file.noop) continue;
      list.append(el("li", { className: "path", textContent: `${file.path} (${file.kind})` }));
    }
    panel.append(list);
  }
}

function renderLog(state, panel) {
  panel.append(el("h2", { textContent: t("log_heading") }));
  if (state.log.status) {
    panel.append(el("p", { textContent: state.log.status }));
  }
  if (state.apply.state === "applied") {
    panel.append(
      el("div", { className: "notice ok" }, [
        el("p", {
          textContent: t("applied_snapshot", {
            snapshot: state.apply.snapshot,
            n: state.apply.written.length,
          }),
        }),
      ]),
    );
  } else if (state.apply.state === "failed") {
    panel.append(
      el("div", { className: "notice error" }, [
        el("h3", { textContent: t("apply_failed") }),
        el("p", { className: "path", textContent: state.apply.message || "" }),
      ]),
    );
  }
  renderLogLines(state, panel);
}

function factStateLabel(value) {
  if (typeof value === "string") return value;
  if (value && typeof value === "object") {
    return Object.keys(value)[0] || "unknown";
  }
  return "unknown";
}

function fileStateLabel(value) {
  const label = factStateLabel(value);
  if (value && typeof value === "object" && value.malformed && value.malformed.line) {
    return `${label}:${value.malformed.line}`;
  }
  return label;
}

function flakeUnknowns(flake) {
  const all = [
    ...(flake.unknowns || []),
    ...(flake.home_manager?.unknowns || []),
    ...(flake.nixos?.unknowns || []),
    ...(flake.inputs || []).flatMap((input) => input.unknowns || []),
  ];
  const seen = new Set();
  return all.filter((unknown) => {
    const key = `${unknown.code}|${unknown.scope}|${unknown.detail}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

function doctorAvailability(availability) {
  if (!availability || availability.state === "absent") return t("doctor_tool_absent");
  if (availability.state === "unreadable") {
    return t("doctor_tool_unreadable", { detail: availability.detail || "" });
  }
  if (availability.state === "found") {
    return t("doctor_tool_found", { path: availability.path || "?" });
  }
  return t("doctor_unknown_value");
}

function doctorVersion(version) {
  if (!version || version === "unknown") return t("doctor_version_unknown");
  if (version.known !== undefined) return t("doctor_version_known", { version: version.known });
  if (version.unsupported !== undefined) {
    return t("doctor_version_unsupported", { detail: version.unsupported });
  }
  return t("doctor_unknown_value");
}

function doctorRun(run) {
  if (!run) return t("doctor_run_not_run");
  switch (run.state) {
    case "not-run": return t("doctor_run_not_run");
    case "clean": return t("doctor_run_clean");
    case "findings": return t("doctor_run_findings");
    case "skipped": return t("doctor_run_skipped", { code: run.code || "skipped" });
    case "tool-error": return t("doctor_run_error", { code: run.code || "tool_error" });
    case "cancelled": return t("doctor_run_cancelled");
    case "timed-out": return t("doctor_run_timed_out");
    case "unsupported-output": return t("doctor_run_unsupported");
    default: return t("doctor_unknown_value");
  }
}

function doctorFile(file) {
  if (!file || !file.state) return "";
  const state = file.state.state;
  if (state === "checked") return null;
  if (state === "skipped") {
    return t("doctor_file_skip", {
      path: file.path,
      code: file.state.code || "skipped",
      detail: file.state.detail || "",
    });
  }
  if (state === "unreadable") {
    return t("doctor_file_unreadable", { path: file.path, detail: file.state.detail || "" });
  }
  return t("doctor_unknown_value");
}

function doctorNoToolRan(report) {
  const runnable = (report.tools || []).filter((tool) =>
    tool.id === "nixfmt" || tool.id === "statix" || tool.id === "deadnix",
  );
  if (runnable.length === 0) return true;
  return runnable.every(
    (tool) =>
      (tool.availability && tool.availability.state === "absent") ||
      (tool.run && tool.run.state === "not-run"),
  );
}

function renderDoctorFix(state, panel) {
  const fix = state.doctor_fix;
  if (!fix) return;
  panel.append(el("h3", { textContent: t("doctor_fix_heading") }));
  panel.append(
    el("p", {
      className: "muted",
      textContent: translated(`doctor_fix_state_${fix.state}`, fix.state),
    }),
  );
  if (fix.file) {
    panel.append(el("p", { className: "path", textContent: t("doctor_fix_file", { file: fix.file }) }));
  }
  if (fix.error) {
    panel.append(el("p", { className: "notice error", textContent: fix.error }));
  }
  if (fix.state === "stale") {
    panel.append(el("p", { textContent: t("doctor_fix_stale") }));
  }
  if (fix.state === "validation_unavailable") {
    panel.append(el("p", { textContent: t("doctor_fix_validation_unavailable") }));
  }
  if (fix.plan && fix.plan.files) {
    for (const file of fix.plan.files) {
      if (file.noop) continue;
      panel.append(el("p", { className: "path", textContent: `${file.path} (${file.kind})` }));
      if (file.diff) panel.append(el("pre", { className: "path", textContent: file.diff }));
    }
    const reviewed = focusKey(
      el("input", {
        type: "checkbox",
        checked: fix.reviewed,
        disabled: fix.state !== "ready",
        id: "doctor-fix-reviewed",
      }),
      "doctor-fix-reviewed",
    );
    reviewed.addEventListener("change", () => dispatch({ kind: "doctor_fix_reviewed" }));
    panel.append(
      el("div", { className: "row" }, [
        reviewed,
        el("label", { htmlFor: "doctor-fix-reviewed", textContent: t("doctor_fix_review") }),
      ]),
    );
    if (fix.state === "ready") {
      panel.append(
        focusKey(
          el("button", {
            className: "action",
            type: "button",
            textContent: t("doctor_fix_validate"),
            disabled: !fix.reviewed,
            onclick: () => dispatch({ kind: "doctor_fix_validate" }),
          }),
          "doctor-fix-validate",
        ),
      );
    }
    if (fix.state === "validated") {
      panel.append(
        focusKey(
          el("button", {
            className: "action",
            type: "button",
            textContent: t("doctor_fix_apply"),
            disabled: !fix.reviewed,
            onclick: () => dispatch({ kind: "doctor_fix_apply" }),
          }),
          "doctor-fix-apply",
        ),
      );
    }
  }
  if (fix.validation) {
    const validation = fix.validation;
    panel.append(el("h3", { textContent: t("doctor_fix_validation") }));
    panel.append(
      el("p", {
        textContent: validation.success
          ? t("doctor_fix_state_validated")
          : t("doctor_fix_validation_failed"),
      }),
    );
    if (validation.command) {
      panel.append(el("p", { className: "path", textContent: validation.command }));
    }
    if (validation.summary) {
      panel.append(el("p", { className: "path", textContent: validation.summary }));
    }
  }
  if (fix.state === "applied") {
    panel.append(el("p", { textContent: t("doctor_fix_applied") }));
  }
}

function renderDoctor(state, panel) {
  panel.append(el("h2", { textContent: t("doctor_heading") }));
  const doctor = state.doctor;
  const status = doctor ? doctor.state : "idle";
  panel.append(
    el("p", {
      className: "muted",
      textContent: translated(`doctor_state_${status}`, status),
    }),
  );
  if (!state.capabilities || !state.capabilities.doctor) {
    panel.append(el("p", { className: "muted", textContent: t("doctor_unavailable") }));
    return;
  }
  if (doctor && doctor.error) {
    panel.append(el("p", { className: "path", textContent: doctor.error }));
  }
  const report = doctor && doctor.report;
  if (!report) {
    panel.append(el("p", { className: "muted", textContent: t("doctor_no_report") }));
    renderDoctorFix(state, panel);
    return;
  }
  panel.append(el("p", { className: "path", textContent: t("doctor_root", { root: report.root }) }));

  panel.append(el("h3", { textContent: t("doctor_tools") }));
  const tools = el("ul", { className: "paths" });
  for (const tool of report.tools || []) {
    tools.append(
      el("li", {
        textContent: t("doctor_tool_line", {
          name: tool.id,
          availability: doctorAvailability(tool.availability),
          version: doctorVersion(tool.availability && tool.availability.version),
          run: doctorRun(tool.run),
        }),
      }),
    );
  }
  panel.append(tools);

  const skipped = (report.files || []).map(doctorFile).filter((line) => line !== null);
  if (skipped.length > 0) {
    panel.append(el("h3", { textContent: t("doctor_files") }));
    const list = el("ul", { className: "paths" });
    for (const line of skipped) list.append(el("li", { className: "path", textContent: line }));
    panel.append(list);
  }

  panel.append(el("h3", { textContent: t("doctor_diagnostics") }));
  if (!report.diagnostics || report.diagnostics.length === 0) {
    panel.append(
      el("p", {
        className: "muted",
        textContent: doctorNoToolRan(report) ? t("doctor_no_tool_ran") : t("doctor_no_diagnostics"),
      }),
    );
  } else {
    const diagnostics = el("ul", { className: "paths" });
    for (const diagnostic of report.diagnostics) {
      const location = diagnostic.line
        ? `${diagnostic.file}:${diagnostic.line}${diagnostic.column ? `:${diagnostic.column}` : ""}`
        : diagnostic.file;
      diagnostics.append(
        el("li", {
          textContent: t("doctor_diagnostic_line", {
            tool: diagnostic.tool,
            severity: diagnostic.severity,
            code: diagnostic.code,
            location,
            message: diagnostic.message,
          }),
        }),
      );
    }
    panel.append(diagnostics);
  }

  if (report.previews && report.previews.length > 0) {
    panel.append(el("h3", { textContent: t("doctor_previews") }));
    for (const preview of report.previews) {
      panel.append(
        el("p", {
          className: "muted",
          textContent: t("doctor_preview_line", {
            file: preview.file,
            changed: preview.changed ? t("doctor_preview_changed") : t("doctor_preview_unchanged"),
          }),
        }),
      );
      if (preview.changed && preview.diff) {
        panel.append(el("pre", { className: "path", textContent: preview.diff }));
      }
      if (
        preview.changed &&
        doctor.format_available &&
        state.capabilities &&
        state.capabilities.doctor
      ) {
        panel.append(
          focusKey(
            el("button", {
              className: "action",
              type: "button",
              textContent: t("doctor_format"),
              onclick: () =>
                dispatch({
                  kind: "doctor_format",
                  path: preview.file,
                  hash: preview.expected_sha256,
                }),
            }),
            "doctor-format",
          ),
        );
      }
    }
  }
  renderDoctorFix(state, panel);

  if (report.unknowns && report.unknowns.length > 0) {
    panel.append(el("h3", { textContent: t("doctor_unknowns") }));
    const unknowns = el("ul", { className: "notices" });
    for (const unknown of report.unknowns) {
      unknowns.append(el("li", { textContent: t("doctor_unknown_line", { code: unknown.code, detail: unknown.detail }) }));
    }
    panel.append(unknowns);
  }
  if (report.limits) {
    panel.append(
      el("p", {
        className: "muted",
        textContent: t("doctor_limits", {
          files: report.limits.max_files,
          file_bytes: report.limits.max_file_bytes,
          total_bytes: report.limits.max_total_bytes,
          tool_ms: report.limits.per_tool_timeout_ms,
          budget_ms: report.limits.total_budget_ms,
        }),
      }),
    );
  }
}

function migrationStatusKey(status) {
  return `migration_status_${status || "indeterminate"}`;
}

function migrationStatusText(status) {
  return translated(migrationStatusKey(status), status || "indeterminate");
}

function migrationStatusClass(status) {
  if (status === "compatible") return "notice ok";
  if (status === "incompatible") return "notice error";
  return "notice warn";
}

function migrationFact(value) {
  return value === null || value === undefined || value === ""
    ? t("migration_unknown_value")
    : value;
}

function renderMigrationProfile(title, profile) {
  if (!profile) return el("p", { className: "muted", textContent: t("migration_profile_missing") });
  const table = el("table", { className: "hits", "aria-label": title }, [
    el("tbody", {}, [
      factRow(t("migration_profile_format"), el("span", {
        textContent: t("migration_profile_format_value", {
          format: profile.format,
          version: profile.version,
        }),
      })),
      factRow(t("migration_profile_arch"), el("span", { textContent: migrationFact(profile.arch) })),
      factRow(t("migration_profile_distribution"), el("span", { textContent: migrationFact(profile.distribution) })),
      factRow(t("migration_profile_nix"), el("span", { textContent: migrationFact(profile.nix_version) })),
      factRow(t("migration_profile_hm"), el("span", { textContent: migrationFact(profile.home_manager_version) })),
      factRow(t("migration_profile_packages"), el("span", { textContent: String(profile.packages) })),
      factRow(t("migration_profile_nix_profile_packages"), el("span", { textContent: String(profile.nix_profile_packages) })),
      factRow(t("migration_profile_unknowns"), el("span", { textContent: String(profile.unknowns) })),
      factRow(
        t("migration_profile_digest"),
        el("span", {
          textContent: profile.digest_available
            ? t("migration_profile_digest_available")
            : t("migration_profile_digest_unavailable"),
        }),
      ),
    ]),
  ]);
  return table;
}

function renderMigrationComparison(comparison) {
  const box = el("div", { className: migrationStatusClass(comparison.overall) }, [
    el("h3", { textContent: t("migration_overall") }),
    el("p", { textContent: migrationStatusText(comparison.overall) }),
  ]);
  box.setAttribute("data-migration-overall", comparison.overall || "indeterminate");
  const table = el("table", { className: "hits", "aria-label": t("migration_dimensions") }, [
    el("thead", {}, [
      el("tr", {}, [
        el("th", { textContent: t("migration_dimension"), scope: "col" }),
        el("th", { textContent: t("migration_status"), scope: "col" }),
        el("th", { textContent: t("migration_reason"), scope: "col" }),
      ]),
    ]),
  ]);
  const body = el("tbody");
  for (const dimension of comparison.dimensions || []) {
    const row = el("tr", {}, [
      el("td", { textContent: translated(`migration_dim_${dimension.dimension}`, dimension.dimension) }),
      el("td", { textContent: migrationStatusText(dimension.status) }),
      el("td", { className: "path", textContent: dimension.reason_code || "" }),
    ]);
    row.setAttribute("data-migration-dimension", dimension.dimension);
    body.append(row);
  }
  table.append(body);
  const kernel = comparison.kernel;
  const kernelText = kernel
    ? t("migration_kernel_line", {
        source: migrationFact(kernel.source && kernel.source.state === "known" ? kernel.source.value : null),
        target: migrationFact(kernel.target && kernel.target.state === "known" ? kernel.target.value : null),
        info: kernel.info_only ? t("migration_info_only") : "",
      })
    : t("migration_kernel_missing");
  const parts = [box, table, el("p", { className: "muted", textContent: kernelText })];
  const unknowns = Array.isArray(comparison.unknowns) ? comparison.unknowns : [];
  if (unknowns.length > 0) {
    parts.push(el("h3", { textContent: t("migration_unknowns") }));
    const list = el("ul", { className: "notices" });
    for (const unknown of unknowns) {
      list.append(
        el("li", {
          textContent: t("migration_unknown_line", {
            code: unknown.code,
            scope: unknown.role ? `${unknown.scope} (${unknown.role})` : unknown.scope,
          }),
        }),
      );
    }
    parts.push(list);
  }
  return parts;
}

function renderMigrationPlan(state, plan) {
  const valid = plan.digest_valid === true;
  const box = el("div", { className: valid ? "notice ok" : "notice error" }, [
    el("h3", { textContent: t("migration_plan_heading") }),
    el("p", {
      textContent: valid ? t("migration_plan_digest_valid") : t("migration_plan_digest_invalid"),
    }),
  ]);
  box.setAttribute("data-migration-digest", valid ? "valid" : "invalid");
  if (plan.refused) {
    box.append(el("p", { textContent: t("migration_plan_refused") }));
  }
  const parts = [box];
  if (plan.digest) parts.push(el("p", { className: "path", textContent: plan.digest }));

  const steps = Array.isArray(plan.steps) ? plan.steps : [];
  if (steps.length === 0) {
    parts.push(el("p", { className: "muted", textContent: t("migration_no_steps") }));
    return parts;
  }
  parts.push(el("h3", { textContent: t("migration_steps") }));
  const table = el("table", { className: "hits", "aria-label": t("migration_steps") }, [
    el("thead", {}, [
      el("tr", {}, [
        el("th", { textContent: t("migration_step_decline"), scope: "col" }),
        el("th", { textContent: t("migration_step_id"), scope: "col" }),
        el("th", { textContent: t("migration_step_kind"), scope: "col" }),
        el("th", { textContent: t("migration_step_depends_on"), scope: "col" }),
        el("th", { textContent: t("migration_status"), scope: "col" }),
        el("th", { textContent: t("migration_reason"), scope: "col" }),
      ]),
    ]),
  ]);
  const body = el("tbody");
  const rows = [];
  for (const step of steps) {
    const proposed = step.status === "proposed";
    const declined = step.status === "declined";
    const checkbox = focusKey(
      el("input", {
        type: "checkbox",
        checked: declined,
        disabled: !valid || !!state.busy || !proposed,
        id: `migration-step-${step.id}`,
      }),
      `migration-step:${step.id}`,
    );
    checkbox.addEventListener("change", () => {
      const ids = rows
        .map((row) => row.input)
        .filter((input) => input.checked && !input.disabled)
        .map((input) => input.dataset.stepId);
      if (ids.length > 0) dispatch({ kind: "migration_decline", ids });
    });
    checkbox.dataset.stepId = step.id;
    rows.push({ input: checkbox, id: step.id });
    const dependsOn = Array.isArray(step.depends_on) ? step.depends_on.join(", ") : "";
    const dependsCell = el("td", {
      className: "path",
      textContent: dependsOn || "—",
    });
    dependsCell.setAttribute("data-migration-step-depends-on", dependsOn);
    const row = el("tr", {}, [
      el("td", {}, [checkbox, el("label", { htmlFor: checkbox.id, textContent: t("migration_step_decline") })]),
      el("td", { className: "path", textContent: step.id }),
      el("td", { textContent: translated(`migration_step_kind_${step.kind}`, step.kind) }),
      dependsCell,
      el("td", { textContent: translated(`migration_step_status_${step.status}`, step.status) }),
      el("td", { className: "path", textContent: step.reason_code || "" }),
    ]);
    row.setAttribute("data-migration-step-id", step.id);
    body.append(row);
  }
  table.append(body);
  parts.push(table);
  parts.push(el("p", { className: "muted", textContent: t("migration_decline_hint") }));

  const unknowns = Array.isArray(plan.unknowns) ? plan.unknowns : [];
  if (unknowns.length > 0) {
    parts.push(el("h3", { textContent: t("migration_plan_unknowns") }));
    const list = el("ul", { className: "notices" });
    for (const unknown of unknowns) {
      list.append(el("li", { textContent: t("migration_unknown_line", { code: unknown.code, scope: unknown.scope }) }));
    }
    parts.push(list);
  }
  return parts;
}

function renderMigration(state, panel) {
  panel.append(el("h2", { textContent: t("migration_heading") }));
  panel.append(el("p", { className: "muted", textContent: t("migration_boundary") }));
  if (!state.capabilities || !state.capabilities.migration) {
    panel.append(el("p", { className: "muted", textContent: t("migration_unavailable") }));
    return;
  }
  const migration = state.migration;
  const stage = migration ? migration.stage : "idle";
  panel.append(el("p", { className: "muted", textContent: translated(`migration_stage_${stage}`, stage) }));
  if (migration && migration.error) {
    panel.append(el("p", { className: "notice error", textContent: migration.error }));
  }

  panel.append(el("h3", { textContent: t("migration_target") }));
  panel.append(
    focusKey(
      el("button", {
        className: "action",
        type: "button",
        textContent: t("migration_target_load"),
        disabled: !!state.busy,
        onclick: () => dispatch({ kind: "migration_target" }),
      }),
      "migration-target",
    ),
  );
  const target = migration && migration.target;
  panel.append(target ? renderMigrationProfile(t("migration_target"), target) : el("p", { className: "muted", textContent: t("migration_target_missing") }));

  panel.append(el("h3", { textContent: t("migration_source") }));
  const sourceInput = focusKey(
    el("input", {
      type: "text",
      value: migrationSourcePath,
      placeholder: t("migration_source_path"),
      "aria-label": t("migration_source_path"),
    }),
    "migration-source-path",
  );
  const sourceButton = focusKey(
    el("button", {
      className: "action",
      type: "button",
      textContent: t("migration_source_load"),
      disabled: !!state.busy || migrationSourcePath.trim() === "",
      onclick: () => dispatch({ kind: "migration_source", path: migrationSourcePath.trim() }),
    }),
    "migration-source",
  );
  sourceInput.addEventListener("input", () => {
    migrationSourcePath = sourceInput.value;
    sourceButton.disabled = !!state.busy || migrationSourcePath.trim() === "";
  });
  sourceInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !sourceButton.disabled) {
      dispatch({ kind: "migration_source", path: migrationSourcePath.trim() });
    }
  });
  panel.append(el("div", { className: "row" }, [sourceInput, sourceButton]));
  const source = migration && migration.source;
  panel.append(source ? renderMigrationProfile(t("migration_source"), source) : el("p", { className: "muted", textContent: t("migration_source_missing") }));

  const compare = focusKey(
    el("button", {
      className: "action",
      type: "button",
      textContent: t("migration_compare"),
      disabled: !!state.busy || !target || !source,
      onclick: () => dispatch({ kind: "migration_compare" }),
    }),
    "migration-compare",
  );
  panel.append(compare);

  const comparison = migration && migration.comparison;
  if (!comparison) {
    panel.append(el("p", { className: "muted", textContent: t("migration_no_comparison") }));
    return;
  }
  panel.append(el("h3", { textContent: t("migration_comparison") }));
  panel.append(...renderMigrationComparison(comparison));

  const planButton = focusKey(
    el("button", {
      className: "action",
      type: "button",
      textContent: t("migration_plan"),
      disabled: !!state.busy,
      onclick: () => dispatch({ kind: "migration_plan" }),
    }),
    "migration-plan",
  );
  panel.append(planButton);

  if (!migration.plan) {
    panel.append(el("p", { className: "muted", textContent: t("migration_no_plan") }));
    return;
  }
  panel.append(...renderMigrationPlan(state, migration.plan));
}

function renderFlake(state, panel) {
  panel.append(el("h2", { textContent: t("flake_heading") }));
  if (!state.capabilities || !state.capabilities.flake) {
    panel.append(el("p", { className: "muted", textContent: t("flake_unavailable") }));
    return;
  }
  panel.append(el("p", { className: "muted", textContent: t("flake_static_badge") }));
  const flake = state.flake;
  if (!flake) {
    panel.append(el("p", { className: "muted", textContent: t("flake_unavailable") }));
    return;
  }
  panel.append(
    el("p", {
      className: "path",
      textContent: t("flake_root", { root: flake.root }),
    }),
  );
  panel.append(el("h3", { textContent: t("flake_overview") }));
  panel.append(
    el("p", {
      className: "muted",
      textContent: t("flake_files", {
        nix: fileStateLabel(flake.flake_nix?.state),
        lock: fileStateLabel(flake.flake_lock?.state),
      }),
    }),
  );
  panel.append(el("h3", { textContent: t("flake_inputs") }));
  if (!flake.inputs || flake.inputs.length === 0) {
    panel.append(el("p", { className: "muted", textContent: t("flake_none") }));
  } else {
    const list = el("ul", { className: "notices", "aria-label": t("flake_inputs") });
    for (const input of flake.inputs) {
      list.append(
        el("li", {
          textContent: t("flake_input_line", {
            name: input.name,
            state: factStateLabel(input.state),
            revision:
              (input.locked && input.locked.revision) || t("flake_unknown_value"),
            follows: (input.follows || []).map((edge) => edge.target).join(", ") || "—",
            original: input.original?.raw || t("flake_unknown_value"),
            kind: input.kind || t("flake_unknown_value"),
          }),
        }),
      );
    }
    panel.append(list);
  }
  panel.append(el("h3", { textContent: t("flake_outputs") }));
  panel.append(
    el("p", {
      className: "muted",
      textContent: t("flake_outputs_line", {
        names: (flake.outputs?.attribute_names || [])
          .map((output) => output.name)
          .join(", ") || t("flake_none"),
        state: factStateLabel(flake.outputs?.state),
      }),
    }),
  );
  panel.append(el("h3", { textContent: t("flake_home_manager") }));
  if (flake.home_manager) {
    const hm = flake.home_manager;
    panel.append(
      el("p", {
        className: "muted",
        textContent: t("flake_hm_line", {
          attr: hm.attr || "—",
          main: hm.main_file || "—",
          home: hm.references_home_nix === true ? t("flake_yes") : hm.references_home_nix === false ? t("flake_no") : t("flake_unknown_value"),
          modules: (hm.modules || []).join(", ") || t("flake_none"),
        }),
      }),
    );
  } else {
    panel.append(el("p", { className: "muted", textContent: t("flake_none") }));
  }
  panel.append(el("h3", { textContent: t("flake_nixos") }));
  if (flake.nixos) {
    const nixos = flake.nixos;
    panel.append(
      el("p", {
        className: "muted",
        textContent: t("flake_nixos_line", {
          host: nixos.host || "—",
          main: nixos.main_file || "—",
          relation: nixos.home_manager_module === true ? t("flake_yes") : nixos.home_manager_module === false ? t("flake_no") : t("flake_unknown_value"),
        }),
      }),
    );
  } else {
    panel.append(el("p", { className: "muted", textContent: t("flake_none") }));
  }
  panel.append(el("h3", { textContent: t("flake_compatibility") }));
  const compatibility = flake.compatibility || {};
  panel.append(
    el("p", {
      className: "muted",
      textContent: t("flake_compat_line", {
        arch: compatibility.host_arch || "—",
        os: compatibility.host_os || "—",
        systems: (compatibility.declared_systems || []).join(", ") || t("flake_none"),
        nixpkgs: compatibility.nixpkgs_revision || t("flake_unknown_value"),
        home_manager: compatibility.home_manager_revision || t("flake_unknown_value"),
      }),
    }),
  );
  if (flake.flake_lock && flake.flake_lock.nodes && flake.flake_lock.nodes.length > 0) {
    panel.append(
      el("p", {
        className: "muted",
        textContent: t("flake_lock_order", {
          nodes: flake.flake_lock.nodes.map((node) => node.id).join(", "),
        }),
      }),
    );
  }
  const unknowns = flakeUnknowns(flake);
  if (unknowns.length > 0) {
    panel.append(el("h3", { textContent: t("flake_unknowns") }));
    const list = el("ul", { className: "notices", "aria-label": t("flake_unknowns") });
    for (const unknown of unknowns) {
      list.append(
        el("li", {
          textContent: t("flake_unknown_line", {
            code: unknown.code || "unknown",
            detail: unknown.detail || "",
          }),
        }),
      );
    }
    panel.append(list);
  }
}

function renderHistory(state, panel) {
  panel.append(el("h2", { textContent: t("history_heading") }));
  if (!state.history) {
    panel.append(el("p", { className: "muted", textContent: t("loading") }));
    return;
  }
  const history = state.history;
  // The backend has no rollback: say so instead of showing a control that
  // cannot work.
  panel.append(
    el("div", { className: "notice" }, [
      el("p", {
        textContent: translated(history.reason_code, history.reason),
      }),
    ]),
  );

  panel.append(
    el("h3", {
      textContent: t("history_generations_count", { n: history.generations.length }),
    }),
  );
  if (history.generations.length === 0) {
    panel.append(el("p", { className: "muted", textContent: t("history_no_generations") }));
  } else {
    const table = el("table", {
      className: "hits",
      "aria-label": t("history_generations"),
    }, [
      el("thead", {}, [
        el("tr", {}, [
          el("th", { textContent: t("history_col_id"), scope: "col" }),
          el("th", { textContent: t("history_col_link"), scope: "col" }),
          el("th", { textContent: t("history_col_target"), scope: "col" }),
          el("th", { textContent: t("history_col_current"), scope: "col" }),
        ]),
      ]),
    ]);
    const body = el("tbody");
    for (const generation of history.generations) {
      body.append(
        el("tr", {}, [
          el("td", { textContent: generation.id ?? "—" }),
          el("td", { className: "path nowrap", textContent: generation.link }),
          el("td", { className: "path nowrap", textContent: generation.target || "—" }),
          el("td", {
            textContent: generation.current
              ? generation.current_source === "fallback-highest"
                ? t("history_current_inferred")
                : t("history_current_yes")
              : t("history_current_no"),
          }),
        ]),
      );
    }
    table.append(body);
    panel.append(table);
  }

  if (history.cross_check) {
    const reason = history.cross_check.reason || t("history_cross_check_unknown");
    if (history.cross_check.state === "agree") {
      panel.append(
        el("p", {
          className: "muted",
          textContent: t("history_cross_check_agree", {
            ids: history.cross_check.ids.join(", ") || "—",
            current: history.cross_check.current ?? "—",
          }),
        }),
      );
    } else if (history.cross_check.state === "disagree") {
      panel.append(
        el("p", {
          className: "muted",
          textContent: t("history_cross_check_disagree", { reason }),
        }),
      );
    } else if (history.cross_check.state === "indeterminate") {
      panel.append(
        el("p", {
          className: "muted",
          textContent: t("history_cross_check_indeterminate", { reason }),
        }),
      );
    } else {
      panel.append(
        el("p", {
          className: "muted",
          textContent: t("history_cross_check_unavailable", { reason }),
        }),
      );
    }
  }

  if (history.snapshots_error) {
    panel.append(
      el("h3", { textContent: t("history_snapshots_unavailable") }),
      el("p", {
        className: "notice error",
        role: "alert",
        textContent: t("history_snapshots_error", { reason: history.snapshots_error }),
      }),
    );
  } else {
    panel.append(
      el("h3", {
        textContent: t("history_snapshots_count", { n: history.snapshots.length }),
      }),
    );
    if (history.snapshots.length === 0) {
      panel.append(el("p", { className: "muted", textContent: t("history_no_snapshots") }));
    } else {
      const table = el("table", {
        className: "hits",
        "aria-label": t("history_snapshots"),
      }, [
        el("thead", {}, [
          el("tr", {}, [
            el("th", { textContent: t("history_col_id"), scope: "col" }),
            el("th", { textContent: t("history_col_outcome"), scope: "col" }),
            el("th", { textContent: t("history_col_files"), scope: "col" }),
          ]),
        ]),
      ]);
      const body = el("tbody");
      for (const snapshot of history.snapshots) {
        body.append(
          el("tr", {}, [
            el("td", { className: "path nowrap", textContent: snapshot.id }),
            el("td", { textContent: snapshot.outcome }),
            el("td", { textContent: String(snapshot.files) }),
          ]),
        );
      }
      table.append(body);
      panel.append(table);
    }
  }
}

function renderDiscover(state, panel) {
  panel.append(el("h2", { textContent: t("discover_heading") }));
  panel.append(el("p", { className: "lede", textContent: t("discover_lede") }));

  if (state.discovery_error) {
    const failure = state.discovery_error;
    panel.append(
      el("div", { className: "notice error" }, [
        el("h3", { textContent: t("discovery_failed_title") }),
        el("p", { textContent: t("discovery_failed_desc") }),
        el("p", { className: "path", textContent: failure.detail }),
        el("p", { className: "muted", textContent: `${t("error_code")}: ${failure.code}` }),
      ]),
    );
    const retry = focusKey(
      el("button", {
        className: "ghost",
        type: "button",
        textContent: t("retry"),
        onclick: () => dispatch({ kind: "discover" }),
      }),
      "retry",
    );
    panel.append(el("div", { className: "panel-actions-inline" }, [retry]));
    return;
  }

  if (!state.discovery) {
    panel.append(el("p", { className: "muted", textContent: t("loading") }));
    return;
  }

  const found = state.discovery;
  const kind = t(`kind_${found.kind.replaceAll("-", "_")}`);
  if (!found.editable) {
    panel.append(
      el("div", { className: "notice warn" }, [
        el("h3", { textContent: t("read_only_title") }),
        el("p", { textContent: t(`notice_${found.kind.replaceAll("-", "_")}`) }),
      ]),
    );
  }

  panel.append(
    el("p", {
      className: "muted",
      textContent: t(`explain_${found.kind.replaceAll("-", "_")}`),
    }),
  );
  if (found.kind === "unknown" && found.reason) {
    panel.append(el("p", { className: "path", textContent: found.reason }));
  }

  const table = el("table", { className: "facts" }, [
    el("tbody", {}, [
      factRow(t("layout"), el("span", { textContent: kind })),
      factRow(
        t("editable"),
        el("span", { textContent: found.editable ? t("editable_yes") : t("editable_no") }),
      ),
      factRow(
        t("root"),
        el("span", {
          className: "path",
          textContent: found.root || t("none"),
        }),
      ),
      factRow(
        t("main_file"),
        el("span", {
          className: "path",
          textContent: found.main_file || t("none"),
        }),
      ),
      factRow(t("generations"), el("span", { textContent: String(found.generations) })),
      factRow(
        t("current_generation"),
        el("span", {
          textContent:
            found.current_generation === null || found.current_generation === undefined
              ? t("none")
              : String(found.current_generation),
        }),
      ),
      factRow(
        t("current_generation_link"),
        el("span", {
          className: "path",
          textContent: found.current_generation_link || t("none"),
        }),
      ),
    ]),
  ]);
  panel.append(table);

  if (found.kind === "flake-home") {
    panel.append(el("h3", { textContent: t("flake_assessment_heading") }));
    panel.append(
      el("p", {
        textContent: t("flake_attr", { attr: found.flake_attr || t("none") }),
      }),
    );
    const references =
      found.flake_references_home_nix === true
        ? t("flake_yes")
        : found.flake_references_home_nix === false
          ? t("flake_no")
          : t("flake_unknown");
    panel.append(
      el("p", { textContent: t("flake_references_home_nix", { value: references }) }),
    );
    panel.append(el("p", { className: "muted", textContent: t("flake_m8_boundary") }));
  }

  if (found.generations > 0) {
    panel.append(el("p", { className: "muted", textContent: t("generation_resolution_note") }));
  }

  panel.append(
    el("div", { className: "notice" }, [
      el("h3", { textContent: t("activation_title") }),
      el("p", {
        textContent: translated(state.switch.reason_code, state.switch.reason),
      }),
    ]),
  );
}

async function dispatch(event) {
  if (busy) return;
  busy = true;
  document.body.classList.add("busy");
  // Let the busy state paint before the IPC round trip. The refresh control stays
  // enabled for the focus-restore step below; the `busy` guard prevents a second
  // request, so it cannot be double-fired.
  await new Promise((resolve) => requestAnimationFrame(resolve));
  try {
    const state = await invoke("dispatch", { event });
    // Clear `busy` before rendering: a control that is disabled during the render
    // cannot take focus back, which would send focus to the heading instead.
    busy = false;
    document.body.classList.remove("busy");
    render(state);
  } catch (error) {
    busy = false;
    document.body.classList.remove("busy");
    showFatal(error);
  }
}

async function cancelRunning() {
  try {
    await invoke("cancel");
    // The worker emits the updated state; nothing else to do here.
  } catch (error) {
    showFatal(error);
  }
}

// The worker emits every state change; the window never polls.
function subscribe() {
  listen("nhs:state", (event) => {
    if (event && event.payload) render(event.payload);
  }).catch((error) => showFatal(error));
}

async function boot() {
  applyLanguage(initialLanguage());
  wireSkipLink();
  subscribe();
  try {
    const state = await invoke("state");
    render(state);
    if (!state.discovery && !state.discovery_error) {
      await dispatch({ kind: "discover" });
    }
  } catch (error) {
    showFatal(error);
  }
}

window.addEventListener("DOMContentLoaded", boot);
