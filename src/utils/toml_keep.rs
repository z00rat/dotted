//! Rewrites TOML without losing the user's comments.
use std::collections::HashMap;
use toml_edit::{Array, DocumentMut, Item, RawString, Table, Value};

/// `rendered`, with the comments of `existing` attached to the same keys and values.
/// Returns `rendered` unchanged when either side does not parse.
pub(crate) fn carry_comments(existing: &str, rendered: &str) -> String {
    let (Ok(old), Ok(mut new)) = (
        existing.parse::<DocumentMut>(),
        rendered.parse::<DocumentMut>(),
    ) else {
        return rendered.to_string();
    };
    let header = header(existing);
    carry_table(old.as_table(), new.as_table_mut());
    let trailing = text(Some(old.trailing()));
    if trailing.contains('#') {
        new.set_trailing(trailing);
    }
    let out = new.to_string();
    if header.is_empty() {
        return out;
    }
    // Drop the copy that travelled with the first table, then put it back on top.
    let body = out.replacen(&header, "", 1);
    format!("{header}{}", body.trim_start_matches('\n'))
}

/// The leading comment block, when a blank line sets it apart from what follows.
fn header(existing: &str) -> String {
    let mut header = String::new();
    for line in existing.lines() {
        if line.trim().is_empty() {
            return if header.is_empty() {
                header
            } else {
                header + "\n"
            };
        }
        if !line.trim_start().starts_with('#') {
            break;
        }
        header.push_str(line);
        header.push('\n');
    }
    String::new()
}

fn text(raw: Option<&RawString>) -> String {
    raw.and_then(RawString::as_str)
        .unwrap_or_default()
        .to_string()
}

fn comments(raw: &str) -> impl Iterator<Item = &str> {
    raw.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('#'))
}

fn carry_table(old: &Table, new: &mut Table) {
    let prefix = text(old.decor().prefix());
    if prefix.contains('#') {
        new.decor_mut().set_prefix(prefix);
    }
    let suffix = text(old.decor().suffix());
    if suffix.contains('#') {
        new.decor_mut().set_suffix(suffix);
    }
    for (mut key, item) in new.iter_mut() {
        let Some((old_key, old_item)) = old.get_key_value(key.get()) else {
            continue;
        };
        let above = text(old_key.leaf_decor().prefix());
        if above.contains('#') {
            key.leaf_decor_mut().set_prefix(above);
        }
        carry_item(old_item, item);
    }
}

fn carry_item(old: &Item, new: &mut Item) {
    match (old, new) {
        (Item::Table(old), Item::Table(new)) => carry_table(old, new),
        (Item::ArrayOfTables(old), Item::ArrayOfTables(new)) => {
            for table in new.iter_mut() {
                let name = table.get("name").and_then(Item::as_str);
                if let Some(previous) = old
                    .iter()
                    .find(|item| item.get("name").and_then(Item::as_str) == name)
                {
                    carry_table(previous, table);
                }
            }
        }
        (Item::Value(old), Item::Value(new)) => {
            let suffix = text(old.decor().suffix());
            if suffix.contains('#') {
                new.decor_mut().set_suffix(suffix);
            }
            if let (Value::Array(old), Value::Array(new)) = (old, new) {
                carry_array(old, new);
            }
        }
        _ => {}
    }
}

fn bare(value: &Value) -> String {
    let mut value = value.clone();
    value.decor_mut().clear();
    value.to_string()
}

/// Comments follow their value, even when the array is re-sorted.
fn carry_array(old: &Array, new: &mut Array) {
    let mut notes: HashMap<String, Vec<String>> = HashMap::new();
    let mut previous: Option<String> = None;
    for value in old {
        let prefix = text(value.decor().prefix());
        let mut lines = prefix.split('\n');
        // A comment on the same line as the previous comma belongs to the previous value.
        if let (Some(first), Some(previous)) = (lines.next(), &previous) {
            notes
                .entry(previous.clone())
                .or_default()
                .extend(comments(first).map(str::to_string));
        }
        let rest = if previous.is_some() {
            lines.collect::<Vec<_>>().join("\n")
        } else {
            prefix.clone()
        };
        let key = bare(value);
        let entry = notes.entry(key.clone()).or_default();
        entry.extend(comments(&rest).map(str::to_string));
        entry.extend(comments(&text(value.decor().suffix())).map(str::to_string));
        previous = Some(key);
    }
    let trailing = text(Some(old.trailing()));
    if let Some(previous) = previous {
        notes
            .entry(previous)
            .or_default()
            .extend(comments(&trailing).map(str::to_string));
    }
    if notes.values().all(Vec::is_empty) {
        return;
    }
    for value in new.iter_mut() {
        let mut prefix = String::from("\n");
        for note in notes.get(&bare(value)).into_iter().flatten() {
            prefix.push_str("    ");
            prefix.push_str(note);
            prefix.push('\n');
        }
        prefix.push_str("    ");
        value.decor_mut().set_prefix(prefix);
        value.decor_mut().set_suffix("");
    }
    new.set_trailing("\n");
    new.set_trailing_comma(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_header_stays_on_top() {
        let old = "# top\n\n[env]\nA = \"1\"\n\n[distro]\n";
        let new = "[distro]\n\n[env]\nA = \"1\"\n";
        let out = carry_comments(old, new);
        assert!(out.starts_with("# top\n\n[distro]"), "{out}");
        assert_eq!(out.matches("# top").count(), 1, "{out}");
    }

    #[test]
    fn comments_survive_rewriting_and_sorting() {
        let old = "# top\n[a] # header\n# about x\nx = 1 # inline\nlist = [\n    \"b\", # bee\n    # before a\n    \"a\",\n]\n# end\n";
        let new = "[a]\nx = 2\nlist = [\"a\", \"b\", \"c\"]\n";
        let out = carry_comments(old, new);
        for expected in [
            "# top",
            "# header",
            "# about x",
            "x = 2 # inline",
            "    # before a\n    \"a\"",
            "    # bee\n    \"b\"",
            "# end",
        ] {
            assert!(out.contains(expected), "missing {expected:?} in:\n{out}");
        }
        assert!(out.parse::<DocumentMut>().is_ok(), "invalid:\n{out}");
    }
}
