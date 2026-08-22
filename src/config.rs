use crate::parser::{Value, parse_document, parse_named_table};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameConfig {
    pub game_title: String,
    pub script_path: String,
    pub script_extension: String,
    pub start_script: String,
    pub brand_script: String,
    pub ui_path: String,
    pub image_path: String,
    pub sound_path: String,
    pub movie_path: String,
    pub image_extension: String,
    pub rule_extension: String,
    pub movie_extension: String,
    pub sound_extension: String,
    pub font_path: String,
    image_aliases: BTreeMap<String, String>,
    sound_aliases: BTreeMap<String, String>,
    language_directories: BTreeMap<String, String>,
    system_voice_groups: BTreeMap<String, Vec<String>>,
    foreground_positions: BTreeMap<String, BTreeMap<String, (i32, i32)>>,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            game_title: String::new(),
            script_path: "script/".to_owned(),
            script_extension: ".ast".to_owned(),
            start_script: "gamestart".to_owned(),
            brand_script: "brandlogo".to_owned(),
            ui_path: "pc/".to_owned(),
            image_path: "image/".to_owned(),
            sound_path: "sound/".to_owned(),
            movie_path: "movie/".to_owned(),
            image_extension: ".png".to_owned(),
            rule_extension: ".png".to_owned(),
            movie_extension: ".dat".to_owned(),
            sound_extension: ".ogg".to_owned(),
            font_path: "font/sourcehansans-medium.otf".to_owned(),
            image_aliases: default_image_aliases(),
            sound_aliases: default_sound_aliases(),
            language_directories: BTreeMap::new(),
            system_voice_groups: BTreeMap::new(),
            foreground_positions: BTreeMap::new(),
        }
    }
}

impl GameConfig {
    pub fn from_table_source(source: &str, name: &str) -> Result<Self> {
        let root = parse_document(source).with_context(|| format!("failed to parse {name}"))?;
        let mut config = Self::default();

        assign(&mut config.game_title, root.string("game_title"));
        assign(&mut config.script_path, root.string("script_path"));
        assign(&mut config.script_extension, root.string("script_ext"));
        assign(&mut config.start_script, root.string("start_script01"));
        assign(&mut config.brand_script, root.string("brand_script"));
        assign(&mut config.font_path, root.string("font01"));

        if let Some(system) = root.table("system") {
            assign(&mut config.ui_path, system.string("ui_path"));
            assign(&mut config.image_path, system.string("image_path"));
            assign(&mut config.sound_path, system.string("sound_path"));
            assign(&mut config.movie_path, system.string("movie_path"));
            assign(&mut config.image_extension, system.string("fg_ext"));
            assign(&mut config.rule_extension, system.string("rule_ext"));
            assign(&mut config.movie_extension, system.string("movie_ext"));
            assign(&mut config.sound_extension, system.string("sound_ext"));
        }

        if let Some(mpath) = root.table("mpath") {
            if let Some(image) = mpath.table("image") {
                config.image_aliases = string_fields(image);
            }
            if let Some(sound) = mpath.table("sound") {
                config.sound_aliases = string_fields(sound);
            }
        }
        if let Some(language) = root.table("lang") {
            config.language_directories = string_fields(language);
        }
        let csv = parse_named_table(source, "csv")?;
        if let Some(system_voices) = csv
            .as_ref()
            .and_then(|csv| csv.table("sysse"))
            .or_else(|| root.table("sysse"))
        {
            config.system_voice_groups = system_voices
                .fields
                .iter()
                .filter_map(|(name, value)| match value {
                    Value::Table(group) => {
                        let files = group
                            .array
                            .iter()
                            .filter_map(|value| match value {
                                Value::String(file) | Value::Identifier(file) => Some(file.clone()),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        (!files.is_empty()).then(|| (name.clone(), files))
                    }
                    _ => None,
                })
                .collect();
        }
        if let Some(foreground_positions) = parse_named_table(source, "fgpos")? {
            config.foreground_positions = foreground_positions
                .fields
                .iter()
                .filter_map(|(group, value)| match value {
                    Value::Table(entries) => Some((group.clone(), position_fields(entries))),
                    _ => None,
                })
                .collect();
        }

        config.normalize();
        Ok(config)
    }

    pub fn script_name(&self, name: &str) -> String {
        with_extension(name, &self.script_extension)
    }

    pub fn script_asset(&self, name: &str) -> String {
        join(&self.script_path, &self.script_name(name))
    }

    pub fn start_script_name(&self) -> String {
        self.script_name(&self.start_script)
    }

    pub fn brand_script_name(&self) -> String {
        self.script_name(&self.brand_script)
    }

    pub fn ui_directory(&self, language: &str) -> String {
        join(
            &self.ui_path,
            self.language_directories
                .get(language)
                .map(String::as_str)
                .unwrap_or_default(),
        )
    }

    pub fn ui_asset(&self, language: &str, file: &str) -> String {
        join(
            &self.ui_directory(language),
            &with_extension(file, &self.image_extension),
        )
    }

    pub fn image_directory(&self, alias: &str) -> String {
        join(
            &self.image_path,
            self.image_aliases
                .get(alias)
                .map(String::as_str)
                .unwrap_or(alias),
        )
    }

    pub fn sound_directory(&self, alias: &str) -> String {
        join(
            &self.sound_path,
            self.sound_aliases
                .get(alias)
                .map(String::as_str)
                .unwrap_or(alias),
        )
    }

    pub fn sound_asset(&self, alias: &str, file: &str) -> String {
        let file = with_extension(file, &self.sound_extension);
        join(&self.sound_directory(alias), &file)
    }

    pub fn system_voice_assets(&self, group: &str) -> Vec<String> {
        self.system_voice_groups
            .get(group)
            .into_iter()
            .flatten()
            .map(|file| self.sound_asset("sysse", file))
            .collect()
    }

    pub fn foreground_position(&self, group: &str, file: &str) -> Option<(f32, f32)> {
        self.foreground_positions
            .get(group)?
            .get(file)
            .map(|&(x, y)| (x as f32, y as f32))
    }

    pub fn foreground_position_for(&self, body: &str, file: &str) -> Option<(f32, f32)> {
        self.foreground_positions
            .values()
            .find(|entries| entries.contains_key(body))?
            .get(file)
            .map(|&(x, y)| (x as f32, y as f32))
    }

    fn normalize(&mut self) {
        self.script_path = directory(&self.script_path);
        self.ui_path = directory(&self.ui_path);
        self.image_path = directory(&self.image_path);
        self.sound_path = directory(&self.sound_path);
        self.movie_path = directory(&self.movie_path);
        self.font_path = self
            .font_path
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_owned();
        self.script_extension = extension(&self.script_extension);
        self.image_extension = extension(&self.image_extension);
        self.rule_extension = extension(&self.rule_extension);
        self.movie_extension = extension(&self.movie_extension);
        self.sound_extension = extension(&self.sound_extension);
        self.start_script = without_extension(&self.start_script, &self.script_extension);
        self.brand_script = without_extension(&self.brand_script, &self.script_extension);
    }
}

fn assign(target: &mut String, value: Option<&str>) {
    if let Some(value) = value {
        *target = value.to_owned();
    }
}

fn string_fields(table: &crate::parser::Table) -> BTreeMap<String, String> {
    table
        .fields
        .iter()
        .filter_map(|(key, value)| match value {
            crate::parser::Value::String(value) | crate::parser::Value::Identifier(value) => {
                Some((key.clone(), value.clone()))
            }
            _ => None,
        })
        .collect()
}

fn position_fields(table: &crate::parser::Table) -> BTreeMap<String, (i32, i32)> {
    table
        .fields
        .iter()
        .filter_map(|(file, value)| {
            let position = match value {
                Value::Table(position) => position,
                _ => return None,
            };
            let x = position.number("x")? as i32;
            let y = position.number("y")? as i32;
            Some((file.clone(), (x, y)))
        })
        .collect()
}

fn directory(path: &str) -> String {
    let normalized = path.replace('\\', "/").trim_matches('/').to_owned();
    if normalized.is_empty() {
        String::new()
    } else {
        format!("{normalized}/")
    }
}

fn extension(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || value.starts_with('.') {
        value.to_owned()
    } else {
        format!(".{value}")
    }
}

fn without_extension(name: &str, extension: &str) -> String {
    name.strip_suffix(extension).unwrap_or(name).to_owned()
}

fn with_extension(name: &str, extension: &str) -> String {
    if extension.is_empty()
        || name
            .to_ascii_lowercase()
            .ends_with(&extension.to_ascii_lowercase())
    {
        name.to_owned()
    } else {
        format!("{name}{extension}")
    }
}

pub fn join(base: &str, tail: &str) -> String {
    let base = base.replace('\\', "/");
    let tail = tail.replace('\\', "/");
    match (base.trim_matches('/'), tail.trim_matches('/')) {
        ("", tail) => tail.to_owned(),
        (base, "") => base.to_owned(),
        (base, tail) => format!("{base}/{tail}"),
    }
}

fn default_image_aliases() -> BTreeMap<String, String> {
    [
        ("ani", "anime"),
        ("fa", "fg"),
        ("fgf", "sys"),
        ("hev", "evmask"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

fn default_sound_aliases() -> BTreeMap<String, String> {
    [
        ("bgm", "bgm"),
        ("se", "se"),
        ("sysse", "sysse"),
        ("vo", "vo"),
        ("bgv", "bgv"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_raspberry_layout() {
        let source = r#"init={
            game_title="Raspberry",
            script_path="script/", script_ext=".ast", start_script01="gamestart",
            font01="font/SourceHanSans-Bold.otf",
            system={ui_path="pc/",image_path="image/hd/",sound_path="sound/ogg/",movie_path="movie/",fg_ext=".png",movie_ext=".wmv",sound_ext=".ogg"},
            mpath={image={fa="face",fg="fg"},sound={vo="voice",bgm="bgm",sysse="sysse"}},
            lang={ja="uija/",en="uien/"}
        }
        csv={sysse={brand={id=1,"vo/sys_rur_0001","vo/sys_mik_0001"}}}"#;
        let config = GameConfig::from_table_source(source, "test table").unwrap();

        assert_eq!(config.ui_directory("ja"), "pc/uija");
        assert_eq!(config.ui_asset("ja", "logo"), "pc/uija/logo.png");
        assert_eq!(config.image_directory("fa"), "image/hd/face");
        assert_eq!(
            config.sound_asset("vo", "rur/line"),
            "sound/ogg/voice/rur/line.ogg"
        );
        assert_eq!(
            config.system_voice_assets("brand"),
            [
                "sound/ogg/sysse/vo/sys_rur_0001.ogg",
                "sound/ogg/sysse/vo/sys_mik_0001.ogg"
            ]
        );
        assert_eq!(config.movie_path, "movie/");
        assert_eq!(config.movie_extension, ".wmv");
        assert_eq!(config.font_path, "font/SourceHanSans-Bold.otf");
        assert_eq!(config.start_script_name(), "gamestart.ast");
        assert_eq!(config.foreground_position("tmn_z1b", "b0023"), None);
    }

    #[test]
    fn parses_raspberry_foreground_positions() {
        let source = r#"init={game_title="Raspberry"}
            fgpos={tmn_z1b={b0023={x=421,y=91},tmn_z1b0700={x=248,y=-289}}}"#;
        let config = GameConfig::from_table_source(source, "test table").unwrap();

        assert_eq!(
            config.foreground_position("tmn_z1b", "b0023"),
            Some((421.0, 91.0))
        );
        assert_eq!(
            config.foreground_position("tmn_z1b", "tmn_z1b0700"),
            Some((248.0, -289.0))
        );
        assert_eq!(config.foreground_position("tmn_z1b", "missing"), None);
        assert_eq!(
            config.foreground_position_for("tmn_z1b0700", "b0023"),
            Some((421.0, 91.0))
        );
    }

    #[test]
    fn defaults_to_hamidashi_compatible_layout() {
        let config = GameConfig::default();

        assert_eq!(config.script_asset("gamestart"), "script/gamestart.ast");
        assert_eq!(config.font_path, "font/sourcehansans-medium.otf");
        assert_eq!(config.ui_directory("ja"), "pc");
        assert_eq!(config.ui_asset("ja", "logo"), "pc/logo.png");
        assert_eq!(config.image_directory("fa"), "image/fg");
        assert_eq!(
            config.sound_asset("vo", "kan/line"),
            "sound/vo/kan/line.ogg"
        );
    }
}
