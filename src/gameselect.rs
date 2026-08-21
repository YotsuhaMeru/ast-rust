use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

const GAME_DIRECTORY: &str = "gamepfs";
const DEVELOPMENT_DIRECTORY: &str = "dev";
const ARCHIVE_NAME: &str = "root.pfs";
const UNPACKED_PREFIX: &str = "unpacked_assets_";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSource {
    pub name: String,
    pub asset_path: PathBuf,
    pub external_root: PathBuf,
}

pub fn discover_games(root: &Path) -> Result<Vec<GameSource>> {
    let game_root = root.join(GAME_DIRECTORY);
    let mut games = Vec::new();
    let entries = fs::read_dir(&game_root)
        .with_context(|| format!("failed to read game directory {}", game_root.display()))?;

    for entry in entries {
        let entry =
            entry.with_context(|| format!("failed to read an entry in {}", game_root.display()))?;
        let file_type = entry
            .file_type()
            .with_context(|| format!("failed to inspect game entry {}", entry.path().display()))?;
        if !file_type.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let external_root = entry.path();
        let archive = external_root.join(ARCHIVE_NAME);
        let unpacked = root
            .join(DEVELOPMENT_DIRECTORY)
            .join(format!("{UNPACKED_PREFIX}{name}"));
        let asset_path = if archive.is_file() {
            archive
        } else if unpacked.is_dir() {
            unpacked
        } else {
            continue;
        };
        games.push(GameSource {
            name,
            asset_path,
            external_root,
        });
    }

    games.sort_by_key(|game| game.name.to_lowercase());
    Ok(games)
}

#[cfg(test)]
mod tests {
    use super::discover_games;
    use std::{fs, path::PathBuf};

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "artemis-game-select-{name}-{}-{nonce}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn discovers_game_names_and_archive_paths() {
        let root = temporary_directory("archives");
        fs::create_dir_all(root.join("gamepfs/zeta/movie")).unwrap();
        fs::create_dir_all(root.join("gamepfs/Alpha")).unwrap();
        fs::write(root.join("gamepfs/zeta/root.pfs"), []).unwrap();
        fs::write(root.join("gamepfs/Alpha/root.pfs"), []).unwrap();
        fs::write(root.join("gamepfs/not-a-directory"), []).unwrap();

        let games = discover_games(&root).unwrap();

        assert_eq!(
            games
                .iter()
                .map(|game| game.name.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "zeta"]
        );
        assert_eq!(games[0].asset_path, root.join("gamepfs/Alpha/root.pfs"));
        assert_eq!(games[1].external_root, root.join("gamepfs/zeta"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn falls_back_to_matching_unpacked_assets() {
        let root = temporary_directory("unpacked");
        fs::create_dir_all(root.join("gamepfs/sample/movie")).unwrap();
        fs::create_dir_all(root.join("dev/unpacked_assets_sample/script")).unwrap();

        let games = discover_games(&root).unwrap();

        assert_eq!(games.len(), 1);
        assert_eq!(games[0].asset_path, root.join("dev/unpacked_assets_sample"));
        assert_eq!(games[0].external_root, root.join("gamepfs/sample"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ignores_games_without_assets() {
        let root = temporary_directory("missing-assets");
        fs::create_dir_all(root.join("gamepfs/empty/movie")).unwrap();

        assert!(discover_games(&root).unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
