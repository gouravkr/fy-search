use regex::{Regex, RegexBuilder};
use std::cmp::Ordering as CmpOrdering;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use walkdir::WalkDir;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Everything,
    Documents,
    Images,
    Music,
    Videos,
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
    pub files_only: bool,
    pub category: Category,
    pub min_size: u64,
    pub max_size: u64,
    pub max_depth: usize,
    pub modified_within_days: u64,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub name: String,
    pub extension: String,
    pub path: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanSummary {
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
            Self::InvalidRegex(error) => write!(formatter, "invalid regular expression: {error}"),
            Self::InvalidRoot(path) => write!(formatter, "{path} is not a readable directory"),
        }
    }
}

pub fn compile_query(query: &str, regex_mode: bool) -> Result<Option<Regex>, SearchError> {
    if query.is_empty() {
        return Ok(None);
    }
    if regex_mode {
        RegexBuilder::new(query)
            .case_insensitive(true)
            .build()
            .map(Some)
            .map_err(SearchError::InvalidRegex)
    } else {
        RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
            .map(Some)
            .map_err(SearchError::InvalidRegex)
    }
}

pub fn scan<F>(
    options: &SearchOptions,
    cancelled: &AtomicBool,
    mut on_result: F,
) -> Result<ScanSummary, SearchError>
where
    F: FnMut(SearchResult),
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
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entry) = item else {
            summary.skipped += 1;
            continue;
        };
        let path = entry.path();
        let file_type = entry.file_type();
        let is_dir = file_type.is_dir();
        let is_file = file_type.is_file();
        if !is_dir && !is_file {
            continue;
        }
        if is_dir && options.files_only {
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
            if options.min_size > 0 && size < options.min_size {
                continue;
            }
            if options.max_size > 0 && size > options.max_size {
                continue;
            }
            if !extension_matches(&name, options.category) {
                continue;
            }
        }
        let modified = metadata.modified().ok();
        if cutoff.is_some_and(|cutoff| modified.is_none_or(|modified| modified < cutoff)) {
            continue;
        }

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
            size,
            created: metadata.created().ok(),
            modified,
        });
    }
    Ok(summary)
}

pub fn extension_matches(name: &str, category: Category) -> bool {
    if category == Category::Everything {
        return true;
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let group: &[&str] = match category {
        Category::Everything => return true,
        Category::Documents => &[
            "doc", "docx", "odt", "rtf", "txt", "md", "pdf", "xls", "xlsx", "ods", "ppt", "pptx",
            "odp", "csv",
        ],
        Category::Images => &[
            "png", "jpg", "jpeg", "gif", "bmp", "svg", "webp", "tif", "tiff", "ico", "avif",
        ],
        Category::Music => &[
            "mp3", "flac", "wav", "ogg", "oga", "m4a", "aac", "opus", "wma", "aiff",
        ],
        Category::Videos => &[
            "mp4", "mkv", "avi", "mov", "webm", "m4v", "wmv", "mpg", "mpeg", "ogv", "3gp",
        ],
    };
    group.contains(&ext.as_str())
}

pub fn compare_results(a: &SearchResult, b: &SearchResult, column: usize) -> CmpOrdering {
    match column {
        0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        1 => a.extension.to_lowercase().cmp(&b.extension.to_lowercase()),
        2 => a.path.to_lowercase().cmp(&b.path.to_lowercase()),
        3 => format!("{:?}", a.kind).cmp(&format!("{:?}", b.kind)),
        4 => a.size.cmp(&b.size),
        5 => a.created.cmp(&b.created),
        6 => a.modified.cmp(&b.modified),
        _ => CmpOrdering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_is_case_insensitive_and_literal() {
        let re = compile_query("A+B", false).unwrap().unwrap();
        assert!(re.is_match("prefix a+b suffix"));
        assert!(!re.is_match("AAAB"));
    }

    #[test]
    fn regex_is_case_insensitive_and_invalid_patterns_fail() {
        assert!(
            compile_query("report\\.pdf$", true)
                .unwrap()
                .unwrap()
                .is_match("REPORT.PDF")
        );
        assert!(compile_query("[", true).is_err());
    }

    #[test]
    fn categories_match_common_extensions_without_case_sensitivity() {
        assert!(extension_matches("Resume.PDF", Category::Documents));
        assert!(extension_matches("photo.webp", Category::Images));
        assert!(extension_matches("track.FLAC", Category::Music));
        assert!(extension_matches("clip.mkv", Category::Videos));
        assert!(!extension_matches("archive.zip", Category::Documents));
        assert!(extension_matches("archive.zip", Category::Everything));
    }

    #[test]
    fn depth_and_disabled_filters_are_applied_during_scan() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("one/two")).unwrap();
        std::fs::write(temp.path().join("top.txt"), b"x").unwrap();
        std::fs::write(temp.path().join("one/inside.txt"), b"x").unwrap();
        std::fs::write(temp.path().join("one/two/deep.txt"), b"x").unwrap();
        let options = SearchOptions {
            root: temp.path().to_path_buf(),
            query: String::new(),
            regex: false,
            files_only: true,
            category: Category::Everything,
            min_size: 0,
            max_size: 0,
            max_depth: 1,
            modified_within_days: 0,
        };
        let mut names = Vec::new();
        let count = scan(&options, &AtomicBool::new(false), |result| {
            names.push(result.name)
        })
        .unwrap();
        assert_eq!(count.count, 2);
        assert!(names.contains(&"top.txt".to_string()));
        assert!(names.contains(&"inside.txt".to_string()));
        assert!(!names.contains(&"deep.txt".to_string()));
    }

    #[test]
    fn cancellation_and_size_filters_are_honored() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("small.txt"), b"x").unwrap();
        std::fs::write(temp.path().join("large.txt"), b"1234").unwrap();
        let mut options = SearchOptions {
            root: temp.path().to_path_buf(),
            query: String::new(),
            regex: false,
            files_only: true,
            category: Category::Everything,
            min_size: 2,
            max_size: 0,
            max_depth: 3,
            modified_within_days: 0,
        };
        let mut names = Vec::new();
        let summary = scan(&options, &AtomicBool::new(false), |result| {
            names.push(result.name)
        })
        .unwrap();
        assert_eq!(summary.count, 1);
        assert_eq!(names, ["large.txt"]);

        options.min_size = 0;
        options.max_size = 2;
        let mut limited = Vec::new();
        let summary = scan(&options, &AtomicBool::new(false), |result| {
            limited.push(result.name)
        })
        .unwrap();
        assert_eq!(summary.count, 1);
        assert_eq!(limited, ["small.txt"]);

        let mut cancelled_names = Vec::new();
        let summary = scan(&options, &AtomicBool::new(true), |result| {
            cancelled_names.push(result.name)
        })
        .unwrap();
        assert_eq!(summary.count, 0);
        assert!(cancelled_names.is_empty());
    }

    #[test]
    fn modified_within_filter_includes_recent_files() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("recent.txt"), b"x").unwrap();
        let options = SearchOptions {
            root: temp.path().to_path_buf(),
            query: String::new(),
            regex: false,
            files_only: true,
            category: Category::Everything,
            min_size: 0,
            max_size: 0,
            max_depth: 0,
            modified_within_days: 1,
        };
        let summary = scan(&options, &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(summary.count, 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directories_are_not_traversed() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("hidden.txt"), b"x").unwrap();
        symlink(&outside, root.join("linked")).unwrap();
        let options = SearchOptions {
            root,
            query: String::new(),
            regex: false,
            files_only: true,
            category: Category::Everything,
            min_size: 0,
            max_size: 0,
            max_depth: 0,
            modified_within_days: 0,
        };
        let mut names = Vec::new();
        scan(&options, &AtomicBool::new(false), |result| {
            names.push(result.name)
        })
        .unwrap();
        assert!(!names.contains(&"hidden.txt".to_string()));
    }
}
