//! PDF job options (`.joboptions`), the settings files print providers hand out, read as data.
//!
//! The format is PostScript-like: `<< /Key value … >> setdistillerparams`, with names (`/Name`),
//! numbers, `true`/`false`, strings in brackets (`(text)`, with `\050` octal escapes and nested
//! brackets) or in hex (`<FEFF…>`), arrays (`[ … ]`) and nested dicts. The settings are in the first
//! `<< … >>` block; blocks after it (page device settings) are ignored. Nothing in a file is run:
//! a `{ … }` procedure is only a value. [`parse`] never panics: bad input is an error.
//!
//! [`to_preset`] turns the parsed data into the options of a PDF export preset.
//!
//! The keys and their values follow Adobe's public "PDF Creation Settings"
//! (<https://opensource.adobe.com/dc-acrobat-sdk-docs/library/pdfcreation/index.html>, 2 May 2023).

use std::collections::BTreeMap;

mod preset;
pub use preset::{Imported, is_security, to_preset, turns_text};

/// Files larger than this are refused: a real settings file is under 10 KB.
pub const MAX_BYTES: usize = 1_000_000;
/// Deepest nesting of dicts and arrays that is read.
const MAX_DEPTH: usize = 32;

/// One value in a settings block.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `/Name`, without the slash. Bare words that are not numbers or booleans also land here.
    Name(String),
    Num(f64),
    Bool(bool),
    /// `(text)` with escapes resolved.
    Str(String),
    /// `{ … }`: PostScript code, whose text isn't kept.
    Code,
    Array(Vec<Value>),
    Dict(BTreeMap<String, Value>),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum JobOptionsError {
    #[error("the file is larger than 1 MB, so it is not a PDF settings file")]
    TooLarge,
    #[error("no settings block (<< … >>) was found, so this is not a job-options file")]
    NoDict,
    #[error("the settings are cut off or malformed near byte {0}")]
    Malformed(usize),
}

/// The settings block of a `.joboptions` file.
#[derive(Clone, Debug, PartialEq)]
pub struct JobOptions {
    root: BTreeMap<String, Value>,
}

/// The blocks of `/OtherNamespaces` with settings of a page layout export, by the second text of
/// their `/Namespace`: the settings the design applications share, then the layout one's own.
const NAMESPACES: [&str; 2] = ["CreativeSuite", "InDesign"];

/// The name of the block `map` of `/OtherNamespaces`; `None` without a `/Namespace`.
fn namespace(map: &BTreeMap<String, Value>) -> Option<&str> {
    match map.get("Namespace")? {
        Value::Array(items) => match items.get(1)? {
            Value::Str(s) | Value::Name(s) => Some(s),
            _ => None,
        },
        _ => None,
    }
}

impl JobOptions {
    /// The blocks the settings are in, in the order they are looked up: the file's own, then the
    /// [`NAMESPACES`] of `/OtherNamespaces`, then those without a name. A block of another
    /// application may use a key for something else, so its settings are not read.
    fn blocks(&self) -> Vec<&BTreeMap<String, Value>> {
        let others = self.other_blocks();
        let named = NAMESPACES.iter().flat_map(|name| others.iter().filter(move |map| namespace(map) == Some(*name)));
        let nameless = others.iter().filter(|map| namespace(map).is_none());
        std::iter::once(&self.root).chain(named.chain(nameless).copied()).collect()
    }

    fn other_blocks(&self) -> Vec<&BTreeMap<String, Value>> {
        match self.root.get("OtherNamespaces") {
            Some(Value::Array(items)) => items.iter().filter_map(|v| if let Value::Dict(map) = v { Some(map) } else { None }).collect(),
            _ => Vec::new(),
        }
    }

    /// The names of the blocks that are not read.
    fn foreign_blocks(&self) -> Vec<&str> {
        self.other_blocks().into_iter().filter_map(namespace).filter(|name| !NAMESPACES.contains(name)).collect()
    }

    /// The value of `key` in the first block that has it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.blocks().into_iter().find_map(|map| map.get(key))
    }
}

/// Read the first `<< … >>` block of `text`.
pub fn parse(text: &str) -> Result<JobOptions, JobOptionsError> {
    if text.len() > MAX_BYTES {
        return Err(JobOptionsError::TooLarge);
    }
    read(text.as_bytes())
}

fn read(bytes: &[u8]) -> Result<JobOptions, JobOptionsError> {
    let mut parser = Parser { lex: Lexer { bytes, at: 0 } };
    loop {
        match parser.lex.token()? {
            None => return Err(JobOptionsError::NoDict),
            Some((at, Tok::Open)) => return Ok(JobOptions { root: parser.dict(1, at)? }),
            Some(_) => {}
        }
    }
}

/// Read the bytes of a settings file. A file with a UTF-16 byte order mark (`FF FE` or `FE FF`)
/// is decoded as UTF-16. In any other file each string and name has an encoding of its own, see [`decoded`].
pub fn parse_bytes(bytes: &[u8]) -> Result<JobOptions, JobOptionsError> {
    if bytes.len() > MAX_BYTES {
        return Err(JobOptionsError::TooLarge);
    }
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units = rest.as_chunks::<2>().0.iter().map(|pair| unit(*pair));
        char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect::<String>()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => read(utf16(rest, u16::from_le_bytes).as_bytes()),
        [0xFE, 0xFF, rest @ ..] => read(utf16(rest, u16::from_be_bytes).as_bytes()),
        _ => read(bytes),
    }
}

#[derive(Debug)]
enum Tok {
    Open,
    Close,
    ArrOpen,
    ArrClose,
    Name(String),
    Str(String),
    Word(String),
    Code,
    /// A `)`, `}` or single `>` that closes nothing.
    Stray,
}

fn is_delim(c: u8) -> bool {
    c.is_ascii_whitespace() || matches!(c, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

struct Lexer<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at + ahead).copied()
    }

    /// The next token and the byte it starts at; `None` at the end.
    fn token(&mut self) -> Result<Option<(usize, Tok)>, JobOptionsError> {
        let c = loop {
            match self.peek(0) {
                None => return Ok(None),
                Some(c) if c.is_ascii_whitespace() => self.at += 1,
                Some(b'%') => {
                    while self.peek(0).is_some_and(|c| c != b'\n' && c != b'\r') {
                        self.at += 1;
                    }
                }
                Some(c) => break c,
            }
        };
        let start = self.at;
        let tok = match c {
            b'<' if self.peek(1) == Some(b'<') => {
                self.at += 2;
                Tok::Open
            }
            b'>' if self.peek(1) == Some(b'>') => {
                self.at += 2;
                Tok::Close
            }
            b'<' => Tok::Str(self.hex_string(start)?),
            b'[' => {
                self.at += 1;
                Tok::ArrOpen
            }
            b']' => {
                self.at += 1;
                Tok::ArrClose
            }
            b'(' => Tok::Str(self.string(start)?),
            b'{' => {
                self.code(start)?;
                Tok::Code
            }
            b'/' => {
                self.at += 1;
                Tok::Name(self.run(self.at))
            }
            b')' | b'}' | b'>' => {
                self.at += 1;
                Tok::Stray
            }
            _ => Tok::Word(self.run(start)),
        };
        Ok(Some((start, tok)))
    }

    /// Consume non-delimiter bytes and return the text from `from`.
    fn run(&mut self, from: usize) -> String {
        while self.peek(0).is_some_and(|c| !is_delim(c)) {
            self.at += 1;
        }
        utf8_or_latin1(self.bytes.get(from..self.at).unwrap_or_default())
    }

    /// Skips a `{ … }` procedure and the ones in it.
    fn code(&mut self, start: usize) -> Result<(), JobOptionsError> {
        let mut depth = 0usize;
        loop {
            let Some(c) = self.peek(0) else { return Err(JobOptionsError::Malformed(start)) };
            match c {
                // A brace in a string or a comment is text.
                b'(' => {
                    self.string(self.at)?;
                    continue;
                }
                b'%' => {
                    while self.peek(0).is_some_and(|c| c != b'\n' && c != b'\r') {
                        self.at += 1;
                    }
                    continue;
                }
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Ok(());
            }
        }
    }

    /// A `<hex>` string, its bytes as [`decoded`] reads them. Characters that are not hex digits are
    /// skipped.
    fn hex_string(&mut self, start: usize) -> Result<String, JobOptionsError> {
        self.at += 1;
        let mut bytes: Vec<u8> = Vec::new();
        let mut high: Option<u8> = None;
        loop {
            let Some(c) = self.peek(0) else { return Err(JobOptionsError::Malformed(start)) };
            self.at += 1;
            if c == b'>' {
                break;
            }
            let Some(digit) = char::from(c).to_digit(16).and_then(|d| u8::try_from(d).ok()) else { continue };
            match high.take() {
                Some(h) => bytes.push(h << 4 | digit),
                None => high = Some(digit),
            }
        }
        if let Some(h) = high {
            bytes.push(h << 4);
        }
        Ok(decoded(&bytes))
    }

    /// A `(string)`: nested brackets balance, `\ddd` is an octal byte, `\` at the end of a line
    /// joins it with the next, `\x` is `x`.
    fn string(&mut self, start: usize) -> Result<String, JobOptionsError> {
        self.at += 1;
        let mut depth = 1usize;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(c) = self.peek(0) else { return Err(JobOptionsError::Malformed(start)) };
            self.at += 1;
            match c {
                b'\\' => {
                    let Some(e) = self.peek(0) else { return Err(JobOptionsError::Malformed(start)) };
                    self.at += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'\n' => {}
                        b'\r' => {
                            if self.peek(0) == Some(b'\n') {
                                self.at += 1;
                            }
                        }
                        b'0'..=b'7' => {
                            let mut v = u32::from(e - b'0');
                            for _ in 0..2 {
                                match self.peek(0) {
                                    Some(d @ b'0'..=b'7') => {
                                        v = v * 8 + u32::from(d - b'0');
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(u8::try_from(v & 0xff).unwrap_or(b'?'));
                        }
                        other => out.push(other),
                    }
                }
                b'(' => {
                    depth += 1;
                    out.push(c);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(c);
                }
                _ => out.push(c),
            }
        }
        Ok(decoded(&out))
    }
}

/// Bytes as UTF-8, or as Latin-1 when they aren't.
fn utf8_or_latin1(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().copied().map(char::from).collect(), str::to_owned)
}

/// The text of a string's bytes: UTF-16BE after its byte order mark, else [`utf8_or_latin1`].
fn decoded(bytes: &[u8]) -> String {
    let Some(utf16) = bytes.strip_prefix(&[0xFE, 0xFF]) else { return utf8_or_latin1(bytes) };
    let units = utf16.chunks(2).map(|pair| match pair {
        [a, b] => u16::from_be_bytes([*a, *b]),
        [a] => u16::from_be_bytes([*a, 0]),
        _ => 0,
    });
    char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

struct Parser<'a> {
    lex: Lexer<'a>,
}

impl Parser<'_> {
    /// The `key value` pairs up to the closing `>>`; `open_at` is where the `<<` was.
    fn dict(&mut self, depth: usize, open_at: usize) -> Result<BTreeMap<String, Value>, JobOptionsError> {
        let mut map = BTreeMap::new();
        loop {
            match self.lex.token()? {
                None => return Err(JobOptionsError::Malformed(open_at)),
                Some((_, Tok::Close)) => return Ok(map),
                Some((_, Tok::Name(key))) => {
                    let value = self.value(depth)?;
                    map.insert(key, value);
                }
                Some((at, _)) => return Err(JobOptionsError::Malformed(at)),
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, JobOptionsError> {
        match self.lex.token()? {
            None => Err(JobOptionsError::Malformed(self.lex.at)),
            Some((at, tok)) => self.value_from(depth, at, tok),
        }
    }

    fn value_from(&mut self, depth: usize, at: usize, tok: Tok) -> Result<Value, JobOptionsError> {
        if depth > MAX_DEPTH {
            return Err(JobOptionsError::Malformed(at));
        }
        match tok {
            Tok::Open => Ok(Value::Dict(self.dict(depth + 1, at)?)),
            Tok::ArrOpen => {
                let mut items = Vec::new();
                loop {
                    match self.lex.token()? {
                        None => return Err(JobOptionsError::Malformed(at)),
                        Some((_, Tok::ArrClose)) => return Ok(Value::Array(items)),
                        Some((inner, tok)) => items.push(self.value_from(depth + 1, inner, tok)?),
                    }
                }
            }
            Tok::Name(n) => Ok(Value::Name(n)),
            Tok::Str(s) => Ok(Value::Str(s)),
            Tok::Code => Ok(Value::Code),
            Tok::Word(w) => Ok(match w.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ if w.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) => {
                    w.parse::<f64>().map_or(Value::Name(w), Value::Num)
                }
                _ => Value::Name(w),
            }),
            Tok::Close | Tok::ArrClose | Tok::Stray => Err(JobOptionsError::Malformed(at)),
        }
    }
}

#[cfg(test)]
mod tests;
