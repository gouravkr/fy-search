# FySearch

`FySearch` is a cross-platform desktop file search which works seamlessly on Linux and Windows. There's no setup or indexing needed, just launch and start searching.

It is built with Python and packaged for distribution with `PyInstaller`.

## Features

- Quickly search for files and folders anywhere on your PC
- No need for indexing or building a database
- Plain-text and regular-expression matching
- Optional folder depth, age, and size filters
- Sortable results table
- Clean and modern UI with no distraction, only essential features

## Development

This application uses uv for dependency management.

The Rust search extension is built with maturin and requires a Rust toolchain
(`rustc` and `cargo`). `uv sync --group dev` builds it as part of installing
the project. Python remains the default search backend; use
`FY_SEARCH_BACKEND=rust` to select the Rust scanner. If the extension is not
available, the app logs a warning and falls back to Python.

Install dependencies:

```bash
uv sync --group dev
```

Run the development hot-reload entrypoint:

```bash
uv run --group dev python dev_run.py
```

To build or refresh the extension explicitly during development:

```bash
uv run maturin develop --manifest-path rust/Cargo.toml
```

Run the production entrypoint:

```bash
uv run python -m fy_search
```

## Profiling Search Performance

To profile the non-GUI search engine, use the dedicated harness in `scripts/profile_search.py`.

Install dev dependencies first:

```bash
uv sync --group dev
```

Run the harness directly for a quick baseline:

```bash
uv run python scripts/profile_search.py --root ~/some/large/tree --pattern report --search-type files
```

Record a flamegraph with `py-spy`:

```bash
uv run py-spy record -o profile.svg -- python scripts/profile_search.py --root ~/some/large/tree --pattern report --search-type files
```

Use the live text view for quick hotspot checks:

```bash
uv run py-spy top -- python scripts/profile_search.py --root ~/some/large/tree --pattern report --search-type files
```

Suggested comparison passes:

- Plain-text search without metadata filters for traversal baseline
- `--regex` to measure regex overhead
- `--days`, `--min-file-size`, or `--max-file-size` to highlight `stat()` cost

## Development Guidelines

* This application uses uv for dependency management. It is recommended to use the same to avoid any conflicts.
* This application uses ruff for linting and formatting

## Packaging

Create a standalone executable with `PyInstaller`:

```bash
uv sync --group dev
uv run pyinstaller packaging/pyinstaller/fy_search.spec --clean
```

This will generate Linux executable on Linux and .exe file on Windows.

Linux-native formats such as `.deb` and AppImage should be created as a second packaging step on top
of the built application bundle.

Linux packaging helpers are included in `packaging/linux/`:

- `packaging/linux/build-pyinstaller.sh` builds the Linux app bundle
- `packaging/linux/appimage/build.sh` wraps the bundle as an AppImage
- `packaging/linux/deb/build.sh` wraps the bundle as a `.deb`

Build Linux artifacts on Linux. Do not cross-build them from Windows.

To build using Nuitka, run `uv run python packaging/build_nuitka.py` from the root directory.
Ensure python3.13-devel package is installed on the system and ensure Nuitka supports the Python version being used. Sometimes the latest version is not supported.
