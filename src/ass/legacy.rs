use crate::ass::AssEvent;
use crate::ass::text::{find_byte, is_space, remove_all, sub_slice_inclusive, trim, trim_right};
use crate::types::{GroupMarker, LineVisibility};

/// C `strtol` on a 64-bit long, then truncated to `int`.
pub fn atoi(text: &[u8]) -> i64 {
    if text.len() == 1 && text[0].is_ascii_digit() {
        return i64::from(text[0] - b'0');
    }
    let mut i = 0;
    while i < text.len() && is_space(text[i]) {
        i += 1;
    }
    let mut negative = false;
    if i < text.len() && (text[i] == b'+' || text[i] == b'-') {
        negative = text[i] == b'-';
        i += 1;
    }
    let limit = i64::MAX as u64;
    const SAFE_MUL_LIMIT: u64 = (i64::MAX as u64 - 9) / 10;
    let mut magnitude: u64 = 0;
    let mut saturated = false;
    while i < text.len() && text[i].is_ascii_digit() {
        let digit = u64::from(text[i] - b'0');
        if magnitude <= SAFE_MUL_LIMIT {
            magnitude = magnitude * 10 + digit;
        } else if magnitude > (limit + u64::from(negative) - digit) / 10 {
            saturated = true;
        } else {
            magnitude = magnitude * 10 + digit;
        }
        i += 1;
    }
    let as_long = if saturated {
        if negative { i64::MIN } else { i64::MAX }
    } else if negative {
        if magnitude == limit + 1 {
            i64::MIN
        } else {
            -(magnitude as i64)
        }
    } else {
        magnitude as i64
    };
    i64::from(as_long as i32)
}

/// Positional fields around the first `:` for an ASS timestamp.
pub fn ass_time_milliseconds(lexeme: &[u8]) -> i64 {
    let raw = trim_right(lexeme);
    if raw.is_empty() {
        return 0;
    }
    let colon = find_byte(raw, b':').unwrap_or(usize::MAX);
    let at = |from: usize, to: usize| atoi(sub_slice_inclusive(raw, from, to));
    let hours = at(0, colon.wrapping_sub(1));
    let minutes = at(colon.wrapping_add(1), colon.wrapping_add(2));
    let seconds = at(colon.wrapping_add(4), colon.wrapping_add(5));
    let centis = at(colon.wrapping_add(7), colon.wrapping_add(8));
    hours * 3_600_000 + minutes * 60_000 + seconds * 1_000 + centis * 10
}

/// Parses an ASS timestamp in one pass, returning `(milliseconds, is_canonical)`.
pub fn parse_ass_time(lexeme: &[u8]) -> (i64, bool) {
    let t = trim(lexeme);
    if let Some(colon) = find_byte(t, b':')
        && colon > 0
        && t.len() == colon + 9
        && t[colon + 3] == b':'
        && t[colon + 6] == b'.'
        && t[..colon].iter().all(u8::is_ascii_digit)
        && t[colon + 1].is_ascii_digit()
        && t[colon + 2].is_ascii_digit()
        && t[colon + 4].is_ascii_digit()
        && t[colon + 5].is_ascii_digit()
        && t[colon + 7].is_ascii_digit()
        && t[colon + 8].is_ascii_digit()
    {
        if colon <= 9 {
            let mut hours = 0i64;
            for &b in &t[..colon] {
                hours = hours * 10 + i64::from(b - b'0');
            }
            let minutes = i64::from(t[colon + 1] - b'0') * 10 + i64::from(t[colon + 2] - b'0');
            let seconds = i64::from(t[colon + 4] - b'0') * 10 + i64::from(t[colon + 5] - b'0');
            let centis = i64::from(t[colon + 7] - b'0') * 10 + i64::from(t[colon + 8] - b'0');
            return (
                hours * 3_600_000 + minutes * 60_000 + seconds * 1_000 + centis * 10,
                true,
            );
        }
        return (ass_time_milliseconds(lexeme), true);
    }
    (ass_time_milliseconds(lexeme), false)
}

fn take_marker(rest: &mut &[u8], marker: &[u8]) -> bool {
    match rest.strip_prefix(marker) {
        Some(after) => {
            *rest = after;
            true
        }
        None => false,
    }
}

fn take_stacked_groups(actor: &mut Vec<u8>, line: &mut AssEvent) -> bool {
    let mut rest: &[u8] = actor;
    let mut memberships = Vec::new();
    loop {
        if take_marker(&mut rest, b"[tree_opened]") {
            memberships.push(GroupMarker::Opened);
        } else if take_marker(&mut rest, b"[tree_closed]") {
            memberships.push(GroupMarker::Closed);
        } else {
            break;
        }
    }
    let description = take_marker(&mut rest, b"[tree_description]");
    if memberships.len() + usize::from(description) < 2 {
        return false;
    }
    let taken = actor.len() - rest.len();
    actor.drain(..taken);
    if description {
        line.group = GroupMarker::Description;
        line.outer_groups = memberships;
    } else if let Some(innermost) = memberships.pop() {
        line.group = innermost;
        line.outer_groups = memberships;
    }
    if line.group == GroupMarker::Closed || line.outer_groups.contains(&GroupMarker::Closed) {
        line.visibility = LineVisibility::Hidden;
    }
    true
}

pub(crate) fn actor_markers(field: &[u8], line: &mut AssEvent) -> Vec<u8> {
    if field.first() != Some(&b'[') {
        return trim(field).to_vec();
    }
    let mut actor = field.to_vec();
    if take_stacked_groups(&mut actor, line) {
        if actor.first() == Some(&b'[') && remove_all(&mut actor, b"[bookmark]") {
            line.bookmark = true;
        }
    } else if actor.first() == Some(&b'[') {
        if remove_all(&mut actor, b"[bookmark]") {
            line.bookmark = true;
        } else if remove_all(&mut actor, b"[hidden]") {
            line.visibility = LineVisibility::Hidden;
        } else if remove_all(&mut actor, b"[visible]") {
            line.visibility = LineVisibility::VisibleBlock;
        } else if remove_all(&mut actor, b"[tree_closed]") {
            line.group = GroupMarker::Closed;
            line.visibility = LineVisibility::Hidden;
        } else if remove_all(&mut actor, b"[tree_opened]") {
            line.group = GroupMarker::Opened;
        } else if remove_all(&mut actor, b"[tree_description]") {
            line.group = GroupMarker::Description;
        }
    }
    trim(&actor).to_vec()
}
