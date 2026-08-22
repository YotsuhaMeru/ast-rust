use crate::{
    config::GameConfig,
    pfs::{self, Archive, Entry, ReadJob},
};
use anyhow::{Context, Result};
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
    config: GameConfig,
    save_path: PathBuf,
    external_root: PathBuf,
    unpacked_root: Option<PathBuf>,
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
        let result = match self {
            Self::File(path) => {
                fs::read(&path).with_context(|| format!("failed to read asset {}", path.display()))
            }
            Self::Archive(job) => job.read(),
        };
        log_load_error("asset preload", &result);
        result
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
        let unpacked_root = matching_unpacked_root(path, &external_root);
        let kind = if path.is_dir() {
            AssetSourceKind::Directory(path.to_path_buf())
        } else {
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
            AssetSourceKind::Archives { archives, entries }
        };

        let mut source = Self(Rc::new(AssetSourceInner {
            kind,
            config: GameConfig::default(),
            save_path: external_root.join("rust_savedata.json"),
            external_root,
            unpacked_root,
        }));
        const TABLE_PATH: &str = "system/table/list_windows.tbl";
        const JAPANESE_TABLE_PATH: &str = "system/table/list_windows_ja.tbl";
        const LEGACY_STAFF_PATH: &str = "system/extend/staff.lua";
        if source.contains(TABLE_PATH) {
            let table = source.read_string(TABLE_PATH)?;
            let mut config = GameConfig::from_table_source(&table, TABLE_PATH)?;
            if source.contains(JAPANESE_TABLE_PATH) {
                let language_table = source.read_string(JAPANESE_TABLE_PATH)?;
                config.apply_language_table_source(&language_table, JAPANESE_TABLE_PATH, "ja")?;
            }
            if source.contains(LEGACY_STAFF_PATH) {
                let staff_extension = source.read_string(LEGACY_STAFF_PATH)?;
                config.apply_staff_extension_source(&staff_extension, LEGACY_STAFF_PATH)?;
            }
            Rc::get_mut(&mut source.0)
                .expect("new asset source must be uniquely owned")
                .config = config;
        }
        if source.0.config.game_title.is_empty()
            && let Some(game_name) = source
                .0
                .external_root
                .file_name()
                .and_then(|name| name.to_str())
        {
            Rc::get_mut(&mut source.0)
                .expect("new asset source must be uniquely owned")
                .config
                .game_title = game_name.to_owned();
        }
        Ok(source)
    }

    pub fn contains(&self, path: &str) -> bool {
        match &self.0.kind {
            AssetSourceKind::Directory(root) => root.join(native_path(path)).is_file(),
            AssetSourceKind::Archives { entries, .. } => entries.contains_key(&normalize_str(path)),
        }
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        let result = match &self.0.kind {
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
                    .with_context(|| format!("asset was not found in PFS archives: {path}"));
                match entry {
                    Ok(entry) => archives[entry.archive]
                        .borrow_mut()
                        .read_entry(&entry.entry)
                        .with_context(|| format!("failed to read PFS asset {path}")),
                    Err(error) => Err(error),
                }
            }
        };
        log_load_error("asset", &result);
        result
    }

    pub fn read_job(&self, path: &str) -> Result<AssetReadJob> {
        let result = match &self.0.kind {
            AssetSourceKind::Directory(root) => {
                let physical = root.join(native_path(path));
                if physical.is_file() {
                    Ok(AssetReadJob::File(physical))
                } else {
                    Err(anyhow::anyhow!("asset was not found: {path}"))
                }
            }
            AssetSourceKind::Archives {
                archives, entries, ..
            } => match entries.get(&normalize_str(path)) {
                Some(entry) => Ok(AssetReadJob::Archive(
                    archives[entry.archive].borrow().read_job(&entry.entry),
                )),
                None => Err(anyhow::anyhow!(
                    "asset was not found in PFS archives: {path}"
                )),
            },
        };
        log_load_error("asset preload request", &result);
        result
    }

    pub fn read_string(&self, path: &str) -> Result<String> {
        String::from_utf8(self.read(path)?)
            .with_context(|| format!("asset is not valid UTF-8: {path}"))
    }

    pub fn read_shift_jis_string(&self, path: &str) -> Result<String> {
        let bytes = self.read(path)?;
        let (source, had_errors) = encoding_rs::SHIFT_JIS.decode_without_bom_handling(&bytes);
        anyhow::ensure!(!had_errors, "asset is not valid Shift-JIS: {path}");
        Ok(source.into_owned())
    }

    pub fn list_scripts(&self) -> Result<Vec<String>> {
        let mut scripts = self.list_all_scripts()?;
        let extension = self.0.config.script_extension.to_ascii_lowercase();
        let brand_script = self.0.config.brand_script_name().to_ascii_lowercase();
        let pack_script = format!("pack{extension}");
        scripts.retain(|name| {
            let lower = name.to_ascii_lowercase();
            !lower.starts_with("scene_") && lower != brand_script && lower != pack_script
        });
        Ok(scripts)
    }

    /// Lists every top-level AST, including launcher-hidden brand, scene, and pack scripts.
    pub fn list_all_scripts(&self) -> Result<Vec<String>> {
        let script_path = self.0.config.script_path.trim_end_matches('/');
        let archive_prefix = format!("{}/", normalize_str(script_path));
        let mut scripts = match &self.0.kind {
            AssetSourceKind::Directory(root) => fs::read_dir(root.join(native_path(script_path)))?
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect::<Vec<_>>(),
            AssetSourceKind::Archives { entries, .. } => entries
                .keys()
                .filter_map(|path| path.strip_prefix(&archive_prefix))
                .filter(|path| !path.contains('/'))
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        };
        let extension = self.0.config.script_extension.to_ascii_lowercase();
        scripts.retain(|name| name.to_ascii_lowercase().ends_with(&extension));
        scripts.sort();
        scripts.dedup();
        Ok(scripts)
    }

    pub fn config(&self) -> &GameConfig {
        &self.0.config
    }

    pub fn save_path(&self) -> &Path {
        &self.0.save_path
    }

    /// Resolves a loose asset in the active game's external resource directory.
    pub fn external_path(&self, path: &str) -> PathBuf {
        self.0.external_root.join(native_path(path))
    }

    /// Resolves an unpacked source file before falling back to the external resource directory.
    ///
    /// Files consumed by external tools, such as video decoders, need a physical path. During
    /// development those original files live in the unpacked asset directory even when the active
    /// game data comes from PFS archives and converted resources use a separate external root.
    pub fn loose_file_path(&self, path: &str) -> Option<PathBuf> {
        let relative = native_path(path);
        if let AssetSourceKind::Directory(root) = &self.0.kind {
            let source = root.join(&relative);
            if source.is_file() {
                return Some(source);
            }
        }
        if let Some(root) = &self.0.unpacked_root {
            let source = root.join(&relative);
            if source.is_file() {
                return Some(source);
            }
        }
        let external = self.0.external_root.join(relative);
        external.is_file().then_some(external)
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

fn log_load_error<T>(operation: &str, result: &Result<T>) {
    if let Err(error) = result {
        eprintln!("[load error] {operation}: {error:#}");
    }
}

fn effective_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn matching_unpacked_root(path: &Path, external_root: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    let game = external_root.file_name()?.to_str()?;
    let project_root = external_root.parent()?.parent()?;
    let unpacked = project_root
        .join("dev")
        .join(format!("unpacked_assets_{game}"));
    unpacked.is_dir().then_some(unpacked)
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
    use crate::pfs::{self, ArchiveBuilder};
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
    fn launcher_filter_preserves_all_scripts_for_diagnostics() {
        let directory = std::env::temp_dir().join(format!(
            "artemis-all-script-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("script")).unwrap();
        for name in [
            "gamestart.ast",
            "brandlogo.ast",
            "scene_test.ast",
            "pack.ast",
        ] {
            fs::write(directory.join("script").join(name), "ast={{{\"return\"}}}").unwrap();
        }

        let assets = AssetSource::open(&directory).unwrap();

        assert_eq!(assets.list_scripts().unwrap(), ["gamestart.ast"]);
        assert_eq!(assets.list_all_scripts().unwrap().len(), 4);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn opens_totsu_development_assets_with_lua_long_strings() {
        let root = Path::new("dev/unpacked_assets_totsu");
        if !root.is_dir() {
            return;
        }

        let assets = AssetSource::open(root).unwrap();
        let scripts = assets.list_scripts().unwrap();

        assert_eq!(assets.config().game_title, "unpacked_assets_totsu");
        assert_eq!(assets.config().message_name_mode, "img");
        assert!(
            !scripts
                .iter()
                .any(|name| name.eq_ignore_ascii_case("pack.ast"))
        );
        assert!(scripts.iter().any(|name| name.ends_with(".ast")));
    }

    #[test]
    fn archive_source_resolves_loose_files_from_matching_unpacked_assets() {
        let directory = std::env::temp_dir().join(format!(
            "artemis-archive-loose-file-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let archive_input = directory.join("archive-input");
        let external_root = directory.join("gamepfs/sample");
        let unpacked_root = directory.join("dev/unpacked_assets_sample");
        let archive = external_root.join("root.pfs");
        let video = unpacked_root.join("image/anime/snow03.ogv");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(archive_input.join("script")).unwrap();
        fs::create_dir_all(&external_root).unwrap();
        fs::create_dir_all(video.parent().unwrap()).unwrap();
        fs::write(archive_input.join("script/gamestart.ast"), "ast={}").unwrap();
        fs::write(&video, []).unwrap();
        let mut builder = ArchiveBuilder::new();
        builder.add_dir(&archive_input).unwrap();
        builder.write(&archive).unwrap();

        let assets = AssetSource::open_with_external_root(&archive, external_root).unwrap();

        assert_eq!(
            assets.loose_file_path("image/anime/snow03.ogv"),
            Some(video)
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

        assert_eq!(assets.config().game_title, "sample");
        assert_eq!(assets.save_path(), external_root.join("rust_savedata.json"));
        assert_eq!(
            assets.external_path("movie/mb/opening.mp4"),
            external_root.join(PathBuf::from("movie/mb/opening.mp4"))
        );
        fs::create_dir_all(assets_root.join("image/anime")).unwrap();
        let original_video = assets_root.join("image/anime/eyecatch.ogv");
        fs::write(&original_video, []).unwrap();
        assert_eq!(
            assets.loose_file_path("image/anime/eyecatch.ogv"),
            Some(original_video)
        );
        fs::remove_dir_all(directory).unwrap();
    }
}
