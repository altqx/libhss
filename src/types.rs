#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithmeticError {
    Overflow,
    DivisionByZero,
    InvalidRate,
    OutOfRange,
}

pub type Checked<T> = Result<T, ArithmeticError>;

pub const MICROS_PER_SECOND: i64 = 1_000_000;

#[inline]
pub const fn checked_add(a: i64, b: i64) -> Checked<i64> {
    match a.checked_add(b) {
        Some(v) => Ok(v),
        None => Err(ArithmeticError::Overflow),
    }
}

#[inline]
pub const fn checked_sub(a: i64, b: i64) -> Checked<i64> {
    match a.checked_sub(b) {
        Some(v) => Ok(v),
        None => Err(ArithmeticError::Overflow),
    }
}

#[inline]
pub const fn checked_mul(a: i64, b: i64) -> Checked<i64> {
    match a.checked_mul(b) {
        Some(v) => Ok(v),
        None => Err(ArithmeticError::Overflow),
    }
}

/// Signed duration in microseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeDelta(i64);

impl TimeDelta {
    #[inline]
    pub const fn from_microseconds(microseconds: i64) -> Self {
        Self(microseconds)
    }

    #[inline]
    pub const fn from_milliseconds(milliseconds: i64) -> Checked<Self> {
        match checked_mul(milliseconds, 1000) {
            Ok(us) => Ok(Self(us)),
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub const fn microseconds(self) -> i64 {
        self.0
    }

    #[inline]
    pub const fn plus(self, other: Self) -> Checked<Self> {
        match checked_add(self.0, other.0) {
            Ok(us) => Ok(Self(us)),
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub const fn minus(self, other: Self) -> Checked<Self> {
        match checked_sub(self.0, other.0) {
            Ok(us) => Ok(Self(us)),
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub const fn negated(self) -> Checked<Self> {
        match checked_sub(0, self.0) {
            Ok(us) => Ok(Self(us)),
            Err(e) => Err(e),
        }
    }
}

/// A position on the subtitle timeline in microseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentTime(i64);

impl DocumentTime {
    #[inline]
    pub const fn from_microseconds(microseconds: i64) -> Self {
        Self(microseconds)
    }

    #[inline]
    pub const fn from_milliseconds(milliseconds: i64) -> Checked<Self> {
        match checked_mul(milliseconds, 1000) {
            Ok(us) => Ok(Self(us)),
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub const fn microseconds(self) -> i64 {
        self.0
    }

    #[inline]
    pub const fn plus(self, delta: TimeDelta) -> Checked<Self> {
        match checked_add(self.0, delta.microseconds()) {
            Ok(us) => Ok(Self(us)),
            Err(e) => Err(e),
        }
    }

    #[inline]
    pub const fn minus(self, other: Self) -> Checked<TimeDelta> {
        match checked_sub(self.0, other.0) {
            Ok(us) => Ok(TimeDelta(us)),
            Err(e) => Err(e),
        }
    }
}

/// A record's byte range in the source, without its line terminator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceSpan {
    pub offset: usize,
    pub length: usize,
    /// 0 for the last line, 1 for LF or CR, 2 for CRLF.
    pub terminator_length: u8,
}

impl SourceSpan {
    pub const fn end(&self) -> usize {
        self.offset + self.length
    }

    pub const fn full_len(&self) -> usize {
        self.length + self.terminator_length as usize
    }

    pub const fn full_end(&self) -> usize {
        self.offset + self.full_len()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextEncoding {
    #[default]
    Utf8,
    Utf8WithBom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStatus {
    Draft,
    Translated,
    Edited,
    Checked,
    Final,
}

impl LineStatus {
    pub const ALL: [Self; 5] = [
        Self::Draft,
        Self::Translated,
        Self::Edited,
        Self::Checked,
        Self::Final,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == s)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Translated => "translated",
            Self::Edited => "edited",
            Self::Checked => "checked",
            Self::Final => "final",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SectionKind {
    #[default]
    Preamble,
    ScriptInfo,
    Styles,
    SsaStyles,
    Events,
    Fonts,
    Graphics,
    Unknown,
    Hikari,
    Cues,
    AegisubExtradata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Font,
    Graphic,
}

impl AttachmentKind {
    pub fn entry_prefix(self) -> &'static [u8] {
        match self {
            Self::Font => b"fontname:",
            Self::Graphic => b"filename:",
        }
    }

    pub fn of_section(kind: SectionKind) -> Option<Self> {
        match kind {
            SectionKind::Fonts => Some(Self::Font),
            SectionKind::Graphics => Some(Self::Graphic),
            _ => None,
        }
    }
}

/// One `[Aegisub Extradata]` value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extradata {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtradataEntry {
    pub id: u32,
    pub data: Extradata,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StyleRecord {
    pub name: Vec<u8>,
    /// The positional fields after `Style:`, untrimmed.
    pub fields: Vec<Vec<u8>>,
    pub span: SourceSpan,
    pub inserted: bool,
    pub edited: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PropertyRecord {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
    pub span: SourceSpan,
    pub edited: bool,
    pub inserted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormatRecord {
    pub fields: Vec<Vec<u8>>,
    pub span: SourceSpan,
}

/// A line kept verbatim: blank lines, comments, attachment data, unknown content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpaqueRecord {
    pub span: SourceSpan,
    /// Added programmatically: written as this line.
    pub inserted: Option<Box<[u8]>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineVisibility {
    #[default]
    Visible,
    Hidden,
    VisibleBlock,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GroupMarker {
    #[default]
    None,
    Description,
    Opened,
    Closed,
}

pub fn names_windows_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    port.is_some_and(|number| {
        let mut digits = number.chars();
        matches!(
            (digits.next(), digits.next()),
            (Some('0'..='9' | '¹' | '²' | '³'), None)
        )
    })
}
