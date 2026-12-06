# Processes tab verification

## Checks performed on Linux

The final Rust validation ran successfully with:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo check --locked --all-targets --target aarch64-apple-darwin
cargo build --locked --release
```

Result: **37 Rust tests passed, zero failures**, formatting clean, Clippy clean, release build successful, and macOS ARM64 source/test compilation successful. The macOS check is cross-compilation, **not a macOS runtime test**.

Existing shell validation also passed:

```sh
sh -n install.sh
sh tests/install.sh
bash -n scripts/release.sh
bash tests/release.sh
```

Installer tests cover all four mocked OS/architecture targets and rejection paths; release-script tests use disposable repositories/mocked Cargo, not the project's actual release flow.

A live release-binary JSON smoke test ran with `--json --no-containers --interval 0.2`. It verified positive total memory, a nonempty process list, and exactly the existing process keys (`pid`, `user`, `name`, `cpu`, `memory`, `status`, `read`, `write`). New context/start time are not serialized.

Interactive release-binary smoke checks in hc at **100x24** and **60x16** exercised view 2, contextual search, grouped/individual switching, group expansion, individual read-only details, returning to the list, and pressing x on an aggregate. The aggregate action displayed an instruction to select an individual rather than opening a stop review. No live user process received a stop signal during smoke testing; the automated stop test uses its own disposable sleep child. Smoke inspection also exposed wrapped executable names (such as `.pipewire-wrapped`); recognition now falls back to exact raw process names, with a regression test.

## Requirement-to-evidence map

| Requirement | Evidence |
| --- | --- |
| Context available without stop review | `ui::tests::read_only_details_wrap_and_scroll_at_minimum_size`; interactive details smoke |
| Missing metadata and sanitization | `process::tests::unavailable_context_and_sanitization`, `collects_own_context_without_serializing_it`; existing metrics sanitization test |
| Contextual search and age | `process::tests::contextual_search_and_cautious_details`; UI search tests; interactive search smoke |
| Same-name jobs remain distinct | `process::tests::groups_verified_ancestry_not_matching_names` |
| Explainable grouping, unknowns and ancestry boundaries | Group tests cover different directories, unknown parents, shell/service/user boundaries, missing/reused parents and cycles |
| No grouping on unavailable identity timestamps | `process::tests::unknown_start_times_do_not_establish_ancestry` |
| Wrapped executable recognition | `process::tests::recognizes_raw_names_when_executables_are_wrapped` |
| Approximate RSS and group CPU/counts | Group aggregate assertions and rendered RAM≈ caveat; filtered totals test |
| Stable selection/expansion and accessible individual mode | `process_ui::tests::grouped_navigation_has_no_implicit_stop_target_and_keeps_expansion`; existing identity-selection test |
| Filtered ancestry and paused snapshots | `process_ui::tests::search_keeps_full_ancestry_and_pause_freezes_groups`; details snapshot timestamp test |
| Narrow layouts and long Unicode paths | Details wrapping test at 60x16; cell-width fit test; existing multi-size rendering tests; interactive minimum-size smoke |
| Groups cannot implicitly stop a root | Group navigation test asserts no selected process/details target on aggregates; live x-on-group smoke |
| Consecutive requests, pending rows and PID reuse | Group pending test and existing consecutive-stop test; next target's group is expanded if necessary |
| Fixed stop target and safety rules | Existing fixed-review-target test; control tests cover self/ancestor protection, changed name/start time, PID 1, visible other owners, exited child and disposable-child SIGTERM |
| Clear stop context/scope/impact | `control::tests::review_explains_context_and_individual_scope`, guidance tests and review wording |
| Default JSON compatibility/privacy | Exact-key unit assertion and live JSON smoke |
| Documentation | README view/key/search/grouping/details/stop sections; `docs/processes-design.md` records design decisions |

## Known limitations, not claims of completion on another platform

- No macOS host was used. macOS runtime metadata permissions, live ancestry, input/rendering and SIGTERM behavior still require native validation; cross-compilation does not prove those behaviors. Existing CI runs the Rust and shell checks on macOS.
- Classification is a small executable/name-based hint set, not app discovery. Unknown processes stay visible, and conservative boundaries can split related work into separate groups.
- Directories are project context, not verified repository/project detection. Root/project/command labels can be clipped in list rows; expand and inspect full individual details.
- Group RSS is not unique memory or a prediction of memory freed. Filtered group totals cover matching members only.
- Process context is a sampled view, and process metadata can change or disappear. Stop review refreshes available context and revalidates identity/ownership; the pre-existing OS-level PID-reuse race caveat remains.
