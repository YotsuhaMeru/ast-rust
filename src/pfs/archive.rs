use super::{
    crypto::{KEY_SIZE, derive_key, xor_at},
    format::{HEADER_SIZE, INDEX_DATA_START, Version, parse_header, parse_index},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const BUFFER_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    path: String,
    offset: u32,
    size: u32,
}

impl Entry {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn size(&self) -> u32 {
        self.size
    }
}

pub struct Archive {
    path: PathBuf,
    file: File,
    version: Version,
    entries: Vec<Entry>,
    lookup: HashMap<String, usize>,
    key: Option<[u8; KEY_SIZE]>,
}

/// A self-contained PFS read operation that can be sent to a worker thread.
#[derive(Debug, Clone)]
pub struct ReadJob {
    archive_path: PathBuf,
    entry: Entry,
    key: Option<[u8; KEY_SIZE]>,
}

impl ReadJob {
    pub fn read(self) -> Result<Vec<u8>> {
        let mut file = File::open(&self.archive_path).with_context(|| {
            format!("failed to open PFS archive {}", self.archive_path.display())
        })?;
        let mut output = vec![0_u8; self.entry.size as usize];
        file.seek(SeekFrom::Start(u64::from(self.entry.offset)))?;
        file.read_exact(&mut output)?;
        if let Some(key) = &self.key {
            xor_at(&mut output, key, 0);
        }
        Ok(output)
    }
}

impl Archive {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let mut file = File::open(path)
            .with_context(|| format!("failed to open PFS archive {}", path.display()))?;
        let archive_size = file.metadata()?.len();
        let mut header = [0_u8; HEADER_SIZE];
        file.read_exact(&mut header)
            .context("failed to read PFS header")?;
        let (_, index_size, _) = parse_header(&header, archive_size)?;
        let index_end = INDEX_DATA_START
            .checked_add(index_size as usize)
            .context("PFS index size overflows")?;
        let mut index = vec![0_u8; index_end];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut index)
            .context("failed to read PFS index")?;
        let parsed = parse_index(&index, archive_size)?;
        let key = parsed
            .version
            .encrypted()
            .then(|| derive_key(&index[INDEX_DATA_START..index_end]));
        let entries = parsed
            .entries
            .into_iter()
            .map(|raw| Entry {
                path: raw.name,
                offset: raw.offset,
                size: raw.size,
            })
            .collect::<Vec<_>>();
        let mut lookup = HashMap::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            lookup.insert(normalize_lookup_path(&entry.path), index);
        }

        Ok(Self {
            path: path.to_path_buf(),
            file,
            version: parsed.version,
            entries,
            lookup,
            key,
        })
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn contains(&self, path: &str) -> bool {
        self.entry(path).is_some()
    }

    pub fn entry(&self, path: &str) -> Option<&Entry> {
        self.lookup
            .get(&normalize_lookup_path(path))
            .map(|index| &self.entries[*index])
    }

    pub fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        let index = self
            .lookup
            .get(&normalize_lookup_path(path))
            .copied()
            .with_context(|| format!("file was not found in PFS archive: {path}"))?;
        let entry = self.entries[index].clone();
        self.read_entry(&entry)
    }

    /// Creates an independent read operation suitable for a worker thread.
    pub fn read_job(&self, entry: &Entry) -> ReadJob {
        ReadJob {
            archive_path: self.path.clone(),
            entry: entry.clone(),
            key: self.key,
        }
    }

    /// Reads a previously discovered entry without performing another path lookup.
    pub fn read_entry(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        let mut output = vec![0_u8; entry.size as usize];
        self.file.seek(SeekFrom::Start(u64::from(entry.offset)))?;
        self.file.read_exact(&mut output)?;
        if let Some(key) = &self.key {
            xor_at(&mut output, key, 0);
        }
        Ok(output)
    }

    pub fn extract_all(&mut self, output: impl AsRef<Path>) -> Result<usize> {
        let output = output.as_ref();
        fs::create_dir_all(output)
            .with_context(|| format!("failed to create output directory {}", output.display()))?;
        let entries = self.entries.clone();
        let mut buffer = Vec::new();
        for entry in &entries {
            let relative = safe_relative_path(&entry.path)?;
            let destination = output.join(relative);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = File::create(&destination)
                .with_context(|| format!("failed to create {}", destination.display()))?;
            self.read_entry_to(entry, &mut file, &mut buffer)?;
        }
        Ok(entries.len())
    }

    fn read_entry_to(
        &mut self,
        entry: &Entry,
        output: &mut impl Write,
        buffer: &mut Vec<u8>,
    ) -> Result<()> {
        self.file.seek(SeekFrom::Start(u64::from(entry.offset)))?;
        let mut remaining = u64::from(entry.size);
        let mut position = 0_u64;
        buffer.resize(BUFFER_SIZE.min(entry.size as usize).max(1), 0);
        while remaining != 0 {
            let count = usize::try_from(remaining.min(buffer.len() as u64))
                .expect("bounded by buffer length");
            self.file.read_exact(&mut buffer[..count])?;
            if let Some(key) = &self.key {
                xor_at(&mut buffer[..count], key, position);
            }
            output.write_all(&buffer[..count])?;
            remaining -= count as u64;
            position += count as u64;
        }
        Ok(())
    }
}

pub(crate) fn normalize_lookup_path(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

pub(crate) fn safe_relative_path(path: &str) -> Result<PathBuf> {
    if path.is_empty() || path.contains('\0') {
        bail!("unsafe empty or NUL-containing PFS entry path");
    }
    let normalized = path.replace('\\', "/");
    if normalized.starts_with('/') {
        bail!("unsafe absolute PFS entry path: {path:?}");
    }
    let mut result = PathBuf::new();
    for (index, component) in normalized.split('/').enumerate() {
        if component.is_empty() || component == "." || component == ".." {
            bail!("unsafe PFS entry path component in {path:?}");
        }
        if index == 0 && component.contains(':') {
            bail!("unsafe drive or URI prefix in PFS entry path: {path:?}");
        }
        result.push(component);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{Archive, normalize_lookup_path, safe_relative_path};
    use crate::pfs::{ArchiveBuilder, format::Version};
    use std::{fs, path::PathBuf};

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "artemis-pfs-archive-{name}-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn normalizes_archive_lookups() {
        assert_eq!(
            normalize_lookup_path("\\Script\\GAME.AST"),
            "script/game.ast"
        );
    }

    #[test]
    fn rejects_paths_that_can_escape_extraction_root() {
        for path in [
            "../outside.txt",
            "dir/../../outside.txt",
            "/absolute.txt",
            "C:/windows.txt",
            "dir//file.txt",
            "./file.txt",
        ] {
            assert!(safe_relative_path(path).is_err(), "accepted {path:?}");
        }
        assert_eq!(
            safe_relative_path("script\\game.ast").unwrap(),
            PathBuf::from("script").join("game.ast")
        );
    }

    #[test]
    fn round_trips_and_extracts_pf8_data() {
        let directory = temporary_directory("round-trip");
        let input = directory.join("input");
        fs::create_dir_all(input.join("script")).unwrap();
        fs::create_dir_all(input.join("data")).unwrap();
        fs::write(input.join("script/game.ast"), b"ast={}").unwrap();
        let binary = (0..1_100_000_u32)
            .map(|value| (value.wrapping_mul(31) & 0xff) as u8)
            .collect::<Vec<_>>();
        fs::write(input.join("data/large.bin"), &binary).unwrap();

        let archive_path = directory.join("round-trip.pfs");
        let mut builder = ArchiveBuilder::new();
        builder.add_dir(&input).unwrap();
        builder.write(&archive_path).unwrap();

        let mut archive = Archive::open(&archive_path).unwrap();
        assert_eq!(archive.version(), Version::Pf8);
        assert!(archive.contains("SCRIPT\\GAME.AST"));
        assert_eq!(archive.entry("data/large.bin").unwrap().size(), 1_100_000);
        assert_eq!(archive.read("script/game.ast").unwrap(), b"ast={}");
        assert_eq!(archive.read("data/large.bin").unwrap(), binary);

        let entry = archive.entry("data/large.bin").unwrap().clone();
        let job = archive.read_job(&entry);
        let threaded = std::thread::spawn(move || job.read())
            .join()
            .unwrap()
            .unwrap();
        assert_eq!(threaded, binary);

        let output = directory.join("output");
        assert_eq!(archive.extract_all(&output).unwrap(), 2);
        assert_eq!(fs::read(output.join("script/game.ast")).unwrap(), b"ast={}");
        assert_eq!(fs::read(output.join("data/large.bin")).unwrap(), binary);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn opens_supplied_artemis_archive_when_present() {
        let path = PathBuf::from("root.pfs");
        if !path.is_file() {
            return;
        }

        let archive = Archive::open(path).unwrap();
        assert!(!archive.entries().is_empty());
        assert!(matches!(
            archive.version(),
            Version::Pf2 | Version::Pf6 | Version::Pf8
        ));
        assert!(
            archive
                .entries()
                .iter()
                .all(|entry| !entry.path().is_empty())
        );
    }
}
