mod extradata;
mod legacy;
mod reader;
mod text;
mod writer;

pub use extradata::{
    ExtradataDecodeError, KARA_FROM_KEY, KARA_SOURCE_KEY, MAX_EXTRADATA_VALUE_BYTES,
    extradata_by_id, extradata_line, extradata_prefix, extradata_prefix_text, parse_extradata_line,
    resolve_extradata, try_parse_extradata_line,
};
pub use legacy::{ass_time_milliseconds, atoi, parse_ass_time};
pub use reader::load_ass;
pub use writer::{ass_event_text, ass_time_text, encode_ass};

use crate::types::{
    DocumentTime, Extradata, ExtradataEntry, FormatRecord, GroupMarker, LineStatus, LineVisibility,
    OpaqueRecord, PropertyRecord, SectionKind, SourceSpan, StyleRecord, TextEncoding,
};
use std::sync::Arc;

/// One ASS `Dialogue:` or `Comment:` line in an [`AssDocument`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssEvent {
    pub id: u64,
    pub comment: bool,
    pub layer: i64,
    pub start: DocumentTime,
    pub end: DocumentTime,
    pub style: Vec<u8>,
    pub actor: Vec<u8>,
    pub margin_left: i64,
    pub margin_right: i64,
    pub margin_vertical: i64,
    pub effect: Vec<u8>,
    pub text: Vec<u8>,
    pub translation: Vec<u8>,
    pub bookmark: bool,
    pub visibility: LineVisibility,
    pub group: GroupMarker,
    pub outer_groups: Vec<GroupMarker>,
    pub unconfirmed: bool,
    pub extradata_ids: Vec<u32>,
    pub extra: Vec<Extradata>,
    pub generated_from: u64,
    pub span: SourceSpan,
    pub original_span: Option<SourceSpan>,
    pub unparsed: bool,
    pub inserted: bool,
    pub edited: bool,
    pub speaker: Option<String>,
    pub status: Option<LineStatus>,
    pub forced: bool,
    pub sound: bool,
}

impl AssEvent {
    pub fn group_depth(&self) -> usize {
        let member = matches!(self.group, GroupMarker::Opened | GroupMarker::Closed);
        self.outer_groups.len() + usize::from(member)
    }

    pub fn is_in_closed_group(&self) -> bool {
        self.group == GroupMarker::Closed || self.outer_groups.contains(&GroupMarker::Closed)
    }

    pub fn view(&self) -> AssEventView<'_> {
        AssEventView {
            comment: self.comment,
            layer: self.layer,
            start: self.start,
            end: self.end,
            style: &self.style,
            actor: &self.actor,
            margin_left: self.margin_left,
            margin_right: self.margin_right,
            margin_vertical: self.margin_vertical,
            effect: &self.effect,
            text: &self.text,
            translation: &self.translation,
            bookmark: self.bookmark,
            visibility: self.visibility,
            group: self.group,
            outer_groups: &self.outer_groups,
            extra: &self.extra,
        }
    }
}

/// Borrowed view of an ASS event line's core fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssEventView<'a> {
    pub comment: bool,
    pub layer: i64,
    pub start: DocumentTime,
    pub end: DocumentTime,
    pub style: &'a [u8],
    pub actor: &'a [u8],
    pub margin_left: i64,
    pub margin_right: i64,
    pub margin_vertical: i64,
    pub effect: &'a [u8],
    pub text: &'a [u8],
    pub translation: &'a [u8],
    pub bookmark: bool,
    pub visibility: LineVisibility,
    pub group: GroupMarker,
    pub outer_groups: &'a [GroupMarker],
    pub extra: &'a [Extradata],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssRecord {
    Line(Box<AssEvent>),
    Style(Box<StyleRecord>),
    Property(Box<PropertyRecord>),
    Format(Box<FormatRecord>),
    Opaque(OpaqueRecord),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssSection {
    pub kind: SectionKind,
    pub header: Vec<u8>,
    pub header_span: Option<SourceSpan>,
    pub records: Vec<AssRecord>,
}

/// Structured ASS script produced by [`load_ass`] or [`crate::compile_to_ass`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssDocument {
    pub source: Arc<[u8]>,
    pub encoding: TextEncoding,
    pub sections: Vec<AssSection>,
    pub extradata: Vec<ExtradataEntry>,
}

impl Default for AssDocument {
    fn default() -> Self {
        Self {
            source: Arc::from([]),
            encoding: TextEncoding::Utf8,
            sections: Vec::new(),
            extradata: Vec::new(),
        }
    }
}

impl AssDocument {
    pub fn lines(&self) -> impl Iterator<Item = &AssEvent> {
        self.sections
            .iter()
            .flat_map(|s| s.records.iter())
            .filter_map(|r| match r {
                AssRecord::Line(line) => Some(line.as_ref()),
                _ => None,
            })
    }

    pub fn script_info(&self, key: &[u8]) -> Option<&[u8]> {
        self.sections
            .iter()
            .filter(|s| s.kind == SectionKind::ScriptInfo)
            .flat_map(|s| s.records.iter())
            .filter_map(|r| match r {
                AssRecord::Property(p) if p.key == key => Some(p.value.as_slice()),
                _ => None,
            })
            .next_back()
    }
}
