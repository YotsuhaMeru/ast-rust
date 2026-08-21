use anyhow::{Context, Result};
use artemis_ast_runtime::pfs::{self, Archive, Entry, ReadJob};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone)]
pub struct AssetSource(Rc<AssetSourceInner>);

struct AssetSourceInner {
    kind: AssetSourceKind,
    save_path: PathBuf,
    external_root: PathBuf,
}

enum AssetSourceKind {
    Directory(PathBuf),
    Archives {
        archives: Vec<RefCell<Archive>>,
        entries: HashMap<String, ArchiveEntry>,
    },
}

#[derive(Clone)]
struct ArchiveEntry {
    archive: usize,
    entry: Entry,
}

pub enum AssetReadJob {
    File(PathBuf),
    Archive(ReadJob),
}

impl AssetReadJob {
    pub fn read(self) -> Result<Vec<u8>> {
        match self {
            Self::File(path) => {
                fs::read(&path).with_context(|| format!("failed to read asset {}", path.display()))
            }
            Self::Archive(job) => job.read(),
        }
    }
}

impl AssetSource {
    pub fn open(path: &Path) -> Result<Self> {
        let external_root = if path.is_dir() {
            path.to_path_buf()
        } else {
            effective_parent(path).to_path_buf()
        };
        Self::open_with_external_root(path, external_root)
    }

    pub fn open_with_external_root(path: &Path, external_root: PathBuf) -> Result<Self> {
        if path.is_dir() {
            return Ok(Self(Rc::new(AssetSourceInner {
                kind: AssetSourceKind::Directory(path.to_path_buf()),
                save_path: external_root.join("rust_savedata.json"),
                external_root,
            })));
        }

        let base = pfs::base_archive_path(path)?;
        let archive_paths = pfs::discover_archive_set(&base)?;
        let mut archives = Vec::with_capacity(archive_paths.len());
        let mut entries = HashMap::new();

        for archive_path in &archive_paths {
            let archive = Archive::open(archive_path).with_context(|| {
                format!("failed to open PFS archive {}", archive_path.display())
            })?;
            let archive_index = archives.len();
            for entry in archive.entries() {
                entries.insert(
                    normalize_str(entry.path()),
                    ArchiveEntry {
                        archive: archive_index,
                        entry: entry.clone(),
                    },
                );
            }
            archives.push(RefCell::new(archive));
        }

        Ok(Self(Rc::new(AssetSourceInner {
            kind: AssetSourceKind::Archives { archives, entries },
            save_path: external_root.join("rust_savedata.json"),
            external_root,
        })))
    }

    pub fn contains(&self, path: &str) -> bool {
        match &self.0.kind {
            AssetSourceKind::Directory(root) => root.join(native_path(path)).is_file(),
            AssetSourceKind::Archives { entries, .. } => entries.contains_key(&normalize_str(path)),
        }
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        match &self.0.kind {
            AssetSourceKind::Directory(root) => {
                let physical = root.join(native_path(path));
                fs::read(&physical)
                    .with_context(|| format!("failed to read asset {}", physical.display()))
            }
            AssetSourceKind::Archives {
                archives, entries, ..
            } => {
                let key = normalize_str(path);
                let entry = entries
                    .get(&key)
                    .with_context(|| format!("asset was not found in PFS archives: {path}"))?;
                archives[entry.archive]
                    .borrow_mut()
                    .read_entry(&entry.entry)
                    .with_context(|| format!("failed to read PFS asset {path}"))
            }
        }
    }

    pub fn read_job(&self, path: &str) -> Result<AssetReadJob> {
        match &self.0.kind {
            AssetSourceKind::Directory(root) => {
                let physical = root.join(native_path(path));
                anyhow::ensure!(physical.is_file(), "asset was not found: {path}");
                Ok(AssetReadJob::File(physical))
            }
            AssetSourceKind::Archives {
                archives, entries, ..
            } => {
                let entry = entries
                    .get(&normalize_str(path))
                    .with_context(|| format!("asset was not found in PFS archives: {path}"))?;
                Ok(AssetReadJob::Archive(
                    archives[entry.archive].borrow().read_job(&entry.entry),
                ))
            }
        }
    }

    pub fn read_string(&self, path: &str) -> Result<String> {
        String::from_utf8(self.read(path)?)
            .with_context(|| format!("asset is not valid UTF-8: {path}"))
    }

    pub fn list_scripts(&self) -> Result<Vec<String>> {
        let mut scripts = match &self.0.kind {
            AssetSourceKind::Directory(root) => fs::read_dir(root.join("script"))?
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect::<Vec<_>>(),
            AssetSourceKind::Archives { entries, .. } => entries
                .keys()
                .filter_map(|path| path.strip_prefix("script/"))
                .filter(|path| !path.contains('/'))
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        };
        scripts.retain(|name| {
            name.to_ascii_lowercase().ends_with(".ast")
                && !name.starts_with("scene_")
                && name != "brandlogo.ast"
        });
        scripts.sort();
        scripts.dedup();
        Ok(scripts)
    }

    pub fn save_path(&self) -> &Path {
        &self.0.save_path
    }

    /// Resolves a loose asset in the active game's external resource directory.
    pub fn external_path(&self, path: &str) -> PathBuf {
        self.0.external_root.join(native_path(path))
    }

    pub fn description(&self) -> String {
        match &self.0.kind {
            AssetSourceKind::Directory(root) => root.display().to_string(),
            AssetSourceKind::Archives { archives, .. } => {
                format!("PFS archive set ({} files)", archives.len())
            }
        }
    }
}

fn effective_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn normalize_str(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn native_path(path: &str) -> PathBuf {
    path.split(['/', '\\']).collect()
}

#[cfg(test)]
mod tests {
    use super::{AssetSource, effective_parent, normalize_str};
    use artemis_ast_runtime::pfs::{self, ArchiveBuilder};
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    #[test]
    fn accepts_base_and_numbered_patch_paths() {
        assert_eq!(
            pfs::base_archive_path(Path::new("root.pfs")).unwrap(),
            Path::new("root.pfs")
        );
        assert_eq!(
            pfs::base_archive_path(Path::new("root.pfs.010")).unwrap(),
            Path::new("root.pfs")
        );
        assert!(pfs::base_archive_path(Path::new("root.pfs.bad")).is_err());
    }

    #[test]
    fn uses_current_directory_for_a_bare_archive_name() {
        assert_eq!(effective_parent(Path::new("root.pfs")), Path::new("."));
        assert_eq!(
            effective_parent(Path::new("archives/root.pfs")),
            Path::new("archives")
        );
    }

    #[test]
    fn normalizes_archive_paths() {
        assert_eq!(
            normalize_str("\\Script\\GAMESTART.AST"),
            "script/gamestart.ast"
        );
    }

    #[test]
    fn overlays_numbered_patches_in_numeric_order() {
        let directory = std::env::temp_dir().join(format!(
            "artemis-pfs-overlay-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();

        for (archive_name, contents) in [
            ("root.pfs", "base"),
            ("root.pfs.002", "patch-2"),
            ("root.pfs.010", "patch-10"),
        ] {
            let input = directory.join(format!("input-{archive_name}"));
            fs::create_dir_all(input.join("script")).unwrap();
            fs::write(input.join("script/gamestart.ast"), contents).unwrap();
            let mut builder = ArchiveBuilder::new();
            builder.add_dir(&input).unwrap();
            builder.write(directory.join(archive_name)).unwrap();
        }

        let assets = AssetSource::open(&directory.join("root.pfs.002")).unwrap();
        assert_eq!(
            assets.read_string("script/gamestart.ast").unwrap(),
            "patch-10"
        );

        fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn uses_explicit_external_root_for_loose_files_and_saves() {
        let directory = std::env::temp_dir().join(format!(
            "artemis-external-root-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let assets_root = directory.join("dev/unpacked_assets_sample");
        let external_root = directory.join("gamepfs/sample");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&assets_root).unwrap();
        fs::create_dir_all(&external_root).unwrap();

        let assets =
            AssetSource::open_with_external_root(&assets_root, external_root.clone()).unwrap();

        assert_eq!(assets.save_path(), external_root.join("rust_savedata.json"));
        assert_eq!(
            assets.external_path("movie/mb/opening.mp4"),
            external_root.join(PathBuf::from("movie/mb/opening.mp4"))
        );
        fs::remove_dir_all(directory).unwrap();
    }
}
