use super::{
    crypto::{derive_key, xor_at},
    format::{INDEX_DATA_START, Version, index_file_size},
};
use anyhow::{Context, Result, bail};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

const BUFFER_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone)]
struct SourceEntry {
    source: PathBuf,
    archive_path: String,
    size: u32,
}

#[derive(Debug, Default)]
pub struct ArchiveBuilder {
    files: Vec<(PathBuf, String)>,
}

impl ArchiveBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file_as(
        &mut self,
        source: impl AsRef<Path>,
        archive_path: impl AsRef<str>,
    ) -> Result<&mut Self> {
        let source = source.as_ref();
        anyhow::ensure!(
            source.is_file(),
            "input is not a file: {}",
            source.display()
        );
        let archive_path = canonical_archive_path(archive_path.as_ref())?;
        self.files.push((source.to_path_buf(), archive_path));
        Ok(self)
    }

    pub fn add_dir(&mut self, directory: impl AsRef<Path>) -> Result<&mut Self> {
        let directory = directory.as_ref();
        anyhow::ensure!(
            directory.is_dir(),
            "input is not a directory: {}",
            directory.display()
        );
        for entry in WalkDir::new(directory).follow_links(false) {
            let entry = entry?;
            if !entry.file_type().is_file() {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(directory)
                .context("failed to form relative archive path")?;
            let archive_path = path_to_archive_name(relative)?;
            self.files.push((entry.path().to_path_buf(), archive_path));
        }
        Ok(self)
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn write(&self, output: impl AsRef<Path>) -> Result<()> {
        anyhow::ensure!(!self.files.is_empty(), "cannot create an empty PFS archive");
        let mut entries = self
            .files
            .iter()
            .map(|(source, archive_path)| {
                let length = fs::metadata(source)?.len();
                let size = u32::try_from(length)
                    .with_context(|| format!("file is larger than 4 GiB: {}", source.display()))?;
                Ok(SourceEntry {
                    source: source.clone(),
                    archive_path: archive_path.clone(),
                    size,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        entries.sort_by(|left, right| left.archive_path.cmp(&right.archive_path));
        for pair in entries.windows(2) {
            anyhow::ensure!(
                pair[0].archive_path != pair[1].archive_path,
                "duplicate PFS archive path: {}",
                pair[0].archive_path
            );
        }

        let metadata = entries
            .iter()
            .map(|entry| (entry.archive_path.clone(), entry.size))
            .collect::<Vec<_>>();
        let index_size = index_file_size(&metadata)?;
        let header = build_header(&metadata, index_size)?;
        debug_assert_eq!(header.len(), INDEX_DATA_START + index_size as usize);
        let key = derive_key(&header[INDEX_DATA_START..]);

        let output = output.as_ref();
        let mut writer = File::create(output)
            .with_context(|| format!("failed to create PFS archive {}", output.display()))?;
        writer.write_all(&header)?;
        let mut buffer = vec![0_u8; BUFFER_SIZE];
        for entry in entries {
            let mut input = File::open(&entry.source)?;
            let mut remaining = u64::from(entry.size);
            let mut position = 0_u64;
            while remaining != 0 {
                let count = usize::try_from(remaining.min(buffer.len() as u64))
                    .expect("bounded by buffer length");
                input.read_exact(&mut buffer[..count])?;
                xor_at(&mut buffer[..count], &key, position);
                writer.write_all(&buffer[..count])?;
                remaining -= count as u64;
                position += count as u64;
            }
        }
        writer.flush()?;
        Ok(())
    }
}

fn build_header(entries: &[(String, u32)], index_size: u32) -> Result<Vec<u8>> {
    let count = u32::try_from(entries.len()).context("too many PFS entries")?;
    let mut header = Vec::with_capacity(INDEX_DATA_START + index_size as usize);
    header.extend_from_slice(&Version::Pf8.magic());
    header.extend_from_slice(&index_size.to_le_bytes());
    header.extend_from_slice(&count.to_le_bytes());

    let mut data_offset = index_size
        .checked_add(INDEX_DATA_START as u32)
        .context("PFS data offset overflows")?;
    let mut reserved_field_offsets = Vec::with_capacity(entries.len());
    for (name, size) in entries {
        let name_size = u32::try_from(name.len()).context("PFS entry name is too long")?;
        header.extend_from_slice(&name_size.to_le_bytes());
        header.extend_from_slice(name.as_bytes());
        reserved_field_offsets.push(
            u32::try_from(header.len() - INDEX_DATA_START)
                .context("PFS index entry offset overflows")?,
        );
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&data_offset.to_le_bytes());
        header.extend_from_slice(&size.to_le_bytes());
        data_offset = data_offset
            .checked_add(*size)
            .context("PFS archive data exceeds 4 GiB offsets")?;
    }

    let offset_table_position =
        u32::try_from(header.len() - INDEX_DATA_START).context("PFS table offset overflows")?;
    header.extend_from_slice(&(count + 1).to_le_bytes());
    for offset in reserved_field_offsets {
        header.extend_from_slice(&offset.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
    }
    header.extend_from_slice(&[0_u8; 8]);
    header.extend_from_slice(&offset_table_position.to_le_bytes());
    anyhow::ensure!(
        header.len() == INDEX_DATA_START + index_size as usize,
        "internal PFS index size mismatch"
    );
    Ok(header)
}

fn path_to_archive_name(path: &Path) -> Result<String> {
    let components = path
        .components()
        .map(|component| {
            component
                .as_os_str()
                .to_str()
                .context("PFS paths must be valid UTF-8")
        })
        .collect::<Result<Vec<_>>>()?;
    canonical_archive_path(&components.join("/"))
}

fn canonical_archive_path(path: &str) -> Result<String> {
    if path.is_empty() || path.contains('\0') {
        bail!("PFS archive path must not be empty or contain NUL");
    }
    let normalized = path.replace('\\', "/");
    let mut components = Vec::new();
    for (index, component) in normalized.split('/').enumerate() {
        if component.is_empty() || component == "." || component == ".." {
            bail!("invalid PFS archive path: {path:?}");
        }
        if index == 0 && component.contains(':') {
            bail!("PFS archive path must be relative: {path:?}");
        }
        components.push(component);
    }
    Ok(components.join("/"))
}

#[cfg(test)]
mod tests {
    use super::{ArchiveBuilder, canonical_archive_path};
    use std::{fs, path::PathBuf};

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "artemis-pfs-writer-{name}-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn canonicalizes_windows_separators() {
        assert_eq!(
            canonical_archive_path("script\\game.ast").unwrap(),
            "script/game.ast"
        );
        assert!(canonical_archive_path("../game.ast").is_err());
    }

    #[test]
    fn adds_a_file_under_an_explicit_archive_path() {
        let directory = temporary_directory("explicit-file");
        let source = directory.join("source.txt");
        fs::write(&source, b"PFS data").unwrap();

        let mut builder = ArchiveBuilder::new();
        builder.add_file_as(&source, "nested\\renamed.txt").unwrap();

        assert_eq!(builder.file_count(), 1);
        builder.write(directory.join("output.pfs")).unwrap();
        fs::remove_dir_all(directory).unwrap();
    }
}
