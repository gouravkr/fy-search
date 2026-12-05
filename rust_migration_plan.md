# Migrate `fy_search` Backend to Rust While Keeping PySide6 UI

## Summary
Migrate the search engine first, not the whole backend. Keep the PySide6 UI, Qt threading, table model, settings, and packaging flow in Python. Implement the Rust backend as a native Python extension using `PyO3 + maturin`, and ship it behind a feature flag so the Python and Rust backends can coexist during development and validation.

The migration should preserve current user-visible behavior: same search inputs, same filters, same progress/cancel behavior, same result rows, same sorting in the UI, and the same packaging targets. The Rust backend should become a drop-in replacement for the logic currently isolated in `fy_search/search.py`.

## Implementation Changes

### 1. Define the migration boundary
- Rust owns:
  - directory traversal
  - pattern matching
  - type filtering
  - quick-filter extension filtering
  - size filtering
  - modified-time filtering
  - progress counting
  - cancellation checks
- Python keeps:
  - `SearchWorker` and `QThread`
  - `FileSearchGUI`
  - `SearchResultModel`
  - settings load/save
  - table sorting, icons, rename, menus, and all other Qt behavior

### 2. Introduce a backend abstraction in Python
- Add a thin backend interface layer, for example a `search_backend.py`, so the UI stops importing `iter_search_results()` directly.
- Define one stable Python-facing API for search execution:
  - input: current `SearchOptions`
  - output: iterator/generator or callback-driven stream of matched paths
  - progress callback: `(checked, found)`
  - cancel callback: callable returning `bool`
- Provide two implementations behind this interface:
  - existing Python backend using the current `fy_search.search.iter_search_results`
  - new Rust backend exposed from the native extension module
- Update `SearchWorker` to call the backend interface instead of the concrete Python search module.

### 3. Add backend selection via feature flag
- Add a backend selector with a default that stays safe during migration:
  - environment variable, recommended name like `FY_SEARCH_BACKEND`
  - accepted values: `python`, `rust`
  - default: `python` until validation is complete
- If the Rust extension is unavailable or raises an initialization/import error:
  - fall back to the Python backend
  - emit a clear status/debug log message rather than crashing the app
- Keep the flag internal for now; no visible GUI setting is needed unless you later want one.

### 4. Create the Rust extension crate
- Add a Rust crate under a repo folder such as `rust/` or `native/`.
- Use:
  - `PyO3` for Python bindings
  - `maturin` for building and packaging the extension
- Expose one Python module with one main entrypoint equivalent to the current search function.
- Recommended Rust API shape:
  - accept a plain Python dict or explicit bound parameters rather than mirroring Python dataclasses directly
  - return matched paths as Python strings incrementally if practical
  - accept Python callables for progress and cancellation
- Keep the Rust API path-oriented at first:
  - Rust returns matching paths only
  - Python continues building `ResultRow` in `SearchResultModel.add_result`
- Do not move settings parsing or result-row shaping to Rust in this phase.

### 5. Reimplement search semantics in Rust
- Match current Python behavior exactly before optimizing or redesigning.
- Preserve:
  - recursive traversal
  - `max_depth` semantics
  - case-insensitive plain substring matching
  - regex search mode with equivalent error handling for invalid regex
  - search type filtering: files / folders / both
  - quick-filter extension matching with normalized lowercase extensions and no leading dot
  - modified-within-days filtering
  - min/max file size filtering only for files
  - progress updates every 100 checked entries
  - cancellation checks during traversal
  - silent skipping of inaccessible filesystem entries, matching current tolerant behavior
- Keep path output as native OS paths so the existing UI logic remains unchanged.

### 6. Handle Python↔Rust integration details explicitly
- Convert `SearchOptions` in Python into a Rust-friendly payload at the backend boundary.
- In Rust:
  - normalize quick-filter extensions once up front
  - compile regex once up front when regex mode is enabled
  - call the Python cancel callback frequently enough to preserve current responsiveness
  - call the Python progress callback with the same checked/found counters the UI expects
- Release the GIL around heavy Rust traversal work where safe, but reacquire only for callback invocation.
- Keep errors user-compatible:
  - invalid regex should still surface as a user-facing search error
  - unexpected backend errors should raise a normal Python exception caught by `SearchWorker`

### 7. Update project tooling and packaging
- Add `maturin` to the dev/build toolchain in `pyproject.toml`.
- Add build instructions for:
  - local development with `uv`
  - wheel/extension builds on Linux and Windows
- Ensure PyInstaller packaging includes the compiled Rust extension module.
- Keep current platform build assumptions:
  - build Windows artifacts on Windows
  - build Linux artifacts on Linux
- Update Linux packaging scripts/docs so they build the Rust extension before PyInstaller packaging.

### 8. Stage the rollout in phases
1. Add backend abstraction and feature flag while still using Python only.
2. Scaffold Rust crate and expose a stub callable through `PyO3`.
3. Port traversal and filtering logic to Rust.
4. Wire Rust backend under the feature flag.
5. Run Python and Rust backends against the same fixtures and compare outputs.
6. Make `rust` the default backend after parity is proven.
7. Keep the Python backend temporarily as a fallback during one stabilization cycle.
8. Remove the Python backend only after packaging and cross-platform validation are stable.

## Public Interfaces / Types
- `SearchOptions` can remain in Python as-is for now.
- Add one Python backend adapter API used by `SearchWorker`.
- Add one new internal runtime setting:
  - `FY_SEARCH_BACKEND=python|rust`
- Add a Rust extension module importable from Python.
- No user-facing GUI contract changes in this migration phase.

## Test Plan
- Keep all existing Python UI and settings tests passing unchanged where possible.
- Add backend parity tests that run both Python and Rust backends on the same temporary directory trees and assert identical:
  - matched path sets
  - progress counts
  - regex error behavior
  - filtering behavior for files/folders, depth, date, size, and quick filters
- Add cancellation tests to confirm both backends stop promptly.
- Add inaccessible-path tests to confirm both backends skip permission/stat failures consistently.
- Add integration tests for backend selection:
  - `python` backend forced
  - `rust` backend forced
  - Rust import failure falls back correctly when allowed
- Add packaging smoke tests on Linux and Windows to confirm:
  - the Rust extension imports in the packaged app
  - searches run successfully under the Rust backend
  - fallback behavior remains sane if the Rust backend is unavailable in development builds

## Assumptions and Defaults
- First migration target is the search engine only.
- Binding technology is `PyO3 + maturin`.
- Rollout uses a feature flag with both Python and Rust backends available during migration.
- Settings, Qt threading, result storage, sorting, and all UI behavior remain in Python for phase 1.
- Rust returns matching paths only; Python continues constructing `ResultRow` and managing the table model.
- Behavior parity is more important than performance tuning in the first Rust implementation.
