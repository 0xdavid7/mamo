# Human-readable Processes tab: implementation design

## Metadata and privacy

Keep the existing serialized Process fields unchanged. Add an internal, serde-skipped context containing parent PID/start-time/name, executable, argument vector, and cwd. Use sysinfo on Linux/macOS in the sampler only; absent/empty values become Unknown. Parent identity must include start time so PID reuse cannot join unrelated trees. Context is sanitized at collection; renderers also sanitize text. No shell commands, environment inspection, network lookup, or persistent activity history. Age uses snapshot timestamp, including when paused.

Command lines and directories can contain secrets. Show them only in the interactive context UI, never add them to default JSON. Detail views explicitly identify the snapshot and may outlive a process; only stop review revalidates a live target.

## Recognition and grouping

Classification is explicitly a hint, not discovery or a safety verdict. Recognize a small exact executable/name set for browsers/editors, development runtimes/tools, and session/network/audio services. Unknown names remain visible as Unidentified. Preserve the raw name and PID in details.

Use a root identity (PID, start time), not a display label, as group key. Attach descendants only along verified parent identities within the sampled user scope to a recognized application or development task. Shells, service managers, services, and unknown ancestors are boundaries, not umbrella groups. Distinct recognized development tasks with different readable cwd values are boundaries. Never combine unrelated jobs by executable name, directory, or command alone. A solitary unknown process gets its own expandable group. Classification labels explain their name/executable basis; unknown processes are not silently hidden. Parent disappearance splits a group rather than guessing.

Sort groups by summed CPU or RSS with deterministic identity tie-breaks. Sum RSS with saturation and label it approximate (shared pages may repeat). Individual mode retains per-process metrics. Expanded children follow current sort; keys and expansion persist for live identities. Search filters individual processes by contextual fields, and groups the matches; label aggregates as matching processes while searching.

## Interaction

Default: grouped. `g` toggles grouped/individual mode. Up/down and j/k select; Page Up/Down move a page; Home selects the first row. Enter or Right expands a group; Enter or d opens read-only process details. Left collapses a group (including from a child). `x` only reviews an individual; on a group it explains that expansion/individual selection is required. Never choose a group's root implicitly for a stop.

`/` searches name, friendly label, command/executable, cwd and PID. Typing action letters remains search text; Enter applies and Esc clears. Search and mode changes reset list position; persistent identity selection is preserved when still visible. After a stop request, select another non-pending individual when available; if none exists, show pending rows without an implicit new stop target.

Details are a read-only, scrollable full-body panel: all widths use wrapping (including unbroken paths), Up/Down and Page Up/Down scroll, Home resets, Esc/Enter/d/q returns. This prevents a tiny split pane at 60x16. The list shows a short purpose/category preview, while full metadata is available without entering stop review. Footer controls are compact at minimum width; additional guidance appears in the list header and detail panel. Stop review remains a separate fixed-target confirmation with y/n/Esc.

## Safety and compatibility

Maintain single-process SIGTERM, ownership/identity revalidation, protected ancestors and PID 1, pause restriction, and pending-stop identity markers. Explain that children are not separately targeted, normal Quit is preferred, signals may be ignored, services may restart, and no uninstall occurs. No bulk action, safe/unsafe badges, or redundancy score. CPU can exceed 100%; group RSS is approximate. Existing CLI and JSON remain unchanged. Other dashboard pages are unaffected.

## Verification

Unit tests: context sanitization and absent values, JSON keys, recognition, search fields, ancestry/cwd boundaries, missing/reused parents, cycles, independent same-name jobs, aggregates. Rendering/interaction tests: grouped default, expansion/mode keys, no group stop target, details and long paths at 60x16, stable identity/expansion across sorting, refresh, exits, pause, pending markers and fixed stop review. Run fmt, Clippy, full Rust tests and existing shell tests; smoke-test live JSON locally. macOS runtime validation requires a macOS host and must not be claimed from Linux tests.
