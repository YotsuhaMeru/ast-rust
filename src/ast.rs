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

impl Script {
    pub fn load_source(source: &str, name: &str) -> Result<Self> {
        let root = parse_document(source).with_context(|| format!("failed to parse {name}"))?;
        Self::from_table(&root).with_context(|| format!("invalid script structure in {name}"))
    }

    pub fn from_table(root: &Table) -> Result<Self> {
        let mut script = Self::default();
        for value in &root.array {
            let Value::Table(block_table) = value else {
                continue;
            };
            let mut block = Block {
                language_key: block_table.string("lang").map(str::to_owned),
                ..Block::default()
            };
            for value in &block_table.array {
                if let Some(command) = Command::from_value(value) {
                    block.commands.push(command);
                }
            }
            script.blocks.push(block);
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

        if let Some(label_table) = root.table("label") {
            for (name, value) in &label_table.fields {
                let Value::Table(position) = value else {
                    continue;
                };
                let block = position.integer("block").unwrap_or(1).max(1) as usize - 1;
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

    pub fn dialogue_for_key(&self, key: Option<&str>) -> Option<&Dialogue> {
        self.dialogue.get(&text_index_for_key(key)?)
    }

    pub fn choices_for_key(&self, key: Option<&str>) -> Option<&[String]> {
        self.choices
            .get(&text_index_for_key(key)?)
            .map(Vec::as_slice)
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
}

impl Dialogue {
    fn from_value(value: &Value) -> Option<Self> {
        let Value::Table(table) = value else {
            return None;
        };
        let speaker = table
            .table("name")
            .and_then(|name| name.string("name"))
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
        })
    }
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
                    Some("ruby") => {
                        if let Some(reading) = table.string("text") {
                            *open_ruby = Some(OpenRuby {
                                start: *character_count,
                                reading: reading.to_owned(),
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
    use crate::{assets::AssetSource, parser::parse_document};
    use artemis_ast_runtime::pfs::{self, Archive};
    use std::{collections::HashSet, path::Path};

    #[test]
    fn converts_blocks_and_dialogue() {
        let root = parse_document(r#"ast={{{"text"},lang="lang_00000"},text={[1]={name={name="華乃"},ja={{"前半",{"rt2"},{"ruby",text="こうはん"},"後半",{"/ruby"}}},vo={{"vo",file="fem_kan_1",ch="kan"}}}},label={}}"#).unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_key(Some("lang_00000")).unwrap();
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
    fn converts_gaiji_to_visible_text() {
        let root = parse_document(
            r#"ast={{{"text"},lang="lang_00000"},text={[1]={ja={{"番号",{"gaiji",text="①"},{"gaiji",text="②"}}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_key(Some("lang_00000")).unwrap();

        assert_eq!(line.text, "番号①②");
    }

    #[test]
    fn converts_exfont_to_scaled_character_spans() {
        let root = parse_document(
            r#"ast={{{"text"},lang="lang_00000"},text={[1]={ja={{"「",{"exfont",size="f2"},"小声",{"exfont"},"」",{"exfont",size="f4"},"大声",{"exfont"}}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();
        let line = script.dialogue_for_key(Some("lang_00000")).unwrap();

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
    fn converts_choice_captions() {
        let root = parse_document(
            r#"ast={{{"select",label="select01",text="select"},{"select",label="select02",text="select"},{"select",name="sample"},lang="lang_00000"},text={[1]={select={ja={"アテナイ式","スパルタ式"}}}},label={}}"#,
        )
        .unwrap();
        let script = Script::from_table(&root).unwrap();

        assert_eq!(
            script.choices_for_key(Some("lang_00000")),
            Some(["アテナイ式".to_owned(), "スパルタ式".to_owned()].as_slice())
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

        assert_eq!(
            script.choices_for_key(Some("lang_00128")),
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
}
