//! The compaction core, shared by all shells (CLI now; web service and GUI later).
//!
//! [`compact`] streams from a reader to a writer, so large packages are never held in memory.
//! Where the output ends up (file, HTTP response, ...) is the caller's business.

pub mod content;
pub mod dedup;
pub mod libraries;
pub mod package;

use crate::report::Report;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom, Write};
use zip::result::ZipError;
use zip::{ZipArchive, ZipWriter};

/// Which compactions to perform.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// `-c` / `--content`: remove duplicate content files and repoint their references.
    pub content: bool,
    /// `-l` / `--libraries`: remove all library folders.
    pub libraries: bool,
    /// Size limits for untrusted input (web service). `None`: no limits (CLI, GUI).
    pub limits: Option<Limits>,
}

impl Options {
    pub fn any(&self) -> bool {
        self.content || self.libraries
    }
}

/// Zip-bomb protection: limits checked before anything is decompressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum number of entries in the archive.
    pub max_entries: usize,
    /// Maximum total uncompressed size (sum of all declared entry sizes), in bytes.
    pub max_uncompressed: u64,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Zip(ZipError),
    /// The archive is a valid zip but not an H5P package.
    NotH5p(String),
    /// The archive exceeds the configured [`Limits`].
    LimitExceeded(String),
    /// An entry decompresses to more bytes than it declares (corrupt or malicious archive).
    Corrupt(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Zip(e) => write!(f, "not a readable zip/H5P file: {e}"),
            Error::NotH5p(msg) | Error::LimitExceeded(msg) | Error::Corrupt(msg) => {
                write!(f, "{msg}")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        // Errors raised by `SizeChecked` carry an `Error::Corrupt` message.
        if e.kind() == io::ErrorKind::InvalidData
            && e.get_ref()
                .is_some_and(|inner| inner.is::<OversizedEntry>())
        {
            return Error::Corrupt(e.to_string());
        }
        Error::Io(e)
    }
}

/// Marker error: an entry yielded more bytes than its declared size.
#[derive(Debug)]
struct OversizedEntry(String);

impl fmt::Display for OversizedEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for OversizedEntry {}

/// Reader that fails if more than `remaining` bytes come out. The zip crate only limits the
/// compressed input, so without this an entry could expand far beyond its declared size —
/// which would bypass the [`Limits`] check on declared sizes.
struct SizeChecked<'a, R> {
    inner: R,
    remaining: u64,
    name: &'a str,
}

impl<'a, R: Read> SizeChecked<'a, R> {
    fn new(inner: R, declared: u64, name: &'a str) -> Self {
        Self {
            inner,
            remaining: declared,
            name,
        }
    }
}

impl<R: Read> Read for SizeChecked<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Read at most one byte more than allowed, to detect the overflow.
        let max = self.remaining.saturating_add(1).min(buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..max])?;
        if n as u64 > self.remaining {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                OversizedEntry(format!(
                    "corrupt archive: entry \"{}\" is larger than its declared size",
                    self.name
                )),
            ));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

impl From<ZipError> for Error {
    fn from(e: ZipError) -> Self {
        Error::Zip(e)
    }
}

/// Compact the H5P package read from `input` and write the result to `output`.
pub fn compact<R, W>(mut input: R, output: W, opts: &Options) -> Result<Report, Error>
where
    R: Read + Seek,
    W: Write + Seek,
{
    let input_size = input.seek(SeekFrom::End(0))?;
    input.seek(SeekFrom::Start(0))?;
    let mut archive = ZipArchive::new(input)?;

    if let Some(limits) = opts.limits {
        if archive.len() > limits.max_entries {
            return Err(Error::LimitExceeded(format!(
                "package has {} entries; the limit is {}",
                archive.len(),
                limits.max_entries
            )));
        }
    }

    // Normalised entry names, in archive order (raw access: nothing is decompressed here).
    let mut names = Vec::with_capacity(archive.len());
    let mut declared_total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        declared_total = declared_total.saturating_add(entry.size());
        names.push(package::normalize_name(entry.name()));
    }

    if let Some(limits) = opts.limits {
        if declared_total > limits.max_uncompressed {
            return Err(Error::LimitExceeded(format!(
                "package uncompresses to {declared_total} bytes; the limit is {} bytes",
                limits.max_uncompressed
            )));
        }
    }

    if !names.iter().any(|n| n == "h5p.json") {
        return Err(Error::NotH5p(
            "not an H5P package: h5p.json is missing at the top level".into(),
        ));
    }

    let mut report = Report {
        input_size,
        ..Report::default()
    };

    let remove: BTreeSet<String> = if opts.libraries {
        let libs = libraries::library_folders(names.iter().map(String::as_str));
        let unknown: BTreeSet<&str> = names
            .iter()
            .filter_map(|n| libraries::top_folder(n))
            .filter(|f| *f != "content" && !libs.contains(*f))
            .collect();
        for folder in unknown {
            report.warnings.push(format!(
                "Folder \"{folder}\" is neither content nor a library (no library.json); kept as is."
            ));
        }
        report.libraries_removed = libs.len();
        libs
    } else {
        BTreeSet::new()
    };

    let dedup = if opts.content {
        let plan = plan_content(&mut archive, &names, &mut report.warnings)?;
        report.duplicates_removed = plan.remove.len();
        plan
    } else {
        ContentPlan::default()
    };

    let mut writer = ZipWriter::new(output);
    for (i, name) in names.iter().enumerate() {
        let entry = archive.by_index(i)?;
        // -D: no directory entries in the output.
        if name.ends_with('/') || entry.is_dir() {
            continue;
        }
        if libraries::top_folder(name).is_some_and(|f| remove.contains(f))
            || dedup.remove.contains(name)
        {
            continue;
        }
        let options = package::options_for(name, entry.last_modified(), entry.size());
        writer.start_file(name.as_str(), options)?;
        match (&dedup.content_json, name == CONTENT_JSON) {
            (Some(rewritten), true) => writer.write_all(rewritten)?,
            _ => {
                let declared = entry.size();
                io::copy(&mut SizeChecked::new(entry, declared, name), &mut writer)?;
            }
        }
    }
    let mut output = writer.finish()?;
    // Flush explicitly: a buffered writer dropped later would swallow write errors.
    output.flush()?;
    report.output_size = output.stream_position()?;

    Ok(report)
}

const CONTENT_JSON: &str = "content/content.json";

/// What `-c` changes: entries to drop, and the new `content.json` (only if a reference changed;
/// otherwise the original bytes are copied verbatim).
#[derive(Default)]
struct ContentPlan {
    remove: HashSet<String>,
    content_json: Option<Vec<u8>>,
}

fn plan_content<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    names: &[String],
    warnings: &mut Vec<String>,
) -> Result<ContentPlan, Error> {
    let Some(json_index) = names.iter().position(|n| n == CONTENT_JSON) else {
        return Err(Error::NotH5p(format!(
            "not an H5P package: {CONTENT_JSON} is missing"
        )));
    };
    let mut json = Vec::new();
    let entry = archive.by_index(json_index)?;
    let declared = entry.size();
    SizeChecked::new(entry, declared, CONTENT_JSON).read_to_end(&mut json)?;
    let mut value: serde_json::Value = serde_json::from_slice(&json)
        .map_err(|e| Error::NotH5p(format!("{CONTENT_JSON} is not valid JSON: {e}")))?;

    // Every file below content/ except content.json, grouped by its immediate subfolder.
    let mut candidates = Vec::new();
    let mut index_of = std::collections::HashMap::new();
    for (i, name) in names.iter().enumerate() {
        let Some(rel) = name.strip_prefix("content/") else {
            continue;
        };
        if name == CONTENT_JSON || name.ends_with('/') {
            continue;
        }
        let folder = rel.split_once('/').map(|(f, _)| f).unwrap_or("");
        candidates.push(dedup::Candidate {
            path: rel.to_string(),
            folder: folder.to_string(),
            size: archive.by_index_raw(i)?.size(),
        });
        index_of.insert(rel.to_string(), i);
    }

    let map = dedup::duplicate_map(&candidates, |rel| {
        let mut hasher = Sha256::new();
        let entry = archive.by_index(index_of[rel]).map_err(io::Error::other)?;
        let declared = entry.size();
        io::copy(&mut SizeChecked::new(entry, declared, rel), &mut hasher)?;
        Ok(hasher.finalize().into())
    })?;

    let changed = content::rewrite_references(&mut value, &map) > 0;

    let existing: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut missing: BTreeSet<&str> = BTreeSet::new();
    for path in content::path_references(&value) {
        if !existing.contains(format!("content/{path}").as_str()) {
            missing.insert(path);
        }
    }
    for path in missing {
        warnings.push(format!(
            "{CONTENT_JSON} references a file that is missing: {path}"
        ));
    }

    Ok(ContentPlan {
        remove: map.keys().map(|rel| format!("content/{rel}")).collect(),
        content_json: if changed {
            Some(serde_json::to_vec(&value).map_err(io::Error::other)?)
        } else {
            None
        },
    })
}
