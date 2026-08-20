//! Artemis PF2/PF6/PF8 archive support.

mod archive;
mod crypto;
mod format;
mod writer;

pub use archive::{Archive, Entry, ReadJob};
pub use writer::ArchiveBuilder;

use anyhow::{Context, Result, bail};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Returns whether a path has a base or numbered-patch PFS file name.
pub fn is_archive_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".pfs")
                || lower.rsplit_once(".pfs.").is_some_and(|(_, suffix)| {
                    !suffix.is_empty() && suffix.chars().all(|character| character.is_ascii_digit())
                })
        })
}

/// Converts a base or numbered patch path into its base `.pfs` path.
pub fn base_archive_path(path: &Path) -> Result<PathBuf> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("PFS path has no valid file name")?;
    let lower = name.to_ascii_lowercase();
    let Some(position) = lower.find(".pfs") else {
        bail!("path is not a PFS archive: {}", path.display());
    };
    let suffix = &name[position + 4..];
    if !suffix.is_empty()
        && !(suffix.starts_with('.')
            && suffix[1..]
                .chars()
                .all(|character| character.is_ascii_digit()))
    {
        bail!("invalid PFS patch file name: {}", path.display());
    }
    Ok(path.with_file_name(&name[..position + 4]))
}

/// Discovers a base archive and all of its numbered patches in numeric order.
pub fn discover_archive_set(path: &Path) -> Result<Vec<PathBuf>> {
    let base = base_archive_path(path)?;
    anyhow::ensure!(
        base.is_file(),
        "PFS archive was not found: {}",
        base.display()
    );
    let parent = effective_parent(&base);
    let base_name = base
        .file_name()
        .and_then(|name| name.to_str())
        .context("PFS path has no valid file name")?;
    let prefix = format!("{base_name}.");
    let mut patches = fs::read_dir(parent)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let suffix = name.strip_prefix(&prefix)?;
            if suffix.is_empty() || !suffix.chars().all(|character| character.is_ascii_digit()) {
                return None;
            }
            Some((suffix.parse::<u64>().ok()?, entry.path()))
        })
        .collect::<Vec<_>>();
    patches.sort_by_key(|(number, _)| *number);

    let mut paths = vec![base];
    paths.extend(patches.into_iter().map(|(_, path)| path));
    Ok(paths)
}

pub(crate) fn effective_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(test)]
mod tests {
    use super::{base_archive_path, effective_parent, is_archive_path};
    use std::path::Path;

    #[test]
    fn recognizes_base_and_patch_names() {
        assert!(is_archive_path(Path::new("root.pfs")));
        assert!(is_archive_path(Path::new("root.pfs.010")));
        assert!(!is_archive_path(Path::new("root.pfs.bad")));
        assert_eq!(
            base_archive_path(Path::new("root.pfs.010")).unwrap(),
            Path::new("root.pfs")
        );
    }

    #[test]
    fn bare_paths_use_the_current_directory() {
        assert_eq!(effective_parent(Path::new("root.pfs")), Path::new("."));
    }
}
