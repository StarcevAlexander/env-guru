#![deny(missing_docs)]

//! dotenv-style environment handling: .env parsing with quotes and
//! comments, variable interpolation, and a typed `Env` store with
//! required/optional getters. Zero dependencies.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// A .env parse failure with its line number.
#[derive(Debug, PartialEq, Eq)]
pub struct ParseError {
    /// The 1-based line where parsing failed.
    pub line: usize,
    /// What went wrong.
    pub kind: ParseErrorKind,
}

/// The specific parse failure.
#[derive(Debug, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// The line had no `=` separator.
    MissingEquals,
    /// The key was empty or not a valid identifier.
    InvalidKey(String),
    /// A quoted value was never closed.
    UnterminatedQuote,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.kind)
    }
}

impl fmt::Display for ParseErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseErrorKind::MissingEquals => write!(f, "expected KEY=VALUE"),
            ParseErrorKind::InvalidKey(key) => write!(f, "invalid key {key:?}"),
            ParseErrorKind::UnterminatedQuote => write!(f, "unterminated quote"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Why a typed variable lookup failed.
#[derive(Debug, PartialEq, Eq)]
pub enum VarError {
    /// The variable is not set.
    Missing(String),
    /// Set but not parseable as `expected`.
    Parse {
        /// The offending key.
        key: String,
        /// The expected type name.
        expected: &'static str,
    },
}

impl fmt::Display for VarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VarError::Missing(key) => write!(f, "variable {key:?} is not set"),
            VarError::Parse { key, expected } => {
                write!(f, "variable {key:?} is not a valid {expected}")
            }
        }
    }
}

impl std::error::Error for VarError {}

struct RawValue {
    text: String,
    expandable: bool,
}

/// Parses .env text into a key/value map.
pub fn parse(input: &str) -> Result<BTreeMap<String, String>, ParseError> {
    let mut raw: BTreeMap<String, RawValue> = BTreeMap::new();
    for (index, line) in input.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let Some((key, value)) = body.split_once('=') else {
            return Err(ParseError {
                line: index + 1,
                kind: ParseErrorKind::MissingEquals,
            });
        };
        let key = key.trim();
        if !is_valid_key(key) {
            return Err(ParseError {
                line: index + 1,
                kind: ParseErrorKind::InvalidKey(key.to_string()),
            });
        }
        let value = value.trim();
        let parsed = match value.chars().next() {
            Some('\'') => {
                let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\''))
                else {
                    return Err(ParseError {
                        line: index + 1,
                        kind: ParseErrorKind::UnterminatedQuote,
                    });
                };
                RawValue {
                    text: inner.to_string(),
                    expandable: false,
                }
            }
            Some('"') => {
                let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else {
                    return Err(ParseError {
                        line: index + 1,
                        kind: ParseErrorKind::UnterminatedQuote,
                    });
                };
                RawValue {
                    text: unescape(inner),
                    expandable: true,
                }
            }
            _ => {
                let mut cleaned = value;
                if let Some(position) = cleaned.find(" #") {
                    cleaned = &cleaned[..position];
                }
                RawValue {
                    text: cleaned.trim().to_string(),
                    expandable: true,
                }
            }
        };
        raw.insert(key.to_string(), parsed);
    }
    let mut map = BTreeMap::new();
    for (key, raw_value) in &raw {
        if raw_value.expandable {
            let lookup = |name: &str| raw.get(name).map(|v| v.text.clone());
            map.insert(key.clone(), expand_with(&raw_value.text, lookup));
        } else {
            map.insert(key.clone(), raw_value.text.clone());
        }
    }
    Ok(map)
}

/// Expands `$VAR` and `${VAR}` references via `lookup`; `\$` escapes.
pub fn expand_with(value: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'$') {
            chars.next();
            out.push('$');
        } else if c == '$' {
            match chars.peek() {
                Some('{') => {
                    chars.next();
                    let mut body = String::new();
                    for inner in chars.by_ref() {
                        if inner == '}' {
                            break;
                        }
                        body.push(inner);
                    }
                    if let Some((name, default)) = body.split_once(":-") {
                        if is_valid_key(name) {
                            match lookup(name) {
                                Some(value) => out.push_str(&value),
                                None => out.push_str(default),
                            }
                        } else {
                            out.push_str("${");
                            out.push_str(&body);
                            out.push('}');
                        }
                    } else if is_valid_key(&body) {
                        if let Some(value) = lookup(&body) {
                            out.push_str(&value);
                        }
                    } else {
                        out.push_str("${");
                        out.push_str(&body);
                        out.push('}');
                    }
                }
                Some(&c2) if is_key_start(c2) => {
                    let mut name = String::new();
                    name.push(c2);
                    chars.next();
                    while let Some(&next) = chars.peek() {
                        if is_key_char(next) {
                            name.push(next);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    if let Some(value) = lookup(&name) {
                        out.push_str(&value);
                    }
                }
                _ => out.push('$'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// An in-memory environment: ordered key/value pairs with typed getters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Env {
    vars: BTreeMap<String, String>,
}

impl Env {
    /// An empty environment.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds from any key/value pair iterable.
    pub fn from_map<I, K, V>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            vars: entries
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }

    /// Parses .env text (comments, quotes, exports).
    pub fn parse(input: &str) -> Result<Self, ParseError> {
        Ok(Self {
            vars: parse(input)?,
        })
    }

    /// Snapshots the process environment.
    pub fn from_env() -> Self {
        Self {
            vars: std::env::vars().collect(),
        }
    }

    /// Reads and parses a .env file.
    pub fn load(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::parse(&text).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    /// Sets a variable.
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.vars.insert(key.into(), value.into());
    }

    /// Adds all variables of `other`, overwriting on collision.
    pub fn merge(&mut self, other: Env) {
        self.vars.extend(other.vars);
    }

    /// The raw value of `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars.get(key).map(String::as_str)
    }

    /// The raw value or `default`.
    pub fn get_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.get(key).unwrap_or(default)
    }

    /// The raw value or a `Missing` error.
    pub fn require(&self, key: &str) -> Result<&str, VarError> {
        self.get(key)
            .ok_or_else(|| VarError::Missing(key.to_string()))
    }

    /// The value parsed as i64.
    pub fn int(&self, key: &str) -> Result<i64, VarError> {
        let raw = self.require(key)?;
        raw.parse::<i64>().map_err(|_| VarError::Parse {
            key: key.to_string(),
            expected: "integer",
        })
    }

    /// The value as i64 or `default`.
    pub fn int_or(&self, key: &str, default: i64) -> i64 {
        self.int(key).unwrap_or(default)
    }

    /// The value parsed as f64.
    pub fn float(&self, key: &str) -> Result<f64, VarError> {
        let raw = self.require(key)?;
        raw.parse::<f64>().map_err(|_| VarError::Parse {
            key: key.to_string(),
            expected: "number",
        })
    }

    /// The value as f64 or `default`.
    pub fn float_or(&self, key: &str, default: f64) -> f64 {
        self.float(key).unwrap_or(default)
    }

    /// The value parsed as bool (true/false/1/0/yes/no).
    pub fn boolean(&self, key: &str) -> Result<bool, VarError> {
        let raw = self.require(key)?;
        parse_bool(raw).ok_or_else(|| VarError::Parse {
            key: key.to_string(),
            expected: "boolean",
        })
    }

    /// The value as bool or `default`.
    pub fn boolean_or(&self, key: &str, default: bool) -> bool {
        self.boolean(key).unwrap_or(default)
    }

    /// Iterates (key, value) pairs in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.vars.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Number of variables.
    pub fn len(&self) -> usize {
        self.vars.len()
    }

    /// Whether no variables are set.
    pub fn is_empty(&self) -> bool {
        self.vars.is_empty()
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "y" | "on" => Some(true),
        "0" | "false" | "no" | "n" | "off" => Some(false),
        _ => None,
    }
}

fn is_key_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if is_key_start(first) => chars.all(is_key_char),
        _ => false,
    }
}

fn unescape(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('$') => {
                out.push('\\');
                out.push('$');
            }
            Some(escaped) => out.push(escaped),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_files() {
        let env =
            Env::parse("# comment\n\nDEBUG=true\nexport PORT= 8080 \nHOST=localhost\n").unwrap();
        assert_eq!(env.get("DEBUG"), Some("true"));
        assert_eq!(env.get("PORT"), Some("8080"));
        assert_eq!(env.get("HOST"), Some("localhost"));
        assert_eq!(env.len(), 3);
    }

    #[test]
    fn handles_quotes_and_escapes() {
        let env = Env::parse(
            "A='single $KEEP'\nB=\"double \\$HOME\"\nC=\"line\\nbreak\"\nD=\"expanded $WHO\"\nWHO=guru\n",
        )
        .unwrap();
        assert_eq!(env.get("A"), Some("single $KEEP"));
        assert_eq!(env.get("B"), Some("double $HOME"));
        assert_eq!(env.get("C"), Some("line\nbreak"));
        assert_eq!(env.get("D"), Some("expanded guru"));
    }

    #[test]
    fn cuts_trailing_comments() {
        let env = Env::parse("A=value # note\nB=value#note\nC=\"kept # hash\"\n").unwrap();
        assert_eq!(env.get("A"), Some("value"));
        assert_eq!(env.get("B"), Some("value#note"));
        assert_eq!(env.get("C"), Some("kept # hash"));
    }

    #[test]
    fn reports_errors_with_lines() {
        let err = Env::parse("GOOD=1\nBROKEN\n").unwrap_err();
        assert_eq!(err.line, 2);
        assert_eq!(err.kind, ParseErrorKind::MissingEquals);

        let err = Env::parse("1BAD=2\n").unwrap_err();
        assert_eq!(err.kind, ParseErrorKind::InvalidKey("1BAD".to_string()));

        let err = Env::parse("A=\"open\n").unwrap_err();
        assert_eq!(err.kind, ParseErrorKind::UnterminatedQuote);
    }

    #[test]
    fn expands_variables() {
        let env = Env::parse(
            "BASE=/srv\nAPP=$BASE/app\nFULL=${BASE}/log\nMISSING=${NOWHERE:-fallback}\nGONE=$NOWHERE\nESCAPED=\\$BASE\n",
        )
        .unwrap();
        assert_eq!(env.get("APP"), Some("/srv/app"));
        assert_eq!(env.get("FULL"), Some("/srv/log"));
        assert_eq!(env.get("MISSING"), Some("fallback"));
        assert_eq!(env.get("GONE"), Some(""));
        assert_eq!(env.get("ESCAPED"), Some("$BASE"));
    }

    #[test]
    fn typed_access() {
        let env = Env::from_map([
            ("PORT", "8080"),
            ("RATIO", "0.5"),
            ("DEBUG", "YES"),
            ("EMPTY", ""),
        ]);
        assert_eq!(env.int("PORT").unwrap(), 8080);
        assert_eq!(env.float("RATIO").unwrap(), 0.5);
        assert!(env.boolean("DEBUG").unwrap());
        assert!(env.boolean_or("MISSING", true));
        assert_eq!(env.int_or("MISSING", 42), 42);
        assert_eq!(
            env.int("EMPTY"),
            Err(VarError::Parse {
                key: "EMPTY".to_string(),
                expected: "integer"
            })
        );
        assert_eq!(
            env.require("NOWHERE"),
            Err(VarError::Missing("NOWHERE".to_string()))
        );
    }

    #[test]
    fn merges_and_iterates() {
        let mut env = Env::from_map([("A", "1")]);
        env.insert("B", "2");
        env.merge(Env::from_map([("C", "3"), ("A", "override")]));
        let keys: Vec<_> = env.iter().map(|(k, _)| k).collect();
        assert_eq!(keys, vec!["A", "B", "C"]);
        assert_eq!(env.get("A"), Some("override"));
    }

    #[test]
    fn expand_with_lookup_is_public() {
        let expanded = expand_with("hi $NAME", |name| {
            if name == "NAME" {
                Some("guru".to_string())
            } else {
                None
            }
        });
        assert_eq!(expanded, "hi guru");
    }
}
