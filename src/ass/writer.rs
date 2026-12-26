use crate::ass::extradata::{extradata_line, extradata_prefix_text, plan_extradata};
use crate::ass::reader::UNCONFIRMED_EFFECT;
use crate::ass::{AssDocument, AssEvent, AssRecord, AssSection};
use crate::types::{GroupMarker, LineVisibility, SectionKind, SourceSpan, TextEncoding};

/// `h:mm:ss.cc` from milliseconds, truncated to centiseconds.
pub fn ass_time_text(milliseconds: i64) -> String {
    let (csec, sec, min, hours) = (
        milliseconds / 10,
        milliseconds / 1000,
        milliseconds / 60_000,
        milliseconds / 3_600_000,
    );
    format!("{hours}:{:02}:{:02}.{:02}", min % 60, sec % 60, csec % 100)
}

fn group_marker_text(marker: GroupMarker) -> &'static [u8] {
    match marker {
        GroupMarker::Description => b"[tree_description]",
        GroupMarker::Opened => b"[tree_opened]",
        GroupMarker::Closed => b"[tree_closed]",
        GroupMarker::None => b"",
    }
}

fn push_u64(out: &mut Vec<u8>, mut value: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.extend_from_slice(&buf[i..]);
}

fn push_i64(out: &mut Vec<u8>, value: i64) {
    if value < 0 {
        out.push(b'-');
    }
    push_u64(out, value.unsigned_abs());
}

fn push_two_digits(out: &mut Vec<u8>, value: u8) {
    out.push(b'0' + value / 10);
    out.push(b'0' + value % 10);
}

fn push_ass_time(out: &mut Vec<u8>, milliseconds: i64) {
    if milliseconds < 0 {
        out.extend_from_slice(ass_time_text(milliseconds).as_bytes());
        return;
    }
    let ms = milliseconds as u64;
    let csec = (ms / 10) % 100;
    let sec = (ms / 1000) % 60;
    let min = (ms / 60_000) % 60;
    let hours = ms / 3_600_000;
    push_u64(out, hours);
    out.push(b':');
    push_two_digits(out, min as u8);
    out.push(b':');
    push_two_digits(out, sec as u8);
    out.push(b'.');
    push_two_digits(out, csec as u8);
}

/// Formats one ASS event line without its line terminator.
pub fn ass_event_text(event: &AssEvent, text_prefix: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(if event.comment {
        b"Comment: "
    } else {
        b"Dialogue: "
    });
    push_i64(out, event.layer);
    out.push(b',');
    push_ass_time(out, event.start.microseconds() / 1000);
    out.push(b',');
    push_ass_time(out, event.end.microseconds() / 1000);
    out.push(b',');
    out.extend_from_slice(&event.style);
    out.push(b',');
    if event.group == GroupMarker::None {
        match event.visibility {
            LineVisibility::Hidden => out.extend_from_slice(b"[hidden]"),
            LineVisibility::VisibleBlock => out.extend_from_slice(b"[visible]"),
            LineVisibility::Visible => {}
        }
    } else {
        for &marker in &event.outer_groups {
            out.extend_from_slice(group_marker_text(marker));
        }
        out.extend_from_slice(group_marker_text(event.group));
    }
    if event.bookmark {
        out.extend_from_slice(b"[bookmark]");
    }
    out.extend_from_slice(&event.actor);
    out.push(b',');
    push_i64(out, event.margin_left);
    out.push(b',');
    push_i64(out, event.margin_right);
    out.push(b',');
    push_i64(out, event.margin_vertical);
    out.push(b',');
    out.extend_from_slice(&event.effect);
    out.push(b',');
    out.extend_from_slice(text_prefix);
    out.extend_from_slice(&event.text);
}

fn record_span(record: &AssRecord) -> SourceSpan {
    match record {
        AssRecord::Line(line) => line.span,
        AssRecord::Style(r) => r.span,
        AssRecord::Property(r) => r.span,
        AssRecord::Format(r) => r.span,
        AssRecord::Opaque(r) => r.span,
    }
}

fn source_newline(source: &[u8]) -> &'static [u8] {
    match memchr::memchr(b'\n', source) {
        Some(i) if i > 0 && source[i - 1] == b'\r' => b"\r\n",
        _ => b"\n",
    }
}

fn ends_with_blank_line(out: &[u8]) -> bool {
    matches!(out, [.., b'\n', b'\n'] | [.., b'\n', b'\r', b'\n'])
}

struct Newlines {
    newline: &'static [u8],
    open_end: bool,
}

impl Newlines {
    fn see(&mut self, span: &SourceSpan) {
        match span.terminator_length {
            2 => self.newline = b"\r\n",
            1 => self.newline = b"\n",
            _ => {}
        }
        if span.full_len() > 0 {
            self.open_end = span.terminator_length == 0;
        }
    }
}

struct Writer<'a> {
    document: &'a AssDocument,
    out: Vec<u8>,
    pending_copy: Option<(usize, usize)>,
    newlines: Newlines,
}

impl Writer<'_> {
    fn flush_copy(&mut self) {
        if let Some((from, count)) = self.pending_copy.take() {
            self.out
                .extend_from_slice(&self.document.source[from..from + count]);
        }
    }

    fn append(&mut self, bytes: &[u8]) {
        self.flush_copy();
        self.out.extend_from_slice(bytes);
    }

    fn copy(&mut self, from: usize, count: usize) {
        if count == 0 {
            return;
        }
        if let Some((start, len)) = self.pending_copy
            && start + len == from
        {
            self.pending_copy = Some((start, len + count));
            return;
        }
        self.flush_copy();
        self.pending_copy = Some((from, count));
    }

    fn copy_terminator(&mut self, span: &SourceSpan) {
        self.copy(span.end(), usize::from(span.terminator_length));
    }

    fn wrap(&mut self, body: &[u8]) {
        let newline = self.newlines.newline;
        if self.newlines.open_end {
            self.append(newline);
            self.append(body);
        } else {
            self.append(body);
            self.append(newline);
        }
    }

    fn start_appended_section(&mut self) {
        self.flush_copy();
        if self.newlines.open_end {
            self.append(self.newlines.newline);
        }
        if !self.out.is_empty() && !ends_with_blank_line(&self.out) {
            self.append(self.newlines.newline);
        }
    }
}

struct Tl<'a> {
    mode: &'a [u8],
    style: &'a [u8],
}

impl Tl<'_> {
    fn pairs(&self) -> bool {
        !self.mode.is_empty() && self.mode != b"Translated"
    }
}

fn tl_original(event: &AssEvent, tl_style: &[u8]) -> AssEvent {
    let mut original = event.clone();
    original.style = tl_style.to_vec();
    if event.unconfirmed {
        original.effect = UNCONFIRMED_EFFECT.to_vec();
    }
    original
}

fn translated(event: &AssEvent) -> AssEvent {
    let mut out = event.clone();
    out.text = event.translation.clone();
    out
}

/// Encodes an [`AssDocument`] to UTF-8 ASS bytes.
pub fn encode_ass(document: &AssDocument) -> Vec<u8> {
    let tl = Tl {
        mode: document.script_info(b"TLMode").unwrap_or_default(),
        style: document.script_info(b"TLMode Style").unwrap_or_default(),
    };
    let mut w = Writer {
        document,
        out: Vec::with_capacity(document.source.len().max(256)),
        pending_copy: None,
        newlines: Newlines {
            newline: b"\n",
            open_end: false,
        },
    };
    if document.encoding == TextEncoding::Utf8WithBom {
        w.copy(0, 3);
    }
    let plan = plan_extradata(document);
    let event_text = |line_idx: usize, line: &AssEvent| {
        let prefix = plan
            .ids
            .get(&line_idx)
            .map(|ids| extradata_prefix_text(ids))
            .unwrap_or_default();
        let mut text = Vec::new();
        ass_event_text(line, &prefix, &mut text);
        text
    };
    let sections = &document.sections;
    let extradata_section = sections
        .iter()
        .rposition(|s| s.kind == SectionKind::AegisubExtradata);
    let last_entry = extradata_section.and_then(|i| {
        sections[i]
            .records
            .iter()
            .enumerate()
            .rfind(|(_, r)| record_span(r).length > 0)
            .map(|(r, _)| (i, r))
    });
    let before_embedded = sections
        .iter()
        .rposition(|s| s.kind != SectionKind::Fonts && s.kind != SectionKind::Graphics)
        .map_or(Some(0), |i| Some(i + 1))
        .filter(|i| *i < sections.len());

    let write_added_extradata = |w: &mut Writer<'_>| {
        for entry in &plan.added {
            w.wrap(&extradata_line(entry));
            w.newlines.open_end = false;
        }
    };
    let write_new_extradata_section = |w: &mut Writer<'_>| {
        if extradata_section.is_some() || plan.added.is_empty() {
            return;
        }
        w.start_appended_section();
        let header = [b"[Aegisub Extradata]".as_slice(), w.newlines.newline].concat();
        w.append(&header);
        w.newlines.open_end = false;
        write_added_extradata(w);
        if before_embedded.is_some() {
            w.append(w.newlines.newline);
        }
    };

    let mut line_idx = 0usize;
    for (section_index, section) in sections.iter().enumerate() {
        if Some(section_index) == before_embedded {
            write_new_extradata_section(&mut w);
        }
        let added = section.header_span.is_none() && !section.header.is_empty();
        write_header(&mut w, section, added);
        for (record_index, record) in section.records.iter().enumerate() {
            let current_line_idx = if matches!(record, AssRecord::Line(_)) {
                let idx = line_idx;
                line_idx += 1;
                idx
            } else {
                0
            };
            let wrote_full =
                write_record(&mut w, &tl, section, record, current_line_idx, &event_text);
            if wrote_full && Some((section_index, record_index)) == last_entry {
                write_added_extradata(&mut w);
            }
        }
        if Some(section_index) == extradata_section && last_entry.is_none() {
            write_added_extradata(&mut w);
        }
        let trailing = matches!(
            section.kind,
            SectionKind::Hikari | SectionKind::Fonts | SectionKind::Graphics
        );
        if added && (!trailing || section_index + 1 != sections.len()) {
            w.append(w.newlines.newline);
        }
    }
    if before_embedded.is_none() {
        write_new_extradata_section(&mut w);
    }
    w.flush_copy();
    w.out
}

fn write_header(w: &mut Writer<'_>, section: &AssSection, added: bool) {
    if let Some(header_span) = &section.header_span {
        w.copy(header_span.offset, header_span.full_len());
        w.newlines.see(header_span);
    } else if added
        && matches!(
            section.kind,
            SectionKind::Hikari | SectionKind::Unknown | SectionKind::Fonts | SectionKind::Graphics
        )
    {
        w.start_appended_section();
        w.append(&section.header);
        w.append(w.newlines.newline);
        w.newlines.open_end = false;
    } else if added {
        w.newlines.newline = source_newline(&w.document.source);
        w.wrap(&section.header);
        w.newlines.open_end = false;
    }
}

fn write_record(
    w: &mut Writer<'_>,
    tl: &Tl<'_>,
    section: &AssSection,
    record: &AssRecord,
    line_idx: usize,
    event_text: &impl Fn(usize, &AssEvent) -> Vec<u8>,
) -> bool {
    let span = record_span(record);
    let generated: Option<Vec<u8>> = match record {
        AssRecord::Property(p) if p.inserted || p.edited => {
            let separator: &[u8] = if section.kind == SectionKind::Hikari {
                b"="
            } else {
                b": "
            };
            Some([p.key.as_slice(), separator, &p.value].concat())
        }
        AssRecord::Style(s) if s.inserted || s.edited => {
            Some([b"Style: ".as_slice(), &s.fields.join(&b","[..])].concat())
        }
        AssRecord::Opaque(o) => o.inserted.as_deref().map(<[u8]>::to_vec),
        _ => None,
    };
    let inserted = match record {
        AssRecord::Property(p) => p.inserted,
        AssRecord::Style(s) => s.inserted,
        AssRecord::Opaque(o) => o.inserted.is_some(),
        _ => false,
    };
    if inserted {
        w.wrap(generated.as_deref().unwrap_or_default());
        w.newlines.open_end = false;
        return false;
    }
    if let AssRecord::Line(line) = record {
        let has_translation = !line.translation.is_empty();
        if line.inserted {
            if tl.pairs() && (has_translation || line.unconfirmed) {
                let mut original = Vec::new();
                ass_event_text(&tl_original(line, tl.style), &[], &mut original);
                w.wrap(&original);
                w.newlines.open_end = false;
                w.wrap(&event_text(line_idx, &translated(line)));
            } else {
                let single = if !tl.mode.is_empty() && has_translation {
                    translated(line)
                } else {
                    line.as_ref().clone()
                };
                w.wrap(&event_text(line_idx, &single));
            }
            w.newlines.open_end = false;
            return false;
        }
        w.newlines.see(&span);
        if line.edited {
            if (line.original_span.is_some() || has_translation) && !tl.mode.is_empty() {
                if tl.pairs() && (has_translation || line.unconfirmed) {
                    let mut original = Vec::new();
                    ass_event_text(&tl_original(line, tl.style), &[], &mut original);
                    w.append(&original);
                    match line.original_span {
                        Some(original_span) => w.copy_terminator(&original_span),
                        None => w.append(if span.terminator_length == 1 {
                            b"\n"
                        } else {
                            b"\r\n"
                        }),
                    }
                    w.append(&event_text(line_idx, &translated(line)));
                } else {
                    let single = if has_translation {
                        translated(line)
                    } else {
                        line.as_ref().clone()
                    };
                    w.append(&event_text(line_idx, &single));
                }
            } else {
                w.append(&event_text(line_idx, line));
            }
            w.copy_terminator(&span);
            return true;
        }
        w.copy(span.offset, span.full_len());
        return true;
    }
    w.newlines.see(&span);
    if let Some(generated) = generated {
        w.append(&generated);
        w.copy_terminator(&span);
        return false;
    }
    w.copy(span.offset, span.full_len());
    true
}
