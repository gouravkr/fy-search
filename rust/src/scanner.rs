use regex::{Regex, RegexBuilder};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryFilter {
    Both,
    Files,
    Folders,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
}

#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub root: PathBuf,
    pub query: String,
    pub regex: bool,
    pub entry_filter: EntryFilter,
    pub quick_filter_extensions: Vec<String>,
    pub min_size: Option<f64>,
    pub max_size: Option<f64>,
    /// Zero means unlimited, matching the Python UI's `None` value.
    pub max_depth: usize,
    /// Zero means no date filter.
    pub modified_within_days: u64,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub name: String,
    pub extension: String,
    pub path: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub created: Option<f64>,
    pub modified: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanSummary {
    pub checked: usize,
    pub count: usize,
    pub skipped: usize,
}

#[derive(Debug)]
pub enum SearchError {
    InvalidRegex(regex::Error),
    InvalidRoot(String),
}

impl std::fmt::Display for SearchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRegex(error) => write!(formatter, "Invalid regex: {error}"),
            Self::InvalidRoot(path) => write!(formatter, "{path} is not a readable directory"),
        }
    }
}

impl std::error::Error for SearchError {}

pub fn compile_query(query: &str, regex_mode: bool) -> Result<Option<Regex>, SearchError> {
    if query.is_empty() {
        return Ok(None);
    }
    let expression = if regex_mode {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&expression)
        .case_insensitive(true)
        .build()
        .map(Some)
        .map_err(SearchError::InvalidRegex)
}

pub fn scan<F, P, C>(
    options: &SearchOptions,
    mut is_cancelled: C,
    mut on_progress: P,
    mut on_result: F,
) -> Result<ScanSummary, SearchError>
where
    F: FnMut(SearchResult),
    P: FnMut(usize, usize),
    C: FnMut() -> bool,
{
    if !options.root.is_dir() {
        return Err(SearchError::InvalidRoot(format!(
            "{} is not a readable directory",
            options.root.display()
        )));
    }
    let matcher = compile_query(&options.query, options.regex)?;
    let max_depth = if options.max_depth == 0 {
        usize::MAX
    } else {
        options.max_depth.saturating_add(1)
    };
    let cutoff = (options.modified_within_days > 0).then(|| {
        SystemTime::now()
            .checked_sub(Duration::from_secs(
                options.modified_within_days.saturating_mul(86_400),
            ))
            .unwrap_or(SystemTime::UNIX_EPOCH)
    });

    let mut summary = ScanSummary::default();
    for item in WalkDir::new(&options.root)
        .follow_links(false)
        .min_depth(1)
        .max_depth(max_depth)
        .into_iter()
    {
        if is_cancelled() {
            break;
        }
        let Ok(entry) = item else {
            summary.skipped += 1;
            continue;
        };
        summary.checked += 1;
        if summary.checked % 100 == 0 {
            on_progress(summary.checked, summary.count);
        }

        let path = entry.path();
        let file_type = entry.file_type();
        let is_dir = file_type.is_dir();
        let is_file = file_type.is_file();
        if !is_dir && !is_file {
            continue;
        }
        if (options.entry_filter == EntryFilter::Files && is_dir)
            || (options.entry_filter == EntryFilter::Folders && !is_dir)
        {
            continue;
        }

        let name = entry.file_name().to_string_lossy().into_owned();
        if matcher.as_ref().is_some_and(|re| !re.is_match(&name)) {
            continue;
        }

        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(_) => {
                summary.skipped += 1;
                continue;
            }
        };
        let size = is_file.then_some(metadata.len());
        if let Some(size) = size {
            let size = size as f64;
            if options.min_size.is_some_and(|minimum| size < minimum)
                || options.max_size.is_some_and(|maximum| size > maximum)
            {
                continue;
            }
            if !options.quick_filter_extensions.is_empty()
                && !extension_matches(&name, &options.quick_filter_extensions)
            {
                continue;
            }
        }

        let modified_time = metadata.modified().ok();
        if cutoff.is_some_and(|cutoff| modified_time.is_none_or(|modified| modified < cutoff)) {
            continue;
        }
        let created = created_timestamp(&metadata);
        let modified = modified_time.map(system_time_seconds);

        let extension = if is_file {
            Path::new(&name)
                .extension()
                .map(|extension| extension.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        summary.count += 1;
        on_result(SearchResult {
            name,
            extension,
            path: path.to_string_lossy().into_owned(),
            kind: if is_dir {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: is_file.then_some(metadata.len()),
            created,
            modified,
        });
    }
    on_progress(summary.checked, summary.count);
    Ok(summary)
}

fn system_time_seconds(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs_f64(),
        Err(error) => -error.duration().as_secs_f64(),
    }
}

#[cfg(unix)]
fn created_timestamp(metadata: &std::fs::Metadata) -> Option<f64> {
    use std::os::unix::fs::MetadataExt;

    Some(metadata.ctime() as f64 + metadata.ctime_nsec() as f64 / 1_000_000_000.0)
}

#[cfg(not(unix))]
fn created_timestamp(metadata: &std::fs::Metadata) -> Option<f64> {
    metadata.created().ok().map(system_time_seconds)
}

fn extension_matches(name: &str, extensions: &[String]) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    extensions.iter().any(|candidate| candidate == &extension)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(root: PathBuf) -> SearchOptions {
        SearchOptions {
            root,
            query: String::new(),
            regex: false,
            entry_filter: EntryFilter::Both,
            quick_filter_extensions: Vec::new(),
            min_size: None,
            max_size: None,
            max_depth: 0,
            modified_within_days: 0,
        }
    }

    #[test]
    fn substring_is_case_insensitive_and_literal() {
        let re = compile_query("A+B", false).unwrap().unwrap();
        assert!(re.is_match("prefix a+b suffix"));
        assert!(!re.is_match("AAAB"));
    }

    #[test]
    fn regex_is_case_insensitive_and_invalid_patterns_fail() {
        assert!(compile_query("report\\.pdf$", true)
            .unwrap()
            .unwrap()
            .is_match("REPORT.PDF"));
        assert!(compile_query("[", true).is_err());
    }

    #[test]
    fn extension_filters_are_case_insensitive() {
        let extensions = vec!["pdf".to_string(), "png".to_string()];
        assert!(extension_matches("Resume.PDF", &extensions));
        assert!(!extension_matches("archive.zip", &extensions));
    }

    #[test]
    fn depth_and_type_filters_are_applied_during_scan() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("one/two")).unwrap();
        std::fs::write(temp.path().join("top.txt"), b"x").unwrap();
        std::fs::write(temp.path().join("one/inside.txt"), b"x").unwrap();
        std::fs::write(temp.path().join("one/two/deep.txt"), b"x").unwrap();
        let mut options = options(temp.path().to_path_buf());
        options.entry_filter = EntryFilter::Files;
        options.max_depth = 1;
        let mut names = Vec::new();
        let summary = scan(
            &options,
            || false,
            |_, _| {},
            |result| names.push(result.name),
        )
        .unwrap();
        assert_eq!(summary.count, 2);
        assert!(names.contains(&"top.txt".to_string()));
        assert!(names.contains(&"inside.txt".to_string()));
        assert!(!names.contains(&"deep.txt".to_string()));
    }

    #[test]
    fn size_filters_and_cancellation_are_honored() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("small.txt"), b"x").unwrap();
        std::fs::write(temp.path().join("large.txt"), b"1234").unwrap();
        let mut options = options(temp.path().to_path_buf());
        options.entry_filter = EntryFilter::Files;
        options.min_size = Some(2.0);
        let mut names = Vec::new();
        let summary = scan(
            &options,
            || false,
            |_, _| {},
            |result| names.push(result.name),
        )
        .unwrap();
        assert_eq!(summary.count, 1);
        assert_eq!(names, ["large.txt"]);

        let mut cancelled_names = Vec::new();
        let summary = scan(
            &options,
            || true,
            |_, _| {},
            |result| cancelled_names.push(result.name),
        )
        .unwrap();
        assert_eq!(summary.count, 0);
        assert!(cancelled_names.is_empty());
    }

    #[test]
    fn recent_files_pass_modified_time_filter() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("recent.txt"), b"x").unwrap();
        let mut options = options(temp.path().to_path_buf());
        options.entry_filter = EntryFilter::Files;
        options.modified_within_days = 1;
        assert_eq!(
            scan(&options, || false, |_, _| {}, |_| {}).unwrap().count,
            1
        );
    }
}
