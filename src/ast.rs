use crate::parser::{Table, Value, parse_document};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Script {
    pub blocks: Vec<Block>,
    pub dialogue: HashMap<usize, Dialogue>,
    pub choices: HashMap<usize, Vec<String>>,
    pub labels: HashMap<String, Position>,
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    pub commands: Vec<Command>,
    pub language_key: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Command {
    pub name: String,
    pub arguments: Table,
}

#[derive(Debug, Clone, Default)]
pub struct Dialogue {
    pub speaker: String,
    pub text: String,
    pub ruby: Vec<Ruby>,
    pub font_spans: Vec<FontSpan>,
    pub voice_file: Option<String>,
    pub voice_character: Option<String>,
    pub delayed_commands: Vec<DelayedCommands>,
}

#[derive(Debug, Clone)]
pub struct DelayedCommands {
    /// One-based index into the voice's SLI labels (`vl01`, `vl02`, ...).
    pub marker: usize,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontSpan {
    pub start: usize,
    pub end: usize,
    pub scale: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ruby {
    pub start: usize,
    pub end: usize,
    pub reading: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Position {
    pub block: usize,
    pub command: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalMapRoute {
    pub caption: &'static str,
    pub flag: &'static str,
    pub scripts: [&'static str; 3],
}

pub const RASPBERRY_MAP_ROUTES: [ExternalMapRoute; 4] = [
    ExternalMapRoute {
        caption: "瑠莉",
        flag: "f.ruri",
        scripts: ["瑠莉-01", "瑠莉-02", "瑠莉-04"],
    },
    ExternalMapRoute {
        caption: "美琴",
        flag: "f.miko",
        scripts: ["美琴-01", "美琴-02", "美琴-04"],
    },
    ExternalMapRoute {
        caption: "悠",
        flag: "f.yuu_",
        scripts: ["悠-01", "悠-02", "悠-04"],
    },
    ExternalMapRoute {
        caption: "みなと",
        flag: "f.mina",
        scripts: ["みなと-01", "みなと-02", "みなと-04"],
    },
];

impl Script {
    pub fn load_source(source: &str, name: &str) -> Result<Self> {
        let root = parse_document(source).with_context(|| format!("failed to parse {name}"))?;
        Self::from_table(&root).with_context(|| format!("invalid script structure in {name}"))
    }

    pub fn from_table(root: &Table) -> Result<Self> {
        let mut script = Self::default();
        let named_blocks = root
            .fields
            .iter()
            .filter(|(name, value)| name.starts_with("block_") && matches!(value, Value::Table(_)))
            .collect::<Vec<_>>();
        let mut block_names = HashMap::new();

        if root.array.is_empty() && !named_blocks.is_empty() {
            for (index, (name, value)) in named_blocks.into_iter().enumerate() {
                let Value::Table(block_table) = value else {
                    unreachable!("named blocks were filtered to tables");
                };
                block_names.insert(name.as_str(), index);
                script.blocks.push(Block::from_table(block_table));
                if let Some(text) = block_table.get("text")
                    && let Some(mut dialogue) = Dialogue::from_value(text)
                {
                    dialogue.delayed_commands = delayed_commands(block_table);
                    script.dialogue.insert(index + 1, dialogue);
                }
                if let Some(choices) = block_table
                    .get("text")
                    .and_then(choice_text_from_value)
                    .or_else(|| choice_text_from_value(value))
                {
                    script.choices.insert(index + 1, choices);
                }
            }
        } else {
            for value in &root.array {
                let Value::Table(block_table) = value else {
                    continue;
                };
                script.blocks.push(Block::from_table(block_table));
            }

            if let Some(text_table) = root.table("text") {
                for (index, value) in &text_table.indices {
                    if *index <= 0 {
                        continue;
                    }
                    if let Some(dialogue) = Dialogue::from_value(value) {
                        script.dialogue.insert(*index as usize, dialogue);
                    }
                    if let Some(choices) = choice_text_from_value(value) {
                        script.choices.insert(*index as usize, choices);
                    }
                }
            }
        }

        if let Some(label_table) = root.table("label") {
            for (name, value) in &label_table.fields {
                let Value::Table(position) = value else {
                    continue;
                };
                let block = match position.get("block") {
                    Some(Value::String(name) | Value::Identifier(name)) => {
                        block_names.get(name.as_str()).copied().unwrap_or_default()
                    }
                    _ => position.integer("block").unwrap_or(1).max(1) as usize - 1,
                };
                let command = position.integer("label").unwrap_or(1).max(1) as usize - 1;
                script
                    .labels
                    .insert(name.clone(), Position { block, command });
            }
        }
        if script.blocks.is_empty() {
            bail!("script contains no execution blocks");
        }
        Ok(script)
    }

    pub fn dialogue_for_block(&self, block_index: usize) -> Option<&Dialogue> {
        let block = self.blocks.get(block_index)?;
        let text_index = block
            .language_key
            .as_deref()
            .and_then(|key| text_index_for_key(Some(key)))
            .unwrap_or(block_index + 1);
        self.dialogue.get(&text_index)
    }

    pub fn choices_for_block(&self, block_index: usize) -> Option<&[String]> {
        let block = self.blocks.get(block_index)?;
        let text_index = block
            .language_key
            .as_deref()
            .and_then(|key| text_index_for_key(Some(key)))
            .unwrap_or(block_index + 1);
        self.choices.get(&text_index).map(Vec::as_slice)
    }
}

impl Block {
    fn from_table(table: &Table) -> Self {
        Self {
            commands: table.array.iter().filter_map(Command::from_value).collect(),
            language_key: table.string("lang").map(str::to_owned),
        }
    }
}

fn text_index_for_key(key: Option<&str>) -> Option<usize> {
    key?.strip_prefix("lang_")?
        .parse::<usize>()
        .ok()?
        .checked_add(1)
}

fn choice_text_from_value(value: &Value) -> Option<Vec<String>> {
    let Value::Table(table) = value else {
        return None;
    };
    let choices = table.table("select")?.table("ja")?;
    let captions = choices
        .array
        .iter()
        .filter_map(|value| match value {
            Value::String(caption) => Some(caption.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    (!captions.is_empty()).then_some(captions)
}

impl Command {
    fn from_value(value: &Value) -> Option<Self> {
        let Value::Table(table) = value else {
            return None;
        };
        let name = match table.array.first()? {
            Value::String(value) | Value::Identifier(value) => value.clone(),
            _ => return None,
        };
        Some(Self {
            name,
            arguments: table.clone(),
        })
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        self.arguments.string(key)
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.arguments.number(key)
    }

    pub fn integer(&self, key: &str) -> Option<i64> {
        self.arguments.integer(key)
    }

    pub fn is_external_map_select(&self) -> bool {
        self.name == "select"
            && self.string("mode") == Some("ex")
            && self.string("func") == Some("map")
    }

    pub fn is_choice_option(&self) -> bool {
        self.name == "select" && self.string("text").is_some() && self.string("mode").is_none()
    }
}

impl ExternalMapRoute {
    pub fn destination(self, current_progress: f64) -> Option<(&'static str, f64)> {
        let current_progress = current_progress as i64;
        match current_progress {
            0 | 1 => Some((
                self.scripts[current_progress as usize],
                (current_progress + 1) as f64,
            )),
            2 => Some((self.scripts[2], -1.0)),
            _ => None,
        }
    }
}

impl Dialogue {
    fn from_value(value: &Value) -> Option<Self> {
        let Value::Table(table) = value else {
            return None;
        };
        fn speaker_from_name(name: &Table) -> Option<&str> {
            name.string("name").or_else(|| {
                name.array.first().and_then(|value| match value {
                    Value::String(value) | Value::Identifier(value) => Some(value.as_str()),
                    _ => None,
                })
            })
        }
        let speaker = table
            .table("name")
            .and_then(speaker_from_name)
            .or_else(|| {
                let language = table.table("ja")?;
                language
                    .table("name")
                    .and_then(speaker_from_name)
                    .or_else(|| {
                        language.array.first().and_then(|value| match value {
                            Value::Table(dialogue) => {
                                dialogue.table("name").and_then(speaker_from_name)
                            }
                            _ => None,
                        })
                    })
            })
            .unwrap_or_default()
            .to_owned();
        let (text, ruby, font_spans) = table.table("ja").map(dialogue_text).unwrap_or_default();
        let voice = table
            .table("vo")
            .and_then(|voices| voices.array.iter().find_map(Command::from_value));
        Some(Self {
            speaker,
            text,
            ruby,
            font_spans,
            voice_file: voice
                .as_ref()
                .and_then(|item| item.string("file"))
                .map(str::to_owned),
            voice_character: voice
                .as_ref()
                .and_then(|item| item.string("ch"))
                .map(str::to_owned),
            delayed_commands: Vec::new(),
        })
    }
}

fn delayed_commands(block: &Table) -> Vec<DelayedCommands> {
    let Some(delay) = block.table("delay") else {
        return Vec::new();
    };
    let mut events = delay
        .fields
        .iter()
        .filter_map(|(name, value)| {
            let marker = name.strip_prefix("vl")?.parse::<usize>().ok()?;
            let Value::Table(commands) = value else {
                return None;
            };
            Some(DelayedCommands {
                marker,
                commands: commands
                    .array
                    .iter()
                    .filter_map(Command::from_value)
                    .collect(),
            })
        })
        .filter(|event| !event.commands.is_empty())
        .collect::<Vec<_>>();
    events.sort_by_key(|event| event.marker);
    events
}

fn dialogue_text(table: &Table) -> (String, Vec<Ruby>, Vec<FontSpan>) {
    #[derive(Debug)]
    struct OpenRuby {
        start: usize,
        reading: String,
    }

    #[derive(Debug)]
    struct OpenFont {
        start: usize,
        scale: f32,
    }

    fn exfont_scale(size: &str) -> Option<f32> {
        match size {
            "f1" => Some(0.5),
            "f2" => Some(0.75),
            "f3" => Some(1.0),
            "f4" => Some(1.5),
            "f5" => Some(2.0),
            _ => None,
        }
    }

    fn append(
        value: &Value,
        output: &mut String,
        character_count: &mut usize,
        open_ruby: &mut Option<OpenRuby>,
        ruby: &mut Vec<Ruby>,
        open_fonts: &mut Vec<OpenFont>,
        font_spans: &mut Vec<FontSpan>,
    ) {
        match value {
            Value::String(text) => {
                output.push_str(text);
                *character_count += text.chars().count();
            }
            Value::Table(table) => {
                let tag = table.array.first().and_then(|value| match value {
                    Value::String(tag) | Value::Identifier(tag) => Some(tag.as_str()),
                    _ => None,
                });
                match tag {
                    Some("rt" | "rt2" | "br") => {
                        output.push('\n');
                        *character_count += 1;
                    }
                    Some("ruby" | "txruby") => {
                        if let Some(reading) = table.string("text") {
                            *open_ruby = Some(OpenRuby {
                                start: *character_count,
                                reading: reading.to_owned(),
                            });
                        } else if let Some(open) = open_ruby.take()
                            && open.start < *character_count
                        {
                            ruby.push(Ruby {
                                start: open.start,
                                end: *character_count,
                                reading: open.reading,
                            });
                        }
                    }
                    Some("/ruby") => {
                        if let Some(open) = open_ruby.take()
                            && open.start < *character_count
                        {
                            ruby.push(Ruby {
                                start: open.start,
                                end: *character_count,
                                reading: open.reading,
                            });
                        }
                    }
                    Some("exfont") => {
                        if let Some(scale) = table.string("size").and_then(exfont_scale) {
                            open_fonts.push(OpenFont {
                                start: *character_count,
                                scale,
                            });
                        } else if let Some(open) = open_fonts.pop()
                            && open.start < *character_count
                        {
                            font_spans.push(FontSpan {
                                start: open.start,
                                end: *character_count,
                                scale: open.scale,
                            });
                        }
                    }
                    Some("gaiji") => {
                        if let Some(text) = table.string("text") {
                            output.push_str(text);
                            *character_count += text.chars().count();
                        }
                    }
                    _ => {
                        for item in &table.array {
                            append(
                                item,
                                output,
                                character_count,
                                open_ruby,
                                ruby,
                                open_fonts,
                                font_spans,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut output = String::new();
    let mut ruby = Vec::new();
    let mut font_spans = Vec::new();
    let mut character_count = 0;
    let mut open_ruby = None;
    let mut open_fonts = Vec::new();
    for value in &table.array {
        append(
            value,
            &mut output,
            &mut character_count,
            &mut open_ruby,
            &mut ruby,
            &mut open_fonts,
            &mut font_spans,
        );
    }
    for open in open_fonts {
        if open.start < character_count {
            font_spans.push(FontSpan {
                start: open.start,
                end: character_count,
                scale: open.scale,
            });
        }
    }
    (output, ruby, font_spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assets::AssetSource,
        parser::parse_document,
        pfs::{self, Archive},
    };
    use std::{
        collections::{BTreeSet, HashSet},
        fs,
        path::Path,
    };

    #[test]
    fn converts_blocks_and_dialogue() {
        let root = parse_document(r#"ast={{{"text"},lang="lang_00000"},text={[1]={name={name="華乃"},ja={{"前半",{"rt2"},{"ruby",text="こうはん"},"後半",{"/ruby"}}},vo={{"vo",file="fem_kan_1",ch="kan"}}}},label={}}"#).unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_block(0).unwrap();
        assert_eq!(line.speaker, "華乃");
        assert_eq!(line.text, "前半\n後半");
        assert_eq!(
            line.ruby,
            vec![Ruby {
                start: 3,
                end: 5,
                reading: "こうはん".to_owned(),
            }]
        );
        assert_eq!(line.voice_file.as_deref(), Some("fem_kan_1"));
    }

    #[test]
    fn resolves_raspberry_dialogue_and_voice_by_block_position_without_language_keys() {
        let root = parse_document(
            r#"ast={{{"text"}},{{"text"}},text={[1]={ja={{"地の文"}}},[2]={vo={{"vo",file="com_min_0045",ch="min"}},ja={name={"name",name="みなと"},{"台詞"}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();

        assert_eq!(script.dialogue_for_block(0).unwrap().text, "地の文");
        let voiced = script.dialogue_for_block(1).unwrap();
        assert_eq!(voiced.speaker, "みなと");
        assert_eq!(voiced.text, "台詞");
        assert_eq!(voiced.voice_file.as_deref(), Some("com_min_0045"));
        assert_eq!(voiced.voice_character.as_deref(), Some("min"));
    }

    #[test]
    fn converts_version_two_named_blocks_and_embedded_dialogue() {
        let root = parse_document(
            r#"astver=2.0 ast={block_00000={{"bg",file="room"},{"text"},text={vo={{"vo",file="line01",ch="heroine"}},ja={{name={"妃愛"},"台詞",{"rt2"}}}},linknext="block_00001"},block_00001={{"sceneend"}},label={top={block="block_00000",label=1}}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();

        assert_eq!(script.blocks.len(), 2);
        assert_eq!(script.blocks[0].commands[0].name, "bg");
        let line = script.dialogue_for_block(0).unwrap();
        assert_eq!(line.speaker, "妃愛");
        assert_eq!(line.text, "台詞\n");
        assert_eq!(line.voice_file.as_deref(), Some("line01"));
        assert_eq!(script.labels["top"].block, 0);
    }

    #[test]
    fn explicit_language_key_takes_priority_over_block_position() {
        let root = parse_document(
            r#"ast={{{"text"},lang="lang_00001"},text={[1]={ja={{"位置"}}},[2]={ja={{"言語キー"}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();

        assert_eq!(script.dialogue_for_block(0).unwrap().text, "言語キー");
    }

    #[test]
    fn converts_seleob_txruby_pairs_without_rendering_command_names() {
        let root = parse_document(
            r#"ast={block_00000={{"text"},text={ja={{"説明だけじゃなく",{"txruby",text="首を傾げる"},"完璧",{"txruby"},"な機械に"}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_block(0).unwrap();

        assert_eq!(line.text, "説明だけじゃなく完璧な機械に");
        assert_eq!(
            line.ruby,
            vec![Ruby {
                start: 8,
                end: 10,
                reading: "首を傾げる".to_owned(),
            }]
        );
    }

    #[test]
    fn converts_gaiji_to_visible_text() {
        let root = parse_document(
            r#"ast={{{"text"},lang="lang_00000"},text={[1]={ja={{"番号",{"gaiji",text="①"},{"gaiji",text="②"}}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_block(0).unwrap();

        assert_eq!(line.text, "番号①②");
    }

    #[test]
    fn converts_exfont_to_scaled_character_spans() {
        let root = parse_document(
            r#"ast={{{"text"},lang="lang_00000"},text={[1]={ja={{"「",{"exfont",size="f2"},"小声",{"exfont"},"」",{"exfont",size="f4"},"大声",{"exfont"}}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_block(0).unwrap();

        assert_eq!(line.text, "「小声」大声");
        assert_eq!(
            line.font_spans,
            vec![
                FontSpan {
                    start: 1,
                    end: 3,
                    scale: 0.75,
                },
                FontSpan {
                    start: 4,
                    end: 6,
                    scale: 1.5,
                },
            ]
        );
    }

    #[test]
    fn resolves_raspberry_external_map_progression() {
        let command = Command::from_value(
            &parse_document(r#"{{"select",mode="ex",func="map"}}"#)
                .unwrap()
                .array[0],
        )
        .unwrap();
        assert!(command.is_external_map_select());

        let route = RASPBERRY_MAP_ROUTES[0];
        assert_eq!(route.destination(0.0), Some(("瑠莉-01", 1.0)));
        assert_eq!(route.destination(1.0), Some(("瑠莉-02", 2.0)));
        assert_eq!(route.destination(2.0), Some(("瑠莉-04", -1.0)));
        assert_eq!(route.destination(-1.0), None);
    }

    #[test]
    fn keeps_normal_hamidashi_select_distinct_from_external_map() {
        let command = Command::from_value(
            &parse_document(r#"{{"select",label="select01",text="select"}}"#)
                .unwrap()
                .array[0],
        )
        .unwrap();

        assert!(!command.is_external_map_select());
        assert!(command.is_choice_option());
    }

    #[test]
    fn recognizes_raspberry_direct_caption_choice_and_system_terminator() {
        let root = parse_document(
            r#"{{"select",label="min1",text="うっちゃる"},{"select",name="min-04_01",mode="sys"}}"#,
        )
        .unwrap();
        let option = Command::from_value(&root.array[0]).unwrap();
        let terminator = Command::from_value(&root.array[1]).unwrap();

        assert!(option.is_choice_option());
        assert!(!terminator.is_choice_option());
    }

    #[test]
    fn converts_choice_captions() {
        let root = parse_document(
            r#"ast={{{"select",label="select01",text="select"},{"select",label="select02",text="select"},{"select",name="sample"},lang="lang_00000"},text={[1]={select={ja={"アテナイ式","スパルタ式"}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();

        assert_eq!(
            script.choices_for_block(0),
            Some(["アテナイ式".to_owned(), "スパルタ式".to_owned()].as_slice())
        );
    }

    #[test]
    fn extracts_choice_captions_stored_directly_in_named_seleob_block() {
        let root = parse_document(
            r#"ast={block_00000={{"select",file="route_a",text="select"},{"select",file="route_b",text="select"},{"select",name="sample",mode="sys"},{"text"},select={ja={"相談する","姿を現す"}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();

        assert_eq!(
            script.choices_for_block(0),
            Some(["相談する".to_owned(), "姿を現す".to_owned()].as_slice())
        );
    }

    #[test]
    fn extracts_choice_captions_from_supplied_common_route() {
        let archive = Path::new("root.pfs");
        if !archive.is_file() {
            return;
        }
        let assets = AssetSource::open(archive).unwrap();
        let path = "script/共通-29.ast";
        let source = assets.read_string(path).unwrap();
        let script = Script::load_source(&source, path).unwrap();
        let block_index = script
            .blocks
            .iter()
            .position(|block| block.language_key.as_deref() == Some("lang_00128"))
            .unwrap();

        assert_eq!(
            script.choices_for_block(block_index),
            Some(["アテナイ式".to_owned(), "スパルタ式".to_owned()].as_slice())
        );
    }

    #[test]
    fn parses_all_supplied_scripts() {
        let archive = Path::new("root.pfs");
        if !archive.is_file() {
            return;
        }
        let assets = AssetSource::open(archive).unwrap();
        let mut scripts = HashSet::new();
        for archive_path in pfs::discover_archive_set(archive).unwrap() {
            let archive = Archive::open(archive_path).unwrap();
            for entry in archive.entries() {
                let path = entry.path().replace('\\', "/");
                let lower = path.to_ascii_lowercase();
                if lower.starts_with("script/")
                    && lower.ends_with(".ast")
                    && !path["script/".len()..].contains('/')
                {
                    scripts.insert(path);
                }
            }
        }
        for path in &scripts {
            let source = assets.read_string(path).unwrap();
            Script::load_source(&source, path).unwrap_or_else(|error| panic!("{path}: {error:#}"));
        }
        assert!(scripts.len() >= 200, "expected the supplied AST corpus");
    }

    #[test]
    fn parses_unpacked_development_script_corpora() {
        for (game, directory) in [
            ("hamidashi", "dev/unpacked_assets_hamidashi/script"),
            ("raspberry", "dev/unpacked_assets_raspberry/script"),
            ("seleob", "dev/unpacked_assets_seleob/script"),
            ("totsu", "dev/unpacked_assets_totsu/script"),
        ] {
            let directory = Path::new(directory);
            if !directory.is_dir() {
                continue;
            }

            let mut script_count = 0;
            let mut commands = BTreeSet::new();
            for entry in fs::read_dir(directory).unwrap().filter_map(Result::ok) {
                let path = entry.path();
                if !path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("ast"))
                {
                    continue;
                }
                if path
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("pack.ast"))
                {
                    continue;
                }
                let source = fs::read_to_string(&path).unwrap();
                let name = path.to_string_lossy();
                let script = Script::load_source(&source, &name)
                    .unwrap_or_else(|error| panic!("{name}: {error:#}"));
                script_count += 1;
                commands.extend(
                    script
                        .blocks
                        .iter()
                        .flat_map(|block| &block.commands)
                        .map(|command| command.name.clone()),
                );
            }

            assert!(script_count > 0, "expected unpacked {game} AST scripts");
            eprintln!("{game}: {script_count} scripts, commands={commands:?}");
        }
    }
}
