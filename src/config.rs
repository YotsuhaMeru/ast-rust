use crate::parser::{Value, parse_document, parse_named_table};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TableRecord {
    pub values: BTreeMap<String, i64>,
    pub strings: BTreeMap<String, String>,
    pub array: Vec<String>,
}

#[allow(dead_code)] // Accessed by the table-driven runtime integrations in Subtasks 3 and 4.
impl TableRecord {
    pub fn integer(&self, key: &str) -> Option<i64> {
        self.values
            .get(key)
            .copied()
            .or_else(|| self.strings.get(key)?.parse().ok())
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        self.strings.get(key).map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffRollSpec {
    pub background: String,
    pub text: String,
    pub bgm: String,
}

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
    /// Physical/platform output width reported by Artemis `system.game_width`.
    pub stage_width: i64,
    /// Physical/platform output height reported by Artemis `system.game_height`.
    pub stage_height: i64,
    /// Logical scenario/UI coordinate width reported by Artemis `game_scale[1]`.
    pub logical_width: i64,
    /// Logical scenario/UI coordinate height reported by Artemis `game_scale[2]`.
    pub logical_height: i64,
    pub background_fade_milliseconds: i64,
    pub foreground_fade_milliseconds: i64,
    pub foreground_transition_milliseconds: i64,
    pub transition_vague: i64,
    pub message_hide_milliseconds: i64,
    pub message_milliseconds: i64,
    pub message_name_mode: String,
    pub message_portraits_enabled: bool,
    pub selection_milliseconds: i64,
    pub selection_delay_milliseconds: i64,
    pub ui_fade_milliseconds: i64,
    pub bgm_fade_milliseconds: i64,
    pub voice_fade_in_milliseconds: i64,
    pub voice_fade_out_milliseconds: i64,
    pub voice_fade_milliseconds: i64,
    image_aliases: BTreeMap<String, String>,
    sound_aliases: BTreeMap<String, String>,
    movie_aliases: BTreeMap<String, String>,
    bgm_aliases: BTreeMap<String, String>,
    language_directories: BTreeMap<String, String>,
    system_voice_groups: BTreeMap<String, Vec<String>>,
    foreground_positions: BTreeMap<String, BTreeMap<String, (i32, i32)>>,
    staff_directories: BTreeMap<String, String>,
    staff_bgm: Vec<String>,
    staff_rolls: BTreeMap<String, StaffRollSpec>,
    fonts: BTreeMap<String, TableRecord>,
    ui_map: BTreeMap<String, TableRecord>,
    message_window: BTreeMap<String, TableRecord>,
    foreground_frames: BTreeMap<String, TableRecord>,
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
            stage_width: 1280,
            stage_height: 720,
            logical_width: 1280,
            logical_height: 720,
            background_fade_milliseconds: 1_000,
            foreground_fade_milliseconds: 250,
            foreground_transition_milliseconds: 500,
            transition_vague: 40,
            message_hide_milliseconds: 100,
            message_milliseconds: 250,
            message_name_mode: String::new(),
            message_portraits_enabled: true,
            selection_milliseconds: 200,
            selection_delay_milliseconds: 50,
            ui_fade_milliseconds: 250,
            bgm_fade_milliseconds: 1_500,
            voice_fade_in_milliseconds: 250,
            voice_fade_out_milliseconds: 100,
            voice_fade_milliseconds: 150,
            image_aliases: default_image_aliases(),
            sound_aliases: default_sound_aliases(),
            movie_aliases: BTreeMap::new(),
            bgm_aliases: BTreeMap::new(),
            language_directories: BTreeMap::new(),
            system_voice_groups: BTreeMap::new(),
            foreground_positions: BTreeMap::new(),
            staff_directories: BTreeMap::new(),
            staff_bgm: Vec::new(),
            staff_rolls: BTreeMap::new(),
            fonts: BTreeMap::new(),
            ui_map: BTreeMap::new(),
            message_window: BTreeMap::new(),
            foreground_frames: BTreeMap::new(),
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
        let has_logical_scale = root.table("game_scale").is_some();
        if let Some(scale) = root.table("game_scale") {
            assign_integer(
                &mut config.logical_width,
                scale.array.first().and_then(value_integer),
            );
            assign_integer(
                &mut config.logical_height,
                scale.array.get(1).and_then(value_integer),
            );
        }
        assign_integer(
            &mut config.background_fade_milliseconds,
            root.integer("bg_fade"),
        );
        assign_integer(
            &mut config.foreground_fade_milliseconds,
            root.integer("fg_fade"),
        );
        assign_integer(
            &mut config.foreground_transition_milliseconds,
            root.integer("fg_trans"),
        );
        assign_integer(&mut config.transition_vague, root.integer("vague"));
        assign_integer(
            &mut config.message_hide_milliseconds,
            root.integer("mw_hidetime"),
        );
        assign_integer(&mut config.message_milliseconds, root.integer("mw_time"));
        assign(&mut config.message_name_mode, root.string("mw_namemode"));
        if let Some(value) = root.integer("config_mw_face") {
            config.message_portraits_enabled = value != 0;
        }
        // Older Artemis message scripts use a boolean switch and construct
        // `mw/name/name_<speaker>` themselves. Keep this distinct from the
        // newer prefix-driven `mw_namemode="img"` convention.
        if config.message_name_mode.is_empty() && root.string("mw_name_image") == Some("on") {
            config.message_name_mode = "legacy_img".to_owned();
        }
        assign_integer(
            &mut config.selection_milliseconds,
            root.integer("select_time"),
        );
        assign_integer(
            &mut config.selection_delay_milliseconds,
            root.integer("select_delay"),
        );
        assign_integer(&mut config.ui_fade_milliseconds, root.integer("ui_fade"));
        assign_integer(&mut config.bgm_fade_milliseconds, root.integer("bgm_fade"));
        assign_integer(
            &mut config.voice_fade_in_milliseconds,
            root.integer("voice_fadein"),
        );
        assign_integer(
            &mut config.voice_fade_out_milliseconds,
            root.integer("voice_fadeout"),
        );
        assign_integer(
            &mut config.voice_fade_milliseconds,
            root.integer("voice_fade"),
        );

        if let Some(system) = root.table("system") {
            assign(&mut config.ui_path, system.string("ui_path"));
            assign(&mut config.image_path, system.string("image_path"));
            assign(&mut config.sound_path, system.string("sound_path"));
            assign(&mut config.movie_path, system.string("movie_path"));
            assign(&mut config.image_extension, system.string("fg_ext"));
            assign(&mut config.rule_extension, system.string("rule_ext"));
            assign(&mut config.movie_extension, system.string("movie_ext"));
            assign(&mut config.sound_extension, system.string("sound_ext"));
            assign_integer(&mut config.stage_width, system.integer("game_width"));
            assign_integer(&mut config.stage_height, system.integer("game_height"));
        }
        // Artemis titles without `game_scale` use the platform stage resolution
        // directly for scenario and UI coordinates. Keeping the 1280×720 defaults
        // here made older 4:3 games render into, and retain, the wrong window size.
        if !has_logical_scale {
            config.logical_width = config.stage_width;
            config.logical_height = config.stage_height;
        }

        if let Some(mpath) = root.table("mpath") {
            if let Some(image) = mpath.table("image") {
                config.image_aliases = string_fields(image);
            }
            if let Some(sound) = mpath.table("sound") {
                config.sound_aliases = string_fields(sound);
            }
        }
        if let Some(movies) = root.table("movie") {
            config.movie_aliases = movies
                .fields
                .iter()
                .filter_map(|(name, value)| match value {
                    Value::Table(movie) => movie
                        .string("file")
                        .map(|file| (name.clone(), file.to_owned())),
                    Value::String(file) | Value::Identifier(file) => {
                        Some((name.clone(), file.clone()))
                    }
                    _ => None,
                })
                .collect();
        }
        if let Some(extra_bgm) = root.table("extra_bgm") {
            config.bgm_aliases = extra_bgm
                .fields
                .iter()
                .filter_map(|(name, value)| {
                    let Value::Table(record) = value else {
                        return None;
                    };
                    table_array_string(record, 1).map(|file| (name.clone(), file))
                })
                .collect();
        }
        if let Some(language) = root.table("lang") {
            config.language_directories = string_fields(language);
        }
        if let Some(staff) = root.table("staff") {
            config.staff_directories = string_fields(staff);
        }
        if let Some(staff_bgm) = root.table("staff_bgm") {
            config.staff_bgm = string_array(staff_bgm);
        }
        let csv = parse_named_table(source, "csv")?;
        if let Some(csv) = csv.as_ref() {
            config.fonts = record_fields(csv.table("font"));
            config.ui_map = record_fields(csv.table("ui_map"));
            config.message_window = record_fields(csv.table("mw"));
            config.foreground_frames = record_fields(csv.table("fgframe"));
            config.staff_rolls = staff_roll_fields(csv.table("staff"));
        }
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

    /// Applies the separately included Artemis language table.
    ///
    /// Hamidashi stores text-font records below `lang.font`, while Raspberry
    /// keeps them in the base table's `csv.font`. Artemis resolves a localized
    /// child such as `adv01.ja` as a complete replacement for its parent
    /// record; direct records remain valid for language-independent fonts.
    pub fn apply_language_table_source(
        &mut self,
        source: &str,
        name: &str,
        language: &str,
    ) -> Result<()> {
        let lang = parse_named_table(source, "lang")?
            .with_context(|| format!("{name} does not define a lang table"))?;
        let Some(fonts) = lang.table("font") else {
            return Ok(());
        };

        for (font_name, value) in &fonts.fields {
            let Value::Table(record) = value else {
                continue;
            };
            let resolved = record.table(language).unwrap_or(record);
            self.fonts.insert(font_name.clone(), table_record(resolved));
        }
        Ok(())
    }

    /// Applies route definitions from legacy Artemis staff extensions.
    ///
    /// Older engine revisions kept these records in a local Lua table instead
    /// of `csv.staff`. Existing native table records always take precedence.
    pub fn apply_staff_extension_source(&mut self, source: &str, name: &str) -> Result<()> {
        let Some(table_source) = local_table_source(source, "tx") else {
            return Ok(());
        };
        let routes = parse_named_table(&table_source, "tx")?
            .with_context(|| format!("{name} does not define its tx route table"))?;

        for (character, value) in &routes.fields {
            if self.staff_rolls.contains_key(character) {
                continue;
            }
            let spec = match value {
                Value::Table(route) => {
                    let (Some(background), Some(text), Some(bgm)) =
                        (route.string("bg"), route.string("tx"), route.string("bgm"))
                    else {
                        continue;
                    };
                    Some(StaffRollSpec {
                        background: background.to_owned(),
                        text: text.to_owned(),
                        bgm: bgm.to_owned(),
                    })
                }
                Value::Number(index) => {
                    let index = usize::try_from(*index as i64)
                        .ok()
                        .and_then(|i| i.checked_sub(1));
                    index.and_then(|index| {
                        Some(StaffRollSpec {
                            background: format!("z{:02}_bg", index + 1),
                            text: format!("z{:02}_tx", index + 1),
                            bgm: self.staff_bgm(index)?.to_owned(),
                        })
                    })
                }
                _ => None,
            };
            if let Some(spec) = spec {
                self.staff_rolls.insert(character.clone(), spec);
            }
        }
        Ok(())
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

    pub fn message_names_are_images(&self) -> bool {
        matches!(self.message_name_mode.as_str(), "img" | "legacy_img")
    }

    /// Resolves Artemis' image-only message-name conventions.
    ///
    /// Newer runtimes append the speaker to `csv.mw.name.file`. Legacy
    /// runtimes gated by `mw_name_image="on"` ignore that field (which points
    /// at a hidden dummy layer) and load `mw/name/name_<speaker>` instead.
    pub fn message_name_image(&self, language: &str, speaker: &str) -> Option<(String, f32, f32)> {
        if !self.message_names_are_images() || speaker.is_empty() {
            return None;
        }
        let record = self.message_window_entry("name")?;
        let file = match self.message_name_mode.as_str() {
            "img" => format!("{}{speaker}", record.string("file")?),
            "legacy_img" => format!("mw/name/name_{speaker}"),
            _ => return None,
        };
        let key = self.ui_asset(language, &file).to_lowercase();
        let x = record.integer("x").unwrap_or_default() as f32;
        let y = record.integer("y").unwrap_or_default() as f32;
        Some((key, x, y))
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

    pub fn bgm_file<'a>(&'a self, logical_name: &'a str) -> &'a str {
        self.bgm_aliases
            .get(logical_name)
            .map(String::as_str)
            .unwrap_or(logical_name)
    }

    pub fn movie_file<'a>(&'a self, logical_name: &'a str) -> &'a str {
        self.movie_aliases
            .get(logical_name)
            .map(String::as_str)
            .unwrap_or(logical_name)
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

    pub fn staff_directory(&self, language: &str) -> Option<String> {
        self.staff_directories
            .get(language)
            .map(|path| directory(path))
    }

    pub fn staff_bgm(&self, index: usize) -> Option<&str> {
        self.staff_bgm.get(index).map(String::as_str)
    }

    pub fn staff_roll_spec(&self, character: &str) -> Option<&StaffRollSpec> {
        self.staff_rolls.get(character)
    }

    #[allow(dead_code)] // Consumed by the table-driven UI integration in Subtask 3.
    pub fn font(&self, name: &str) -> Option<&TableRecord> {
        self.fonts.get(name)
    }

    #[allow(dead_code)] // Consumed by the table-driven UI integration in Subtask 3.
    pub fn ui_map_entry(&self, name: &str) -> Option<&TableRecord> {
        self.ui_map.get(name)
    }

    #[allow(dead_code)] // Consumed by the table-driven UI integration in Subtask 3.
    pub fn message_window_entry(&self, name: &str) -> Option<&TableRecord> {
        self.message_window.get(name)
    }

    #[allow(dead_code)] // Consumed by the framed-foreground integration in Subtask 3.
    pub fn foreground_frame(&self, name: &str) -> Option<&TableRecord> {
        self.foreground_frames.get(name)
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

fn assign_integer(target: &mut i64, value: Option<i64>) {
    if let Some(value) = value {
        *target = value;
    }
}

fn value_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(value) => Some(*value as i64),
        _ => None,
    }
}

fn string_array(table: &crate::parser::Table) -> Vec<String> {
    table
        .array
        .iter()
        .filter_map(|value| match value {
            Value::String(value) | Value::Identifier(value) => Some(value.clone()),
            _ => None,
        })
        .collect()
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

fn record_fields(table: Option<&crate::parser::Table>) -> BTreeMap<String, TableRecord> {
    table
        .into_iter()
        .flat_map(|table| &table.fields)
        .filter_map(|(name, value)| match value {
            Value::Table(table) => Some((name.clone(), table_record(table))),
            _ => None,
        })
        .collect()
}

fn table_record(table: &crate::parser::Table) -> TableRecord {
    let values = table
        .fields
        .iter()
        .filter_map(|(name, value)| match value {
            Value::Number(value) => Some((name.clone(), *value as i64)),
            _ => None,
        })
        .collect();
    let strings = string_fields(table);
    let array = table
        .array
        .iter()
        .filter_map(|value| match value {
            Value::String(value) | Value::Identifier(value) => Some(value.clone()),
            Value::Number(value) => Some((*value as i64).to_string()),
            _ => None,
        })
        .collect();
    TableRecord {
        values,
        strings,
        array,
    }
}

fn staff_roll_fields(table: Option<&crate::parser::Table>) -> BTreeMap<String, StaffRollSpec> {
    table
        .into_iter()
        .flat_map(|table| &table.fields)
        .filter_map(|(character, value)| {
            let Value::Table(route) = value else {
                return None;
            };
            let background = table_array_string(route.table("bg")?, 1)?;
            let text = table_array_string(route.table("text")?, 1)?;
            let bgm = route.string("bgm")?.to_owned();
            Some((
                character.clone(),
                StaffRollSpec {
                    background,
                    text,
                    bgm,
                },
            ))
        })
        .collect()
}

fn table_array_string(table: &crate::parser::Table, index: usize) -> Option<String> {
    match table.array.get(index)? {
        Value::String(value) | Value::Identifier(value) => Some(value.clone()),
        _ => None,
    }
}

fn local_table_source(source: &str, variable: &str) -> Option<String> {
    let marker = format!("local {variable}");
    let start = source.find(&marker)?;
    let assignment = source[start..].find('=')? + start;
    let open = source[assignment..].find('{')? + assignment;
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for (offset, character) in source[open..].char_indices() {
        if let Some(active_quote) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active_quote {
                quote = None;
            }
            continue;
        }
        match character {
            '"' | '\'' => quote = Some(character),
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let end = open + offset + character.len_utf8();
                    return Some(format!("{variable}={}", &source[open..end]));
                }
            }
            _ => {}
        }
    }
    None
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
            staff_bgm={"bgm_ed1","bgm_ed2","bgm_ed3","bgm_ed4"},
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
        assert_eq!(config.staff_bgm(0), Some("bgm_ed1"));
        assert_eq!(config.staff_bgm(3), Some("bgm_ed4"));
        assert_eq!(config.staff_bgm(4), None);
        assert_eq!(config.movie_file("op"), "op");
        assert_eq!(config.movie_path, "movie/");
        assert_eq!(config.movie_extension, ".wmv");
        assert_eq!(config.font_path, "font/SourceHanSans-Bold.otf");
        assert_eq!(config.start_script_name(), "gamestart.ast");
        assert_eq!(config.foreground_position("tmn_z1b", "b0023"), None);
    }

    #[test]
    fn parses_table_driven_movie_aliases() {
        let config = GameConfig::from_table_source(
            r#"init={movie={op={file="o4p6jwsag",skip=2},digest="dcpyzcv3t"}}"#,
            "Totsu table",
        )
        .unwrap();

        assert_eq!(config.movie_file("op"), "o4p6jwsag");
        assert_eq!(config.movie_file("digest"), "dcpyzcv3t");
        assert_eq!(config.movie_file("unknown"), "unknown");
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
    fn parses_raspberry_gameplay_and_ui_configuration() {
        let source = r#"init={
            fg_trans=400,vague=40,mw_hidetime=100,mw_time=300,
            select_time=200,select_delay=50,bgm_fade=1500,
            system={game_width=1280,game_height=720}
        }
        csv={
            font={adv01={left=360,top=552,size=46,width=760,height=500}},
            ui_map={mp01={x=66,y=516,w=136,h=88,up="mp08",down="mp03"}},
            fgframe={frame_rts={lv=10,id=2,fx=1100,fy=360}}
        }"#;
        let config = GameConfig::from_table_source(source, "Raspberry table").unwrap();

        assert_eq!((config.stage_width, config.stage_height), (1280, 720));
        assert_eq!(config.foreground_transition_milliseconds, 400);
        assert_eq!(config.transition_vague, 40);
        assert_eq!(config.message_milliseconds, 300);
        let font = config.font("adv01").unwrap();
        assert_eq!(font.integer("left"), Some(360));
        assert_eq!(font.integer("size"), Some(46));
        let map = config.ui_map_entry("mp01").unwrap();
        assert_eq!(map.integer("x"), Some(66));
        assert_eq!(map.string("down"), Some("mp03"));
        assert_eq!(
            config.foreground_frame("frame_rts").unwrap().integer("fx"),
            Some(1100)
        );
    }

    #[test]
    fn applies_hamidashi_localized_fonts_without_changing_raspberry_fonts() {
        let mut config = GameConfig::from_table_source(
            r#"init={} csv={font={adv01={left=360,top=552,size=46,width=760}}}"#,
            "base table",
        )
        .unwrap();
        let language = r#"lang={font={
            adv01={show=999,ja={face="font01",left=360,top=550,size=40,width=740}},
            notify={face="font01",left=10,top=0,size=30,width=720}
        }}"#;

        config
            .apply_language_table_source(language, "Japanese table", "ja")
            .unwrap();

        let advance = config.font("adv01").unwrap();
        assert_eq!(advance.integer("size"), Some(40));
        assert_eq!(advance.integer("top"), Some(550));
        assert_eq!(advance.integer("width"), Some(740));
        assert_eq!(advance.integer("show"), None);
        let notify = config.font("notify").unwrap();
        assert_eq!(notify.integer("size"), Some(30));
        assert_eq!(notify.string("face"), Some("font01"));
    }

    #[test]
    fn resolves_image_only_message_names_from_native_table_metadata() {
        let config = GameConfig::from_table_source(
            r#"init={mw_namemode="img",system={ui_path="pc/",fg_ext=".png"},lang={ja="ja/"}} csv={mw={name={file="mw/name/",x=326,y=507}}}"#,
            "Hamidashi table",
        )
        .unwrap();

        assert_eq!(
            config.message_name_image("ja", "智宏・華乃"),
            Some(("pc/ja/mw/name/智宏・華乃.png".to_owned(), 326.0, 507.0))
        );
        assert_eq!(config.message_name_image("ja", ""), None);
    }

    #[test]
    fn resolves_legacy_aibeya_image_names_without_using_the_dummy_layer() {
        let config = GameConfig::from_table_source(
            r#"init={mw_name_image="on",system={ui_path="pc/",fg_ext=".png"},lang={ja="uija/"}} csv={mw={name={file="mw/name/name_dummy",x=13,y=569,w=192,h=42}}}"#,
            "Aibeya table",
        )
        .unwrap();

        assert!(config.message_names_are_images());
        assert_eq!(config.message_name_mode, "legacy_img");
        assert_eq!(
            config.message_name_image("ja", "綾希"),
            Some(("pc/uija/mw/name/name_綾希.png".to_owned(), 13.0, 569.0))
        );
    }

    #[test]
    fn parses_aibeya_message_portrait_setting_without_affecting_other_defaults() {
        let aibeya =
            GameConfig::from_table_source(r#"init={config_mw_face=0}"#, "Aibeya table").unwrap();
        let raspberry =
            GameConfig::from_table_source(r#"init={config_mw_face=1}"#, "Raspberry table").unwrap();

        assert!(!aibeya.message_portraits_enabled);
        assert!(raspberry.message_portraits_enabled);
        assert!(GameConfig::default().message_portraits_enabled);
    }

    #[test]
    fn normal_message_names_do_not_resolve_as_images() {
        let config = GameConfig::from_table_source(
            r#"init={system={ui_path="pc/",fg_ext=".png"},lang={ja="uija/"}} csv={mw={name={file="mw/mw",x=264,y=477,w=208,h=52}}}"#,
            "Raspberry table",
        )
        .unwrap();

        assert!(!config.message_names_are_images());
        assert_eq!(config.message_name_image("ja", "華乃"), None);
    }

    #[test]
    fn missing_language_font_table_preserves_base_fonts() {
        let mut config = GameConfig::from_table_source(
            r#"init={} csv={font={adv01={left=360,top=552,size=46,width=760}}}"#,
            "base table",
        )
        .unwrap();

        config
            .apply_language_table_source("lang={uihelp={}}", "language table", "ja")
            .unwrap();

        let advance = config.font("adv01").unwrap();
        assert_eq!(advance.integer("size"), Some(46));
        assert_eq!(advance.integer("top"), Some(552));
    }

    #[test]
    fn parses_hamidashi_gameplay_message_and_staff_configuration() {
        let source = r#"init={
            bg_fade=1000,fg_fade=250,fg_trans=400,vague=40,
            mw_hidetime=100,mw_time=250,select_time=200,select_delay=50,
            ui_fade=250,bgm_fade=1500,voice_fadein=250,
            voice_fadeout=100,voice_fade=150,game_scale={1280,720},
            system={game_width=1920,game_height=1080},staff={ja="ja/"}
        }
        csv={
            mw={face={id="mw.100",x=0,y=420}},
            fgframe={frame_ctr={lv=10,id=2,fx=960,fy=360},["出左"]={x=80}}
        }"#;
        let config = GameConfig::from_table_source(source, "Hamidashi table").unwrap();

        assert_eq!((config.stage_width, config.stage_height), (1920, 1080));
        assert_eq!((config.logical_width, config.logical_height), (1280, 720));
        assert_eq!(config.background_fade_milliseconds, 1000);
        assert_eq!(config.foreground_fade_milliseconds, 250);
        assert_eq!(config.message_milliseconds, 250);
        assert_eq!(config.bgm_fade_milliseconds, 1500);
        assert_eq!(config.voice_fade_in_milliseconds, 250);
        assert_eq!(config.voice_fade_out_milliseconds, 100);
        assert_eq!(config.voice_fade_milliseconds, 150);
        assert_eq!(config.staff_directory("ja"), Some("ja/".to_owned()));
        let face = config.message_window_entry("face").unwrap();
        assert_eq!(face.string("id"), Some("mw.100"));
        assert_eq!((face.integer("x"), face.integer("y")), (Some(0), Some(420)));
        assert_eq!(
            config.foreground_frame("出左").unwrap().integer("x"),
            Some(80)
        );
    }

    #[test]
    fn staff_roll_routes_are_isolated_per_game_configuration() {
        let mut hamidashi =
            GameConfig::from_table_source(r#"init={staff={ja="ja/"}} csv={}"#, "Hamidashi table")
                .unwrap();
        hamidashi
            .apply_staff_extension_source(
                r#"function staffroll2(p)
                    local tx = { ["妃愛"] = { bg="hiy_bg", tx="hiy_tx", bgm="bgm_hiy" } }
                end"#,
                "Hamidashi staff extension",
            )
            .unwrap();
        let totsu = GameConfig::from_table_source(
            r#"init={staff={ja=""}} csv={staff={
                ["妃愛"]={bgm="bgm39",bg={"staff.r.bg","hiy_bg_new"},text={"staff.r.pg","hiy_tx_new"}}
            }}"#,
            "Totsu table",
        )
        .unwrap();

        assert_eq!(
            hamidashi.staff_roll_spec("妃愛"),
            Some(&StaffRollSpec {
                background: "hiy_bg".to_owned(),
                text: "hiy_tx".to_owned(),
                bgm: "bgm_hiy".to_owned(),
            })
        );
        assert_eq!(
            totsu.staff_roll_spec("妃愛"),
            Some(&StaffRollSpec {
                background: "hiy_bg_new".to_owned(),
                text: "hiy_tx_new".to_owned(),
                bgm: "bgm39".to_owned(),
            })
        );
    }

    #[test]
    fn raspberry_legacy_staff_routes_use_the_active_games_bgm_table() {
        let mut config = GameConfig::from_table_source(
            r#"init={staff_bgm={"custom1","custom2","custom3","custom4"}}"#,
            "Raspberry table",
        )
        .unwrap();
        config
            .apply_staff_extension_source(
                r#"function staffroll2(p)
                    local tx = { ["瑠莉"]=1, ["美琴"]=2, ["悠"]=3, ["みなと"]=4 }
                end"#,
                "Raspberry staff extension",
            )
            .unwrap();

        assert_eq!(
            config.staff_roll_spec("悠"),
            Some(&StaffRollSpec {
                background: "z03_bg".to_owned(),
                text: "z03_tx".to_owned(),
                bgm: "custom3".to_owned(),
            })
        );
    }

    #[test]
    fn native_staff_routes_take_precedence_over_legacy_extension_records() {
        let mut config = GameConfig::from_table_source(
            r#"init={} csv={staff={
                ["妃愛"]={bgm="bgm39",bg={"id","native_bg"},text={"id","native_tx"}}
            }}"#,
            "native staff table",
        )
        .unwrap();
        config
            .apply_staff_extension_source(
                r#"local tx = { ["妃愛"]={bg="legacy_bg",tx="legacy_tx",bgm="legacy_bgm"} }"#,
                "legacy staff extension",
            )
            .unwrap();

        assert_eq!(config.staff_roll_spec("妃愛").unwrap().bgm, "bgm39");
        assert_eq!(
            config.staff_roll_spec("妃愛").unwrap().background,
            "native_bg"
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
        assert_eq!((config.stage_width, config.stage_height), (1280, 720));
        assert_eq!(config.staff_directory("ja"), None);
        assert_eq!(config.foreground_transition_milliseconds, 500);
        assert_eq!(config.transition_vague, 40);
    }
}
