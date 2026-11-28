//! Overlay typed edits without discarding properties the REST editor does not model.

use std::collections::HashMap;

/// A folded property includes all its physical continuation lines.
fn blocks(mut card: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if card.is_empty() {
            return None;
        }
        let line_len = |s: &str| s.find('\n').map_or(s.len(), |i| i + 1);
        let mut end = line_len(card);
        while matches!(card.as_bytes().get(end), Some(b' ' | b'\t')) {
            end += line_len(&card[end..]);
        }
        let (block, rest) = card.split_at(end);
        card = rest;
        Some(block)
    })
}

fn name(block: &str) -> Option<String> {
    let head = block.lines().next()?.split_once(':')?.0;
    let property = head.split(';').next()?.rsplit('.').next()?;
    (!property.is_empty()).then(|| property.to_ascii_uppercase())
}

fn by_name(card: &str) -> HashMap<String, Vec<&str>> {
    let mut properties: HashMap<String, Vec<&str>> = HashMap::new();
    for block in blocks(card) {
        if let Some(name) = name(block) {
            properties.entry(name).or_default().push(block);
        }
    }
    properties
}

fn insert_before_end(card: &str, extra: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut output = String::with_capacity(card.len());
    for block in blocks(card) {
        if block.trim_end().eq_ignore_ascii_case("END:VCARD") {
            for property in extra {
                push_block(&mut output, property.as_ref());
            }
            output.push_str("END:VCARD\r\n");
            return output;
        }
        push_block(&mut output, block);
    }
    card.to_string()
}

fn push_block(out: &mut String, block: &str) {
    for line in block.lines() {
        out.push_str(line);
        out.push_str("\r\n");
    }
}

pub(crate) fn overlay_typed_edits(stored: &str, before: &str, after: &str) -> String {
    let mut lines = stored.trim().lines();
    if !lines
        .next()
        .is_some_and(|line| line.eq_ignore_ascii_case("BEGIN:VCARD"))
        || !lines
            .next_back()
            .is_some_and(|line| line.eq_ignore_ascii_case("END:VCARD"))
    {
        return after.to_string();
    }
    let old_props = by_name(before);
    let new_props = by_name(after);
    let changed = |name: &str| old_props.get(name) != new_props.get(name);
    let mut kept = String::with_capacity(stored.len());
    for block in blocks(stored) {
        if !name(block).is_some_and(|property| changed(&property)) {
            push_block(&mut kept, block);
        }
    }
    insert_before_end(
        &kept,
        blocks(after).filter(|block| name(block).is_some_and(|property| changed(&property))),
    )
}

/// Keep the normalised CardDAV projection for indexed fields, plus fields
/// that are represented only in the full stored vCard.
pub(crate) fn with_custom_properties(canonical: &str, stored: &str) -> String {
    if stored.is_empty() {
        return canonical.to_string();
    }
    let known = by_name(canonical);
    insert_before_end(
        canonical,
        blocks(stored)
            .filter(|block| name(block).is_some_and(|property| !known.contains_key(&property))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_a_name_preserves_folded_custom_fields_and_unedited_parameters() {
        // The old REST save regenerated the card from DTOs and dropped both
        // the custom field and the parameters of untouched email addresses.
        let stored = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Before\r\nitem1.EMAIL;TYPE=WORK,PREF:a@example.test\r\nX-CUSTOM:one\r\n two\r\nEND:VCARD\r\n";
        let before = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Before\r\nEMAIL;TYPE=WORK:a@example.test\r\nEND:VCARD\r\n";
        let after = before.replace("FN:Before", "FN:After");
        let updated = overlay_typed_edits(stored, before, &after);
        assert!(updated.contains("FN:After\r\n"));
        assert!(!updated.contains("FN:Before"));
        assert!(updated.contains("item1.EMAIL;TYPE=WORK,PREF:a@example.test\r\n"));
        assert!(updated.contains("X-CUSTOM:one\r\n two\r\n"));
        let dav = with_custom_properties(&after, &updated);
        assert!(dav.contains("X-CUSTOM:one\r\n two\r\n"));
        assert_eq!(dav.matches("EMAIL;").count(), 1);
    }
}
