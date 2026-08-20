use super::*;

pub(super) fn normalize_script_name(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".ast") {
        name.to_owned()
    } else {
        format!("{name}.ast")
    }
}

pub(super) fn settings_path(assets: &AssetSource) -> PathBuf {
    assets.save_path().with_file_name("rust_settings.json")
}

pub(super) fn load_script(assets: &AssetSource, name: &str) -> Result<Script> {
    let path = format!("script/{name}");
    let source = assets.read_string(&path)?;
    Script::load_source(&source, &path)
}

pub fn discover_scripts(assets: &AssetSource) -> Result<Vec<String>> {
    assets.list_scripts()
}
