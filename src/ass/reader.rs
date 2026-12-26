use crate::ass::extradata::{
    extradata_by_id, extradata_prefix, link_generated_lines, parse_extradata_line,
    resolve_extradata,
};
use crate::ass::legacy::{actor_markers, atoi, parse_ass_time};
use crate::ass::text::{
    eq_ignore_ascii_case, find_byte, split_all, trim, trim_left, trim_right, valid_utf8,
};
use crate::ass::{AssDocument, AssEvent, AssRecord, AssSection};
use crate::types::{
    DocumentTime, ExtradataEntry, FormatRecord, OpaqueRecord, PropertyRecord, SectionKind,
    SourceSpan, StyleRecord, TextEncoding,
};
use std::sync::Arc;

pub(crate) const UNCONFIRMED_EFFECT: &[u8] = br"\fD";
const LEGACY_UNCONFIRMED_EFFECT: &[u8] = b"\x0cD";

fn is_unconfirmed_effect(effect: &[u8]) -> bool {
    effect == UNCONFIRMED_EFFECT || effect == LEGACY_UNCONFIRMED_EFFECT
}

fn header_kind(header: &[u8]) -> SectionKind {
    if eq_ignore_ascii_case(header, b"[Aegisub Extradata]") {
        return SectionKind::AegisubExtradata;
    }
    const PREFIXES: [(&[u8], SectionKind); 7] = [
        (b"[Script Info]", SectionKind::ScriptInfo),
        (b"[V4+", SectionKind::Styles),
        (b"[V4", SectionKind::SsaStyles),
        (b"[Eve", SectionKind::Events),
        (b"[Fonts]", SectionKind::Fonts),
        (b"[Graphics]", SectionKind::Graphics),
        (b"[Hikari]", SectionKind::Hikari),
    ];
    PREFIXES
        .iter()
        .find(|(prefix, _)| header.starts_with(prefix))
        .map_or(SectionKind::Unknown, |(_, kind)| *kind)
}

fn fields(rest: &[u8]) -> Vec<Vec<u8>> {
    split_all(rest, b',')
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect()
}

fn split_event_prefix(view: &[u8]) -> Option<([&[u8]; 9], &[u8])> {
    let mut parts: [&[u8]; 9] = [&[]; 9];
    let mut pos = 0;
    for slot in &mut parts[..8] {
        let comma = find_byte(&view[pos..], b',')?;
        *slot = &view[pos..pos + comma];
        pos += comma + 1;
    }
    match find_byte(&view[pos..], b',') {
        Some(comma) => {
            parts[8] = &view[pos..pos + comma];
            Some((parts, &view[pos + comma + 1..]))
        }
        None => {
            parts[8] = &view[pos..];
            Some((parts, &[]))
        }
    }
}

/// Parses an ASS byte slice into an [`AssDocument`], keeping sections, styles, events, and extradata.
pub fn load_ass(bytes: &[u8]) -> AssDocument {
    Loader::new(bytes).run()
}

struct Loader {
    source: Arc<[u8]>,
    encoding: TextEncoding,
    sections: Vec<AssSection>,
    extradata: Vec<ExtradataEntry>,
    has_extradata_refs: bool,
    next_line_id: u64,
    spans: Vec<SourceSpan>,
    next: usize,
    tl_style: Option<Vec<u8>>,
}

impl Loader {
    fn new(bytes: &[u8]) -> Self {
        Self {
            source: Arc::from(bytes),
            encoding: TextEncoding::Utf8,
            sections: Vec::new(),
            extradata: Vec::new(),
            has_extradata_refs: false,
            next_line_id: 1,
            spans: Vec::with_capacity(bytes.len() / 64),
            next: 0,
            tl_style: None,
        }
    }

    fn run(mut self) -> AssDocument {
        let b = Arc::clone(&self.source);
        let mut pos = 0;
        if b.starts_with(&[0xef, 0xbb, 0xbf]) {
            self.encoding = TextEncoding::Utf8WithBom;
            pos = 3;
        } else if b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]) {
            let span = SourceSpan {
                offset: 0,
                length: b.len(),
                terminator_length: 0,
            };
            self.current().records.push(AssRecord::Opaque(OpaqueRecord {
                span,
                inserted: None,
            }));
            return self.finish();
        }
        let all_utf8 = valid_utf8(&b[pos..]);
        while pos < b.len() {
            let end = find_byte(&b[pos..], b'\n').map_or(b.len(), |n| pos + n);
            let mut span = SourceSpan {
                offset: pos,
                length: end - pos,
                terminator_length: u8::from(end < b.len()),
            };
            if span.terminator_length == 1 && span.length > 0 && b[end - 1] == b'\r' {
                span.length -= 1;
                span.terminator_length = 2;
            }
            self.spans.push(span);
            pos = if end < b.len() { end + 1 } else { end };
        }
        while self.next < self.spans.len() {
            let span = self.spans[self.next];
            self.next += 1;
            self.line(&b, span, all_utf8);
        }
        self.resolve_extra();
        self.finish()
    }

    fn finish(self) -> AssDocument {
        AssDocument {
            source: self.source,
            encoding: self.encoding,
            sections: self.sections,
            extradata: self.extradata,
        }
    }

    fn current(&mut self) -> &mut AssSection {
        if self.sections.is_empty() {
            self.sections.push(AssSection::default());
        }
        self.sections.last_mut().expect("a section was just added")
    }

    fn new_line_id(&mut self) -> u64 {
        let id = self.next_line_id;
        self.next_line_id += 1;
        id
    }

    fn resolve_extra(&mut self) {
        if !self.has_extradata_refs {
            return;
        }
        let by_id = extradata_by_id(&self.extradata);
        for section in &mut self.sections {
            for record in &mut section.records {
                if let AssRecord::Line(line) = record
                    && !line.extradata_ids.is_empty()
                {
                    line.extra = resolve_extradata(&by_id, &line.extradata_ids);
                }
            }
        }
        let lines = self
            .sections
            .iter_mut()
            .flat_map(|s| s.records.iter_mut())
            .filter_map(|record| match record {
                AssRecord::Line(line) if !line.extradata_ids.is_empty() => Some(line.as_mut()),
                _ => None,
            });
        link_generated_lines(lines);
    }

    fn script_info(&self, key: &[u8]) -> Option<&[u8]> {
        self.sections
            .iter()
            .filter(|section| section.kind == SectionKind::ScriptInfo)
            .flat_map(|section| section.records.iter())
            .filter_map(|record| match record {
                AssRecord::Property(p) if p.key == key => Some(p.value.as_slice()),
                _ => None,
            })
            .next_back()
    }

    fn line(&mut self, source: &[u8], span: SourceSpan, all_utf8: bool) {
        let raw = &source[span.offset..span.end()];
        if !all_utf8 && !valid_utf8(raw) {
            self.current().records.push(AssRecord::Opaque(OpaqueRecord {
                span,
                inserted: None,
            }));
            return;
        }
        let view = trim_left(raw);
        if view.first() == Some(&b'[') {
            self.header(trim_right(view), span);
            return;
        }
        let kind = self.current().kind;
        if (view.starts_with(b"Dial") || view.starts_with(b"Comm"))
            && kind != SectionKind::Fonts
            && kind != SectionKind::Graphics
        {
            self.event(source, view, span, all_utf8);
            return;
        }
        let record = match kind {
            SectionKind::ScriptInfo
                if view.first().is_some_and(|&c| c != b';') && !view.starts_with(b"Format") =>
            {
                find_byte(view, b':').map(|colon| property(view, colon, span))
            }
            SectionKind::Hikari if view.first().is_some_and(|&c| c != b';') => {
                find_byte(view, b'=').map(|equals| property(view, equals, span))
            }
            SectionKind::Styles | SectionKind::SsaStyles if view.starts_with(b"Format:") => {
                Some(AssRecord::Format(Box::new(FormatRecord {
                    fields: fields(&view[7..]),
                    span,
                })))
            }
            SectionKind::Styles | SectionKind::SsaStyles if view.starts_with(b"Style:") => {
                let parts = fields(&view[6..]);
                let name = parts
                    .first()
                    .map(|first| trim(first).to_vec())
                    .unwrap_or_default();
                Some(AssRecord::Style(Box::new(StyleRecord {
                    name,
                    fields: parts,
                    span,
                    inserted: false,
                    edited: false,
                })))
            }
            SectionKind::Events if view.starts_with(b"Format:") => {
                Some(AssRecord::Format(Box::new(FormatRecord {
                    fields: fields(&view[7..]),
                    span,
                })))
            }
            SectionKind::AegisubExtradata => {
                if let Some(entry) = parse_extradata_line(view) {
                    self.extradata.push(entry);
                }
                None
            }
            _ => None,
        };
        let record = record.unwrap_or(AssRecord::Opaque(OpaqueRecord {
            span,
            inserted: None,
        }));
        self.current().records.push(record);
    }

    fn header(&mut self, text: &[u8], span: SourceSpan) {
        let kind = header_kind(text);
        if kind == SectionKind::Events {
            let yes = self.script_info(b"TLMode") == Some(b"Yes");
            self.tl_style = self
                .script_info(b"TLMode Style")
                .filter(|style| yes && !style.is_empty())
                .map(<[u8]>::to_vec);
        }
        self.sections.push(AssSection {
            kind,
            header: text.to_vec(),
            header_span: Some(span),
            records: Vec::new(),
        });
    }

    fn event(&mut self, source: &[u8], view: &[u8], span: SourceSpan, all_utf8: bool) {
        let mut line = self.parse_event(view, span);
        if self.tl_style.as_deref() == Some(line.style.as_slice())
            && self.pair(source, &mut line, view, all_utf8)
        {
            return;
        }
        line.id = self.new_line_id();
        self.current().records.push(AssRecord::Line(Box::new(line)));
    }

    fn parse_event(&mut self, view: &[u8], span: SourceSpan) -> AssEvent {
        let mut line = AssEvent {
            span,
            ..AssEvent::default()
        };
        let Some((parts, rest)) = split_event_prefix(view) else {
            line.unparsed = true;
            line.style = b"Default".to_vec();
            line.text = trim_right(view)
                .iter()
                .copied()
                .filter(|&c| c != b'\r')
                .collect();
            return line;
        };
        if !(view.starts_with(b"Dialogue") || view.starts_with(b"Comment")) {
            line.unparsed = true;
            line.style = b"Default".to_vec();
            line.text = trim_right(view)
                .iter()
                .copied()
                .filter(|&c| c != b'\r')
                .collect();
            return line;
        }
        let first = parts[0];
        line.comment = !first.starts_with(b"Dialogue");
        let layer: &[u8] = if find_byte(first, b'=').is_none()
            || crate::ass::text::find(first, b"arked=").is_none()
        {
            find_byte(first, b' ').map_or(&[], |space| &first[space + 1..])
        } else {
            let equals = memchr::memrchr(b'=', first).expect("\"arked=\" holds an '='");
            &first[equals + 1..]
        };
        line.layer = atoi(layer);
        line.start = DocumentTime::from_microseconds(parse_ass_time(parts[1]).0 * 1000);
        line.end = DocumentTime::from_microseconds(parse_ass_time(parts[2]).0 * 1000);
        line.style = parts[3].to_vec();
        line.actor = actor_markers(parts[4], &mut line);
        line.margin_left = atoi(parts[5]);
        line.margin_right = atoi(parts[6]);
        line.margin_vertical = atoi(parts[7]);
        line.effect = trim(parts[8]).to_vec();
        let mut text = rest;
        if let Some((ids, length)) = extradata_prefix(text) {
            self.has_extradata_refs = true;
            line.extradata_ids = ids;
            text = &text[length..];
        }
        line.text = trim(text).to_vec();
        line
    }

    fn pair(
        &mut self,
        source: &[u8],
        original: &mut AssEvent,
        original_view: &[u8],
        all_utf8: bool,
    ) -> bool {
        let mut j = self.next;
        while j < self.spans.len()
            && self.spans[j].length == 0
            && self.spans[j].terminator_length != 2
        {
            j += 1;
        }
        let candidate = self
            .spans
            .get(j)
            .copied()
            .filter(|ps| all_utf8 || valid_utf8(&source[ps.offset..ps.end()]));
        let mut merged = match candidate {
            Some(ps) => {
                let raw = &source[ps.offset..ps.end()];
                let count = |c: u8| raw.iter().filter(|&&x| x == c).count();
                let braces = raw.starts_with(b"{")
                    && raw.ends_with(b"}")
                    && count(b'{') == 1
                    && count(b'}') == 1;
                if raw.starts_with(b";") || braces {
                    return false;
                }
                let mut merged = self.parse_event(raw, ps);
                merged.span = SourceSpan {
                    offset: original.span.offset,
                    length: ps.end() - original.span.offset,
                    terminator_length: ps.terminator_length,
                };
                self.next = j + 1;
                merged
            }
            None => AssEvent {
                unparsed: true,
                style: b"Default".to_vec(),
                span: original.span,
                ..AssEvent::default()
            },
        };
        merged.id = self.new_line_id();
        merged.original_span = Some(original.span);
        merged.translation = std::mem::take(&mut merged.text);
        merged.text = std::mem::take(&mut original.text);
        if merged.extradata_ids.is_empty() && !original.extradata_ids.is_empty() {
            merged.extradata_ids = std::mem::take(&mut original.extradata_ids);
        }
        merged.unconfirmed = split_event_prefix(original_view)
            .is_some_and(|(parts, _)| is_unconfirmed_effect(parts[8]));
        self.current()
            .records
            .push(AssRecord::Line(Box::new(merged)));
        true
    }
}

fn property(view: &[u8], separator: usize, span: SourceSpan) -> AssRecord {
    AssRecord::Property(Box::new(PropertyRecord {
        key: trim(&view[..separator]).to_vec(),
        value: trim(&view[separator + 1..]).to_vec(),
        span,
        edited: false,
        inserted: false,
    }))
}
