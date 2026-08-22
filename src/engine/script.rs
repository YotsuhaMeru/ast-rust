use super::*;

pub(super) fn normalize_script_name(assets: &AssetSource, name: &str) -> String {
    assets.config().script_name(name)
}

pub(super) fn settings_path(assets: &AssetSource) -> PathBuf {
    assets.save_path().with_file_name("rust_settings.json")
}

pub(super) fn load_script(assets: &AssetSource, name: &str) -> Result<Script> {
    let path = assets.config().script_asset(name);
    let source = assets.read_string(&path)?;
    Script::load_source(&source, &path)
}

pub fn discover_scripts(assets: &AssetSource) -> Result<Vec<String>> {
    assets.list_scripts()
}
