mod scanner;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyList;
use scanner::{scan as scan_files, EntryFilter, EntryKind, SearchOptions, SearchResult};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[pyfunction]
#[pyo3(signature = (root_path, pattern, use_regex, max_depth, days, search_type, min_file_size, max_file_size, quick_filter_extensions, batch_size, results_callback, progress_callback, cancel_callback))]
#[allow(clippy::too_many_arguments)]
fn scan(
    py: Python<'_>,
    root_path: String,
    pattern: String,
    use_regex: bool,
    max_depth: Option<usize>,
    days: Option<u64>,
    search_type: &str,
    min_file_size: Option<f64>,
    max_file_size: Option<f64>,
    quick_filter_extensions: Vec<String>,
    batch_size: usize,
    results_callback: Py<PyAny>,
    progress_callback: Py<PyAny>,
    cancel_callback: Py<PyAny>,
) -> PyResult<(usize, usize)> {
    let entry_filter = match search_type {
        "both" => EntryFilter::Both,
        "files" => EntryFilter::Files,
        "folders" => EntryFilter::Folders,
        other => {
            return Err(PyValueError::new_err(format!(
                "Invalid search type: {other}"
            )))
        }
    };
    let options = SearchOptions {
        root: PathBuf::from(root_path),
        query: pattern,
        regex: use_regex,
        entry_filter,
        quick_filter_extensions: quick_filter_extensions
            .into_iter()
            .map(|extension| extension.trim_start_matches('.').to_lowercase())
            .filter(|extension| !extension.is_empty())
            .collect(),
        min_size: min_file_size,
        max_size: max_file_size,
        max_depth: max_depth.unwrap_or(0),
        modified_within_days: days.unwrap_or(0),
    };
    let callback_error: Arc<Mutex<Option<PyErr>>> = Arc::new(Mutex::new(None));
    let batch_size = batch_size.max(1);
    let result_error = Arc::clone(&callback_error);
    let progress_error = Arc::clone(&callback_error);
    let cancel_error = Arc::clone(&callback_error);
    let callback_error_in_scan = Arc::clone(&callback_error);

    let scan_result = py.allow_threads(move || {
        let mut pending_results = Vec::with_capacity(batch_size);
        let mut flush_results = |results: &mut Vec<SearchResult>| -> bool {
            if results.is_empty() {
                return true;
            }
            let callback_result = Python::with_gil(|py| -> PyResult<()> {
                let list = PyList::new(
                    py,
                    results.iter().map(|result| {
                        (
                            result.path.as_str(),
                            result.name.as_str(),
                            result.kind == EntryKind::Directory,
                            result.size,
                            result.created,
                            result.modified,
                        )
                    }),
                )?;
                results_callback.call1(py, (list,))?;
                Ok(())
            });
            results.clear();
            if let Err(error) = callback_result {
                if let Ok(mut saved) = result_error.lock() {
                    *saved = Some(error);
                }
                false
            } else {
                true
            }
        };

        let mut cancel_checks = 0usize;
        let mut cancelled = || {
            if callback_error_has_value(&callback_error_in_scan) {
                return true;
            }
            cancel_checks += 1;
            if cancel_checks % 100 != 1 {
                return false;
            }
            let callback_result =
                Python::with_gil(|py| -> PyResult<bool> { cancel_callback.call0(py)?.extract(py) });
            match callback_result {
                Ok(value) => value,
                Err(error) => {
                    if let Ok(mut saved) = cancel_error.lock() {
                        *saved = Some(error);
                    }
                    true
                }
            }
        };

        let mut report_progress = |checked, found| {
            let callback_result = Python::with_gil(|py| -> PyResult<()> {
                progress_callback.call1(py, (checked, found))?;
                Ok(())
            });
            if let Err(error) = callback_result {
                if let Ok(mut saved) = progress_error.lock() {
                    *saved = Some(error);
                }
            }
        };

        let result = scan_files(&options, &mut cancelled, &mut report_progress, |result| {
            if callback_error_has_value(&callback_error_in_scan) {
                return;
            }
            pending_results.push(result);
            if pending_results.len() >= batch_size {
                flush_results(&mut pending_results);
            }
        });
        if !callback_error_has_value(&callback_error_in_scan) {
            flush_results(&mut pending_results);
        }
        result
    });

    if let Ok(mut saved) = callback_error.lock() {
        if let Some(error) = saved.take() {
            return Err(error);
        }
    }
    let summary = scan_result.map_err(|error| PyValueError::new_err(error.to_string()))?;
    Ok((summary.checked, summary.count))
}

fn callback_error_has_value(error: &Mutex<Option<PyErr>>) -> bool {
    error.lock().map(|saved| saved.is_some()).unwrap_or(true)
}

#[pymodule]
fn _rust_search(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(scan, module)?)?;
    Ok(())
}
