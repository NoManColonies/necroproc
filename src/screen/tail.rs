//! THE RESIZE TAIL — the flood's end's two halves (the resize
//! banner's law, `ProcessMetadata::resize_screen`): the row that is
//! the overwrite target, and the grammar a row must speak in full to
//! take the overwrite.

/// THE TAIL ROW: the visible grid's last non-blank row, walked
/// bottom-up — the overwrite target, as its index among the visible
/// rows. `None` when every row is blank (a fresh grid has nothing to
/// overwrite). Trailing blanks never reach the rows (the text is each
/// row right-trimmed), so the grammar's anchored close holds.
pub(super) fn tail_row(lines: &[String]) -> Option<usize> {
    lines.iter().rposition(|line| !line.is_empty())
}

/// THE RESIZE TAIL'S GRAMMAR — the full daemon-signed shape, tested
/// against a grid row's bare symbols (the dim wraps are consumed on
/// the way in; the cells never see them): `─── <iso> · [<preset>] ·
/// resized to R×C ───`, split into three segments on the ` · `
/// separator and anchored both ends. The stamp ends in Z or a signed
/// hour and minute offset; the preset is any bracketed body (it
/// varies with the selection); the geometry ASCII digits around the
/// multiplication sign U+00D7 — never ASCII `x`. The sibling banners
/// share the frame but not the token — `pre-spawn #…`, `… ok (exit
/// …)`, `degraded`, `recovered`, the death lines all reject, as does
/// any trailing text past the closing bars. Only the full
/// daemon-signed shape matches, per the spec's own law.
pub(crate) fn is_resize_banner_tail(text: &str) -> bool {
    let mut segments = text.splitn(3, " · ");
    let Some(iso) = segments.next().and_then(|head| head.strip_prefix("─── ")) else {
        return false;
    };
    let Some(preset) = segments.next().and_then(|p| p.strip_prefix('[')) else {
        return false;
    };
    let Some(preset) = preset.strip_suffix(']') else {
        return false;
    };
    let Some(geometry) = segments
        .next()
        .and_then(|tail| tail.strip_suffix(" ───"))
        .and_then(|tail| tail.strip_prefix("resized to "))
    else {
        return false;
    };
    let Some((rows, cols)) = geometry.split_once('×') else {
        return false;
    };
    is_banner_stamp(iso)
        && !preset.is_empty()
        && !rows.is_empty()
        && !cols.is_empty()
        && rows.bytes().all(|byte| byte.is_ascii_digit())
        && cols.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn is_banner_stamp(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(
        bytes.get(19..),
        Some(b"Z" | [b'+' | b'-', _, _, b':', _, _])
    ) && bytes.iter().enumerate().all(|(slot, &byte)| match slot {
        4 | 7 => byte == b'-',
        10 => byte == b'T',
        13 | 16 => byte == b':',
        19 | 22 => true,
        _ => byte.is_ascii_digit(),
    })
}
