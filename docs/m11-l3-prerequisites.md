# M11 L3 prerequisites and deferred status

Status: **DEFERRED — no real second machine available**
Date: 2026-12-05
Base: M10–M12 L2 batch `8490234` (merged to `master` as `8cd712a`); M11 L2 acceptance `docs/m11-migration.md`
Boundary: read-only migration analysis. No Apply, execute, switch, rollback, or
GC exists in the product path; L3 proves comparison and planning only.

M11 L2 was accepted on 2026-11-22. Its remaining L3 evidence needs a real
second machine, which is not available. The blocker is `DEFERRED`, not
`INVALID` or `UNKNOWN`: the work is well-defined and can start when the machine
is provided.

## Prerequisites

1. **Second machine**: real Nix and Home Manager; ideally a different
   distribution and/or architecture from the CachyOS `x86_64` development host
   (for example Ubuntu 24.04 native, or `aarch64-linux`). Record distribution,
   architecture, Nix version, Home Manager version, and invocation.
2. **Corpus**: a real profile on both sides. Prefer a real flake root and
   `flake.lock`; if neither machine has one, record the flake dimension as
   `absent`/unverified rather than passing it. Use `nhs profile --json` or an
   export with the user field removed; do not transfer secrets, SSH keys,
   tokens, or full config bodies.
3. **Read-only sequence**:
   - On machine B: `nhs profile --json > b-profile.json`.
   - On machine A: open the GUI migration page and select the two profile
     files through `migration_source` / `migration_target`. There is no
     `nhs migrate` CLI; do not invent one for the test.
   - Compare the nine dimensions, generate the migration plan, verify its
     digest, and decline at least one step to prove the digest changes.
   - Do not execute any step; M11 has no execution path.
4. **Evidence**: command, exit code, date, profile/plan digests, and the
   desktop evidence (screenshot or AT-SPI tree). Raw profiles stay outside the
   repository; only sanitized summaries are recorded.
5. **Authorization**: running commands against the real HOME and accessing the
   second machine both require explicit user authorization. No
   `home-manager switch`, rollback, GC, or user-config write is allowed.

## Acceptance checklist

| # | Check | Evidence |
| --- | --- | --- |
| P1 | Second machine facts recorded | distro/arch/Nix/HM versions |
| P2 | Both real profiles collected | `nhs profile --json` exit 0 on A and B |
| P3 | GUI loads both profiles | `migration_source` / `migration_target` paths |
| P4 | Nine dimensions rendered | DOM/AT-SPI or screenshot |
| P5 | Plan digest verified | plan output + tamper/decline check |
| P6 | No execution control | source/DOM scan; no Apply button |
| P7 | Sanitized evidence stored | no username, absolute home path, or secret |

## Candidate assessment: iPad Pro 2022 + Henge + nix-darwin (2026-12-05)

A macOS VM running nix-darwin inside Henge on an iPad Pro 2022 (Apple M2,
`aarch64`) was considered. Under the current M11 scope it **cannot** serve as
the L3 second machine:

1. **The profile model is Linux Home Manager.** `config_layout` maps
   `flake-home` / `classic-home` / `profile-only`; a nix-darwin configuration
   is not detected and falls back to `ProfileOnly`/`Unknown`.
   `host_extras.distribution` reads `/etc/os-release`, which does not exist on
   macOS. The config and distribution dimensions would be Unknown/Absent, not
   a real cross-machine comparison.
2. **The migration page is Linux GUI only.** `nhs-gui` is packaged for
   `x86_64-linux`, and M11 has no `nhs migrate` CLI. There is no supported way
   to run compare/plan in that VM, and M11 L3 requires real desktop evidence.
3. **Darwin support is out of scope.** Supporting nix-darwin would require a
   profile/model extension and a macOS GUI build — a new domain with its own
   design and boundary review (roadmap §5), not M11 L3.

A Linux VM on the iPad could provide `aarch64-linux` Nix/Home Manager facts,
but the GUI is `x86_64-linux` only and M11 L3 needs the desktop; that path also
needs a packaging/support decision. Record this candidate as **not applicable
for M11 L3**; do not use it as L3 evidence.

## Exit criteria

When P1–P7 have real-machine evidence on two machines, append an L3 section to
`docs/m11-migration.md` and update the roadmap M11 row. Until then, M11 remains
**L2 ACCEPTED, L3 NOT RUN / DEFERRED**; do not describe it as real-machine
verified.
