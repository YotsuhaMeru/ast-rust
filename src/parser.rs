use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Number(f64),
    String(String),
    Identifier(String),
    Table(Table),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub array: Vec<Value>,
    pub fields: BTreeMap<String, Value>,
    pub indices: BTreeMap<i64, Value>,
}

impl Table {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.fields.get(key)
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::String(value) | Value::Identifier(value)) => Some(value),
            _ => None,
        }
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        match self.get(key) {
            Some(Value::Number(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn integer(&self, key: &str) -> Option<i64> {
        self.number(key).map(|value| value as i64)
    }

    pub fn table(&self, key: &str) -> Option<&Table> {
        match self.get(key) {
            Some(Value::Table(value)) => Some(value),
            _ => None,
        }
    }
}

pub fn parse_document(source: &str) -> Result<Table> {
    let mut parser = Parser::new(source.trim_start_matches('\u{feff}'));
    parser.skip_trivia();

    if parser.peek_char() == Some('{') {
        return match parser.parse_value()? {
            Value::Table(table) => Ok(table),
            _ => unreachable!("a value beginning with '{{' must be a table"),
        };
    }

    loop {
        parser.skip_trivia();
        if parser.peek_char().is_none() {
            bail!("document does not contain an ast table");
        }
        let name = parser.parse_identifier()?;
        parser.skip_trivia();
        parser.expect('=')?;
        parser.skip_trivia();
        let value = parser.parse_value()?;
        match (name.as_str(), value) {
            ("ast", Value::Table(table)) => return Ok(table),
            ("ast", _) => bail!("document ast value must be a table"),
            (_, Value::Table(table)) => return Ok(table),
            _ => {}
        }
    }
}

pub fn parse_named_table(source: &str, target: &str) -> Result<Option<Table>> {
    let mut parser = Parser::new(source.trim_start_matches('\u{feff}'));
    loop {
        parser.skip_trivia();
        if parser.peek_char().is_none() {
            return Ok(None);
        }
        let name = parser.parse_identifier()?;
        parser.skip_trivia();
        parser.expect('=')?;
        parser.skip_trivia();
        let value = parser.parse_value()?;
        if name == target {
            return match value {
                Value::Table(table) => Ok(Some(table)),
                _ => bail!("named document value {target:?} must be a table"),
            };
        }
    }
}

struct Parser<'a> {
    source: &'a str,
    position: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            position: 0,
        }
    }

    fn parse_value(&mut self) -> Result<Value> {
        self.skip_trivia();
        match self.peek_char() {
            Some('{') => self.parse_table().map(Value::Table),
            Some('[') if self.long_string_equals_count().is_some() => {
                self.parse_long_string().map(Value::String)
            }
            Some('"' | '\'') => self.parse_string().map(Value::String),
            Some('-' | '0'..='9') => self.parse_number().map(Value::Number),
            Some(_) if self.peek_identifier().is_some() => {
                let identifier = self.parse_identifier()?;
                Ok(match identifier.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "nil" => Value::Nil,
                    _ => Value::Identifier(identifier),
                })
            }
            Some(character) => bail!(
                "unexpected character {character:?} at byte {}",
                self.position
            ),
            None => bail!("unexpected end of input"),
        }
    }

    fn parse_table(&mut self) -> Result<Table> {
        self.expect('{')?;
        let mut table = Table::default();
        loop {
            self.skip_trivia();
            if self.consume('}') {
                return Ok(table);
            }

            if self.peek_char() == Some('[') && self.long_string_equals_count().is_none() {
                self.consume('[');
                self.skip_trivia();
                let key = self.parse_value()?;
                self.skip_trivia();
                self.expect(']')?;
                self.skip_trivia();
                self.expect('=')?;
                let value = self.parse_value()?;
                match key {
                    Value::Number(number) => {
                        table.indices.insert(number as i64, value);
                    }
                    Value::String(string) | Value::Identifier(string) => {
                        table.fields.insert(string, value);
                    }
                    _ => bail!("unsupported table key at byte {}", self.position),
                }
            } else if let Some(identifier) = self.peek_identifier() {
                let checkpoint = self.position;
                let key = identifier.to_owned();
                self.parse_identifier()?;
                self.skip_trivia();
                if self.consume('=') {
                    table.fields.insert(key, self.parse_value()?);
                } else {
                    self.position = checkpoint;
                    table.array.push(self.parse_value()?);
                }
            } else {
                table.array.push(self.parse_value()?);
            }

            self.skip_trivia();
            if self.consume(',') || self.consume(';') {
                continue;
            }
            if self.peek_char() != Some('}') {
                bail!("expected ',' or '}}' at byte {}", self.position);
            }
        }
    }

    fn parse_long_string(&mut self) -> Result<String> {
        let equals_count = self
            .long_string_equals_count()
            .context("expected long string opening delimiter")?;
        self.position += equals_count + 2;
        let content_start = self.position;
        let closing = format!("]{}]", "=".repeat(equals_count));
        let Some(relative_end) = self.source[content_start..].find(&closing) else {
            bail!("unterminated long string at byte {content_start}");
        };
        let content_end = content_start + relative_end;
        self.position = content_end + closing.len();
        Ok(self.source[content_start..content_end].to_owned())
    }

    fn long_string_equals_count(&self) -> Option<usize> {
        let rest = self.source.get(self.position..)?;
        let bytes = rest.as_bytes();
        if bytes.first() != Some(&b'[') {
            return None;
        }
        let equals_count = bytes[1..].iter().take_while(|&&byte| byte == b'=').count();
        (bytes.get(equals_count + 1) == Some(&b'[')).then_some(equals_count)
    }

    fn parse_string(&mut self) -> Result<String> {
        let quote = self.next_char().context("expected string quote")?;
        let mut output = String::new();
        while let Some(character) = self.next_char() {
            if character == quote {
                return Ok(output);
            }
            if character == '\\' {
                let escaped = self.next_char().context("unterminated string escape")?;
                output.push(match escaped {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '\\' => '\\',
                    '"' => '"',
                    '\'' => '\'',
                    other => other,
                });
            } else {
                output.push(character);
            }
        }
        bail!("unterminated string")
    }

    fn parse_number(&mut self) -> Result<f64> {
        let start = self.position;
        if self.peek_char() == Some('-') {
            self.next_char();
        }
        while matches!(
            self.peek_char(),
            Some('0'..='9' | '.' | 'e' | 'E' | '+' | '-')
        ) {
            self.next_char();
        }
        self.source[start..self.position]
            .parse()
            .with_context(|| format!("invalid number at byte {start}"))
    }

    fn parse_identifier(&mut self) -> Result<String> {
        let start = self.position;
        let Some(first) = self.peek_char() else {
            bail!("expected identifier at end of input")
        };
        if !(first == '_' || first.is_alphabetic()) {
            bail!("expected identifier at byte {}", self.position);
        }
        self.next_char();
        while matches!(self.peek_char(), Some(character) if character == '_' || character.is_alphanumeric())
        {
            self.next_char();
        }
        Ok(self.source[start..self.position].to_owned())
    }

    fn peek_identifier(&self) -> Option<&str> {
        let mut chars = self.source[self.position..].char_indices();
        let (_, first) = chars.next()?;
        if !(first == '_' || first.is_alphabetic()) {
            return None;
        }
        let mut end = first.len_utf8();
        for (index, character) in chars {
            if character == '_' || character.is_alphanumeric() {
                end = index + character.len_utf8();
            } else {
                break;
            }
        }
        Some(&self.source[self.position..self.position + end])
    }

    fn skip_trivia(&mut self) {
        loop {
            while matches!(self.peek_char(), Some(character) if character.is_whitespace()) {
                self.next_char();
            }
            if self.source[self.position..].starts_with("--") {
                while !matches!(self.next_char(), None | Some('\n')) {}
            } else if self.source[self.position..].starts_with("//") {
                while !matches!(self.next_char(), None | Some('\n')) {}
            } else {
                break;
            }
        }
    }

    fn expect(&mut self, expected: char) -> Result<()> {
        if self.consume(expected) {
            Ok(())
        } else {
            bail!("expected {expected:?} at byte {}", self.position)
        }
    }

    fn consume(&mut self, expected: char) -> bool {
        if self.peek_char() == Some(expected) {
            self.next_char();
            true
        } else {
            false
        }
    }

    fn peek_char(&self) -> Option<char> {
        self.source[self.position..].chars().next()
    }

    fn next_char(&mut self) -> Option<char> {
        let character = self.peek_char()?;
        self.position += character.len_utf8();
        Some(character)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ast_table_after_version_assignment() {
        let source = r#"astver = 2.0 ast = {block_00000={{"text"}}}"#;
        let root = parse_document(source).unwrap();

        assert!(root.table("block_00000").is_some());
    }

    #[test]
    fn parses_named_table_after_an_earlier_assignment() {
        let source = r#"init={game_title="Raspberry"} csv={sysse={brand={id=1,"voice"}}}"#;
        let csv = parse_named_table(source, "csv").unwrap().unwrap();

        assert_eq!(
            csv.table("sysse")
                .and_then(|sysse| sysse.table("brand"))
                .and_then(|brand| brand.array.first()),
            Some(&Value::String("voice".to_owned()))
        );
        assert!(parse_named_table(source, "missing").unwrap().is_none());
    }

    #[test]
    fn parses_lua_long_strings_without_confusing_them_for_table_keys() {
        let root = parse_document(
            r#"lang={system={indent_en=[[''""]],escaped=[=[text with ]] inside]=]}}"#,
        )
        .unwrap();
        let system = root.table("system").unwrap();

        assert_eq!(system.string("indent_en"), Some("''\"\""));
        assert_eq!(system.string("escaped"), Some("text with ]] inside"));
    }

    #[test]
    fn parses_artemis_style_document() {
        let source = r#"ast={{{"bg",file="bg001",time=500},{"text"},lang="lang_00001"},text={[1]={name={name="華乃"},ja={{"台詞",{"rt2"},"続き"}}}},label={start={block=1,label=2}}}"#;
        let root = parse_document(source).unwrap();
        assert_eq!(root.array.len(), 1);
        assert!(root.table("text").is_some());
        assert!(root.table("label").is_some());
    }
}
