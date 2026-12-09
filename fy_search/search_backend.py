"""Select and run the configured search implementation."""

from __future__ import annotations

import logging
import os
from typing import Callable

from .search import SearchOptions, SearchResult, SearchResultMetadata, iter_search_results

logger = logging.getLogger(__name__)

ResultsCallback = Callable[[list[SearchResult | SearchResultMetadata | str]], None]
ProgressCallback = Callable[[int, int], None]
CancelCallback = Callable[[], bool]


def run_search(
    options: SearchOptions,
    *,
    results_callback: ResultsCallback,
    progress_callback: ProgressCallback,
    cancel_callback: CancelCallback,
    batch_size: int = 100,
    backend: str | None = None,
) -> None:
    """Run one backend and send result batches to the caller.

    Set ``FY_SEARCH_BACKEND=rust`` to use the optional native extension. Python
    remains the default, and a missing extension falls back to Python.
    """
    backend = (backend or os.environ.get("FY_SEARCH_BACKEND", "python")).strip().lower()
    if backend == "rust":
        try:
            from . import _rust_search
        except ImportError as error:
            logger.warning("Rust search backend is unavailable; using Python backend: %s", error)
        else:
            def emit_rust_results(
                batch: list[str | tuple[str, str, bool, int | None, float | None, float | None]],
            ) -> None:
                results: list[SearchResultMetadata | str] = []
                for record in batch:
                    # Older locally built extensions return paths only. Keep
                    # accepting them until the extension is rebuilt from the
                    # current Rust source, which returns six-field records.
                    if isinstance(record, str):
                        results.append(record)
                        continue

                    try:
                        path, name, is_dir, size_bytes, created_on, modified_on = record
                    except (TypeError, ValueError) as error:
                        raise ValueError("Rust search extension returned an unsupported result record") from error

                    results.append(
                        SearchResultMetadata(
                            path=path,
                            name=name,
                            is_dir=is_dir,
                            size_bytes=size_bytes or 0,
                            created_on=created_on or 0.0,
                            modified_on=modified_on or 0.0,
                        )
                    )
                results_callback(results)

            _rust_search.scan(
                options.root_path,
                options.pattern,
                options.use_regex,
                options.max_depth,
                options.days,
                options.search_type,
                options.min_file_size,
                options.max_file_size,
                list(options.quick_filter_extensions),
                batch_size,
                emit_rust_results,
                progress_callback,
                cancel_callback,
            )
            return
    elif backend != "python":
        logger.warning("Unknown FY_SEARCH_BACKEND=%r; using Python backend", backend)

    pending: list[SearchResult | str] = []
    for result in iter_search_results(
        options,
        progress_callback=progress_callback,
        cancel_callback=cancel_callback,
    ):
        pending.append(result)
        if len(pending) >= batch_size:
            results_callback(pending.copy())
            pending.clear()
    if pending:
        results_callback(pending)
