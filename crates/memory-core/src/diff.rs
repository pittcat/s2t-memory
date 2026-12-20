use crate::model::{ByteRange, CoreError, RawChange, MAX_SIDE_BYTES, MAX_SIDE_GRAPHEMES};
use similar::{capture_diff_slices, Algorithm, DiffOp};
use unicode_segmentation::UnicodeSegmentation;

/// Grapheme segmentation with a parallel UTF-8 byte offset table.
///
/// `offsets` always has `graphemes.len() + 1` entries; the final entry is
/// `text.len()`. An empty string has no graphemes and `offsets == [0]`.
#[derive(Debug, Clone)]
pub struct GraphemeTable<'a> {
    pub text: &'a str,
    pub graphemes: Vec<&'a str>,
    pub offsets: Vec<usize>,
}

impl<'a> GraphemeTable<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut graphemes = Vec::new();
        let mut offsets = Vec::new();
        for (byte_offset, grapheme) in text.grapheme_indices(true) {
            offsets.push(byte_offset);
            graphemes.push(grapheme);
        }
        offsets.push(text.len());
        Self {
            text,
            graphemes,
            offsets,
        }
    }

    pub fn len(&self) -> usize {
        self.graphemes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.graphemes.is_empty()
    }

    /// Convert a grapheme index range to a UTF-8 byte range.
    pub fn byte_range(&self, start: usize, end: usize) -> Result<ByteRange, CoreError> {
        if start > end || end >= self.offsets.len() {
            return Err(CoreError::InvalidRange);
        }
        let range = ByteRange::new(self.offsets[start], self.offsets[end]);
        if range.end > self.text.len() {
            return Err(CoreError::InvalidRange);
        }
        if !self.text.is_char_boundary(range.start) || !self.text.is_char_boundary(range.end) {
            return Err(CoreError::InvalidRange);
        }
        Ok(range)
    }
}

/// Validate side limits without truncating.
pub fn validate_side(text: &str, side: &'static str) -> Result<(), CoreError> {
    if text.len() > MAX_SIDE_BYTES {
        return Err(CoreError::InputTooLarge { side });
    }
    if text.graphemes(true).take(MAX_SIDE_GRAPHEMES + 1).count() > MAX_SIDE_GRAPHEMES {
        return Err(CoreError::InputTooLarge { side });
    }
    Ok(())
}

fn validate_slice(text: &str, range: ByteRange) -> Result<&str, CoreError> {
    if range.start > range.end || range.end > text.len() {
        return Err(CoreError::InvalidRange);
    }
    if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
        return Err(CoreError::InvalidRange);
    }
    text.get(range.as_range()).ok_or(CoreError::InvalidRange)
}

/// Compute raw textual changes using Myers' algorithm over grapheme slices.
pub fn diff_raw(before: &str, after: &str) -> Result<Vec<RawChange>, CoreError> {
    let old = GraphemeTable::new(before);
    let new = GraphemeTable::new(after);
    let ops = capture_diff_slices(Algorithm::Myers, &old.graphemes, &new.graphemes);
    raw_from_ops(&old, &new, &ops)
}

/// Same as [`diff_raw`] but selectable algorithm (used by baseline comparison).
pub fn diff_raw_with(
    before: &str,
    after: &str,
    algorithm: Algorithm,
) -> Result<Vec<RawChange>, CoreError> {
    let old = GraphemeTable::new(before);
    let new = GraphemeTable::new(after);
    let ops = capture_diff_slices(algorithm, &old.graphemes, &new.graphemes);
    raw_from_ops(&old, &new, &ops)
}

fn raw_from_ops(
    old: &GraphemeTable<'_>,
    new: &GraphemeTable<'_>,
    ops: &[DiffOp],
) -> Result<Vec<RawChange>, CoreError> {
    let mut changes = Vec::new();
    let mut pending_old: Option<ByteRange> = None;
    let mut pending_new: Option<ByteRange> = None;
    let mut old_byte_cursor = 0usize;
    let mut new_byte_cursor = 0usize;

    let flush = |changes: &mut Vec<RawChange>,
                 pending_old: &mut Option<ByteRange>,
                 pending_new: &mut Option<ByteRange>,
                 old_cursor: usize,
                 new_cursor: usize|
     -> Result<(), CoreError> {
        let old_range = pending_old.take();
        let new_range = pending_new.take();
        if old_range.is_none() && new_range.is_none() {
            return Ok(());
        }
        let before_bytes = old_range.unwrap_or(ByteRange::new(old_cursor, old_cursor));
        let after_bytes = new_range.unwrap_or(ByteRange::new(new_cursor, new_cursor));
        let from = validate_slice(old.text, before_bytes)?.to_string();
        let to = validate_slice(new.text, after_bytes)?.to_string();
        changes.push(RawChange {
            before_bytes,
            after_bytes,
            from,
            to,
        });
        Ok(())
    };

    for op in ops {
        match op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                flush(
                    &mut changes,
                    &mut pending_old,
                    &mut pending_new,
                    old_byte_cursor,
                    new_byte_cursor,
                )?;
                old_byte_cursor = old.offsets[old_index + len];
                new_byte_cursor = new.offsets[new_index + len];
            }
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => {
                let range = old.byte_range(*old_index, old_index + old_len)?;
                pending_old = Some(merge_pending(pending_old, range)?);
                new_byte_cursor = new.offsets[*new_index];
                old_byte_cursor = range.end;
            }
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => {
                let range = new.byte_range(*new_index, new_index + new_len)?;
                pending_new = Some(merge_pending(pending_new, range)?);
                old_byte_cursor = old.offsets[*old_index];
                new_byte_cursor = range.end;
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                let old_range = old.byte_range(*old_index, old_index + old_len)?;
                let new_range = new.byte_range(*new_index, new_index + new_len)?;
                pending_old = Some(merge_pending(pending_old, old_range)?);
                pending_new = Some(merge_pending(pending_new, new_range)?);
                old_byte_cursor = old_range.end;
                new_byte_cursor = new_range.end;
            }
        }
    }
    flush(
        &mut changes,
        &mut pending_old,
        &mut pending_new,
        old_byte_cursor,
        new_byte_cursor,
    )?;
    validate_changes(old.text, new.text, &changes)?;
    Ok(changes)
}

fn merge_pending(pending: Option<ByteRange>, next: ByteRange) -> Result<ByteRange, CoreError> {
    match pending {
        None => Ok(next),
        Some(prev) => {
            if next.start != prev.end {
                return Err(CoreError::InvalidRange);
            }
            Ok(ByteRange::new(prev.start, next.end))
        }
    }
}

/// Structural validation: monotonic, non-overlapping, in-bounds, matching text.
pub fn validate_changes(before: &str, after: &str, changes: &[RawChange]) -> Result<(), CoreError> {
    let mut prev_before_end = 0usize;
    let mut prev_after_end = 0usize;
    for change in changes {
        let b = change.before_bytes;
        let a = change.after_bytes;
        if b.start < prev_before_end || a.start < prev_after_end {
            return Err(CoreError::InvalidRange);
        }
        if b.end > before.len() || a.end > after.len() {
            return Err(CoreError::InvalidRange);
        }
        if !before.is_char_boundary(b.start)
            || !before.is_char_boundary(b.end)
            || !after.is_char_boundary(a.start)
            || !after.is_char_boundary(a.end)
        {
            return Err(CoreError::InvalidRange);
        }
        let from = before.get(b.as_range()).ok_or(CoreError::InvalidRange)?;
        let to = after.get(a.as_range()).ok_or(CoreError::InvalidRange)?;
        if from != change.from || to != change.to {
            return Err(CoreError::ChangeTextMismatch);
        }
        prev_before_end = b.end;
        prev_after_end = a.end;
    }
    Ok(())
}

/// Rebuild `after` from `before` using raw changes.
pub fn reconstruct_after(before: &str, changes: &[RawChange]) -> Result<String, CoreError> {
    let mut out = String::with_capacity(before.len());
    let mut cursor = 0usize;
    for change in changes {
        let range = change.before_bytes;
        if range.start < cursor || range.end > before.len() {
            return Err(CoreError::InvalidRange);
        }
        if !before.is_char_boundary(range.start) || !before.is_char_boundary(range.end) {
            return Err(CoreError::InvalidRange);
        }
        let unchanged = before
            .get(cursor..range.start)
            .ok_or(CoreError::InvalidRange)?;
        out.push_str(unchanged);
        if before.get(range.as_range()) != Some(change.from.as_str()) {
            return Err(CoreError::ChangeTextMismatch);
        }
        out.push_str(&change.to);
        cursor = range.end;
    }
    out.push_str(before.get(cursor..).ok_or(CoreError::InvalidRange)?);
    Ok(out)
}

/// Rebuild `before` from `after` using raw changes.
pub fn reconstruct_before(after: &str, changes: &[RawChange]) -> Result<String, CoreError> {
    let mut out = String::with_capacity(after.len());
    let mut cursor = 0usize;
    for change in changes {
        let range = change.after_bytes;
        if range.start < cursor || range.end > after.len() {
            return Err(CoreError::InvalidRange);
        }
        if !after.is_char_boundary(range.start) || !after.is_char_boundary(range.end) {
            return Err(CoreError::InvalidRange);
        }
        let unchanged = after
            .get(cursor..range.start)
            .ok_or(CoreError::InvalidRange)?;
        out.push_str(unchanged);
        if after.get(range.as_range()) != Some(change.to.as_str()) {
            return Err(CoreError::ChangeTextMismatch);
        }
        out.push_str(&change.from);
        cursor = range.end;
    }
    out.push_str(after.get(cursor..).ok_or(CoreError::InvalidRange)?);
    Ok(out)
}

/// Verify both directions of reconstruction. Any mismatch rejects the batch.
pub fn verify_reconstruction(
    before: &str,
    after: &str,
    changes: &[RawChange],
) -> Result<(), CoreError> {
    validate_changes(before, after, changes)?;
    let rebuilt_after = reconstruct_after(before, changes)?;
    if rebuilt_after != after {
        return Err(CoreError::ReconstructionMismatch);
    }
    let rebuilt_before = reconstruct_before(after, changes)?;
    if rebuilt_before != before {
        return Err(CoreError::ReconstructionMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_bytes_for_niuweimu() {
        let before = "用牛维姆。";
        let after = "用Neovim。";
        let changes = diff_raw(before, after).unwrap();
        assert_eq!(changes.len(), 1);
        let change = &changes[0];
        assert_eq!(change.before_bytes, ByteRange::new(3, 12));
        assert_eq!(change.after_bytes, ByteRange::new(3, 9));
        assert_eq!(change.from, "牛维姆");
        assert_eq!(change.to, "Neovim");
        verify_reconstruction(before, after, &changes).unwrap();
    }

    #[test]
    fn empty_strings_and_emoji_roundtrip() {
        let cases = [
            ("", ""),
            ("", "abc"),
            ("abc", ""),
            ("👩🏽‍💻组合", "👩🏽‍💻"),
            ("a\r\nb", "a\nb"),
            ("牛维姆", "Neovim"),
        ];
        for (before, after) in cases {
            let changes = diff_raw(before, after).unwrap();
            verify_reconstruction(before, after, &changes).unwrap();
        }
    }

    #[test]
    fn grapheme_table_offsets() {
        let table = GraphemeTable::new("用👩🏽‍💻a");
        assert_eq!(table.len(), 3);
        assert_eq!(table.offsets[0], 0);
        assert_eq!(table.offsets[1], 3);
        assert_eq!(table.offsets[2], 3 + "👩🏽‍💻".len());
        assert_eq!(*table.offsets.last().unwrap(), "用👩🏽‍💻a".len());
        let empty = GraphemeTable::new("");
        assert_eq!(empty.offsets, vec![0]);
    }
}
