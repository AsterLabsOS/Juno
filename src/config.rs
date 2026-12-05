//! Project configuration: `juno.json`.
//!
//! Every Juno project has a `juno.json`. It selects the compilation target and
//! names the UI factory that JSX lowers to. The defaults are the Aster UI
//! contract; the actual UI implementation lives in the OS project and is linked
//! at package/boot time.

use crate::error::Error;
use crate::parser::JsxConfig;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const CONFIG_FILE: &str = "juno.json";

#[derive(Clone, Debug)]
pub struct ProjectConfig {
    pub target: String,
    pub ui_factory: String,
    pub ui_fragment: String,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            target: "aster".to_string(),
            ui_factory: "AsterUI.createElement".to_string(),
            ui_fragment: "AsterUI.createFragment".to_string(),
        }
    }
}

impl ProjectConfig {
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let root = parse_json(text)
            .map_err(|message| Error::plain(format!("{CONFIG_FILE}: {message}")))?;
        let mut config = Self::default();
        if let Some(target) = root.get("target").and_then(Json::as_str) {
            config.target = target.to_string();
        }
        if let Some(ui) = root.get("ui") {
            if let Some(factory) = ui.get("factory").and_then(Json::as_str) {
                config.ui_factory = factory.to_string();
            }
            if let Some(fragment) = ui.get("fragment").and_then(Json::as_str) {
                config.ui_fragment = fragment.to_string();
            }
        }
        Ok(config)
    }

    pub fn load(project: &Path) -> Result<Self, Error> {
        let path = project.join(CONFIG_FILE);
        let text = fs::read_to_string(&path).map_err(|error| {
            Error::plain(format!(
                "cannot read {}: {error}; every Juno project needs a {CONFIG_FILE}",
                path.display()
            ))
        })?;
        Self::from_json(&text)
            .map_err(|error| Error::plain(format!("{}: {}", path.display(), error.message)))
    }

    pub fn load_or_default(project: &Path) -> Result<Self, Error> {
        let path = project.join(CONFIG_FILE);
        if path.is_file() {
            let text = fs::read_to_string(&path).map_err(|error| {
                Error::plain(format!("cannot read {}: {error}", path.display()))
            })?;
            Self::from_json(&text)
                .map_err(|error| Error::plain(format!("{}: {}", path.display(), error.message)))
        } else {
            Ok(Self::default())
        }
    }

    pub fn jsx(&self) -> JsxConfig {
        JsxConfig {
            factory: split_path(&self.ui_factory),
            fragment: split_path(&self.ui_fragment),
        }
    }
}

fn split_path(path: &str) -> Vec<String> {
    path.split('.')
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(entries) => entries.get(key),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }
}

fn parse_json(text: &str) -> Result<Json, String> {
    let mut parser = JsonParser {
        chars: text.chars().collect(),
        index: 0,
    };
    parser.skip_whitespace();
    let value = parser.value()?;
    parser.skip_whitespace();
    if parser.index != parser.chars.len() {
        return Err(format!(
            "unexpected trailing input at character {}",
            parser.index + 1
        ));
    }
    Ok(value)
}

struct JsonParser {
    chars: Vec<char>,
    index: usize,
}

impl JsonParser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.index += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(ch) if ch.is_whitespace()) {
            self.index += 1;
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_whitespace();
        match self.peek() {
            Some('{') => self.object(),
            Some('[') => self.array(),
            Some('"') => Ok(Json::String(self.string()?)),
            Some('t') => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            Some('f') => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            Some('n') => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            Some(ch) if ch == '-' || ch.is_ascii_digit() => self.number(),
            Some(other) => Err(format!("unexpected '{other}'")),
            None => Err("unexpected end of file".to_string()),
        }
    }

    fn literal(&mut self, text: &str) -> Result<(), String> {
        for expected in text.chars() {
            if self.bump() != Some(expected) {
                return Err(format!("expected `{text}`"));
            }
        }
        Ok(())
    }

    fn string(&mut self) -> Result<String, String> {
        if self.bump() != Some('"') {
            return Err("expected a string".to_string());
        }
        let mut value = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(value),
                Some('\\') => match self.bump() {
                    Some('"') => value.push('"'),
                    Some('\\') => value.push('\\'),
                    Some('/') => value.push('/'),
                    Some('b') => value.push('\u{0008}'),
                    Some('f') => value.push('\u{000c}'),
                    Some('n') => value.push('\n'),
                    Some('r') => value.push('\r'),
                    Some('t') => value.push('\t'),
                    Some('u') => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let digit = self
                                .bump()
                                .and_then(|ch| ch.to_digit(16))
                                .ok_or_else(|| "invalid unicode escape".to_string())?;
                            code = code * 16 + digit;
                        }
                        value.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    Some(other) => return Err(format!("invalid escape '\\{other}'")),
                    None => return Err("unterminated string".to_string()),
                },
                Some(ch) => value.push(ch),
                None => return Err("unterminated string".to_string()),
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.index;
        if self.peek() == Some('-') {
            self.index += 1;
        }
        while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
            self.index += 1;
        }
        if self.peek() == Some('.') {
            self.index += 1;
            while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                self.index += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.index += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.index += 1;
            }
            while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                self.index += 1;
            }
        }
        let text: String = self.chars[start..self.index].iter().collect();
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| format!("invalid number '{text}'"))
    }

    fn object(&mut self) -> Result<Json, String> {
        self.index += 1; // {
        let mut entries = BTreeMap::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.index += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_whitespace();
            let key = self.string()?;
            self.skip_whitespace();
            if self.bump() != Some(':') {
                return Err("expected `:` in an object".to_string());
            }
            let value = self.value()?;
            entries.insert(key, value);
            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Ok(Json::Object(entries)),
                _ => return Err("expected `,` or `}` in an object".to_string()),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.index += 1; // [
        let mut values = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.index += 1;
            return Ok(Json::Array(values));
        }
        loop {
            values.push(self.value()?);
            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some(']') => return Ok(Json::Array(values)),
                _ => return Err("expected `,` or `]` in an array".to_string()),
            }
        }
    }
}
