//! Only portable, typed editor preferences leave the host. Mask JSONC trivia
//! without changing offsets, so unrelated JSON, comments and secrets stay put.
use anyhow::{bail, ensure, Context, Result};
use serde_json::{Deserializer, Value};
use std::{collections::BTreeMap, ops::Range};

type Settings = BTreeMap<String, Value>;

fn allowed(key: &str, v: &Value) -> bool {
    match key {
        "editor.fontSize" => v.as_f64().is_some_and(|x| (6.0..=100.0).contains(&x)),
        "editor.tabSize" => v.as_u64().is_some_and(|x| (1..=16).contains(&x)),
        "editor.insertSpaces"
        | "editor.detectIndentation"
        | "editor.minimap.enabled"
        | "editor.renderControlCharacters"
        | "editor.bracketPairColorization.enabled"
        | "breadcrumbs.enabled"
        | "workbench.editor.showTabs" => v.is_boolean(),
        "editor.wordWrap" => matches!(
            v.as_str(),
            Some("off" | "on" | "wordWrapColumn" | "bounded")
        ),
        "editor.lineNumbers" => {
            matches!(v.as_str(), Some("off" | "on" | "relative" | "interval"))
        }
        "editor.renderWhitespace" => matches!(
            v.as_str(),
            Some("none" | "boundary" | "selection" | "trailing" | "all")
        ),
        _ => false,
    }
}

fn mask(input: &str) -> Result<String> {
    let mut raw = input.as_bytes().to_vec();
    if input.starts_with('\u{feff}') {
        raw[..3].fill(b' ');
    }
    let mut i = 0;
    let mut comma = None;
    while i < raw.len() {
        match raw[i] {
            b'"' => {
                comma = None;
                i += 1;
                while i < raw.len() && raw[i] != b'"' {
                    i += if raw[i] == b'\\' { 2 } else { 1 };
                }
                ensure!(i < raw.len(), "unterminated string");
            }
            b'/' if raw.get(i + 1) == Some(&b'/') => {
                let start = i;
                while i < raw.len() && !matches!(raw[i], b'\r' | b'\n') {
                    i += 1;
                }
                raw[start..i].fill(b' ');
                continue;
            }
            b'/' if raw.get(i + 1) == Some(&b'*') => {
                let start = i;
                i += 2;
                while i + 1 < raw.len() && &raw[i..i + 2] != b"*/" {
                    i += 1;
                }
                ensure!(i + 1 < raw.len(), "unterminated comment");
                i += 2;
                raw[start..i].fill(b' ');
                continue;
            }
            b',' => {
                ensure!(comma.is_none(), "unexpected comma");
                comma = Some(i);
            }
            b']' | b'}' => {
                if let Some(pos) = comma.take() {
                    ensure!(
                        !matches!(
                            raw[..pos].iter().rev().find(|b| !b.is_ascii_whitespace()),
                            Some(b'[' | b'{')
                        ),
                        "unexpected comma"
                    );
                    raw[pos] = b' ';
                }
            }
            c if c.is_ascii_whitespace() => (),
            _ => comma = None,
        }
        i += 1;
    }
    Ok(String::from_utf8(raw)?)
}

pub(super) fn export(input: &str) -> Result<Option<String>> {
    let mut values: Settings = serde_json::from_str(&mask(input)?)?;
    values.retain(|k, v| allowed(k, v));
    if values.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string_pretty(&values)?))
}

fn fields(clean: &str) -> Result<BTreeMap<String, Range<usize>>> {
    // Validate the entire object before using byte offsets from the stream.
    serde_json::from_str::<Settings>(clean)?;
    let mut i = clean.find('{').context("expected settings object")? + 1;
    let mut ranges = BTreeMap::new();
    loop {
        i = clean.len() - clean[i..].trim_start().len();
        if clean.as_bytes().get(i) == Some(&b'}') {
            break;
        }
        let mut keys = Deserializer::from_str(&clean[i..]).into_iter::<String>();
        let key = keys.next().context("expected a key")??;
        i += keys.byte_offset();
        i += clean[i..].find(':').context("expected a colon")? + 1;
        i = clean.len() - clean[i..].trim_start().len();
        let mut values = Deserializer::from_str(&clean[i..]).into_iter::<Value>();
        values.next().context("expected a value")??;
        let end = i + values.byte_offset();
        if ranges.insert(key, i..end).is_some() {
            bail!("duplicate setting, resolve it before restoring");
        }
        i = clean.len() - clean[end..].trim_start().len();
        if clean.as_bytes().get(i) == Some(&b',') {
            i += 1;
        }
    }
    Ok(ranges)
}

pub(super) fn merge(input: &str, template: &str) -> Result<String> {
    let desired: Settings = serde_json::from_str(template)?;
    ensure!(
        !desired.is_empty() && desired.iter().all(|(k, v)| allowed(k, v)),
        "unsafe or unsupported VS Code setting"
    );
    let clean = mask(input)?;
    let ranges = fields(&clean)?;
    let mut edits = Vec::new();
    let mut insert = Vec::new();
    for (key, value) in desired {
        if let Some(range) = ranges.get(&key) {
            let existing: Value = serde_json::from_str(&clean[range.clone()])?;
            ensure!(
                existing.is_boolean() || existing.is_string() || existing.is_number(),
                "unexpected setting type"
            );
            if value != existing {
                edits.push((range.clone(), value.to_string()));
            }
        } else {
            insert.push(format!("  \"{key}\": {value}"));
        }
    }
    let mut result = input.to_owned();
    edits.sort_by_key(|(r, _)| r.start);
    for (range, replacement) in edits.into_iter().rev() {
        result.replace_range(range, &replacement);
    }
    if !insert.is_empty() {
        let pos = clean.find('{').context("expected object")? + 1;
        let comma = if ranges.is_empty() { "" } else { "," };
        result.insert_str(pos, &format!("\n{}{comma}\n", insert.join(",\n")));
    }
    serde_json::from_str::<Settings>(&mask(&result)?)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_only_keep_portable_preferences() {
        let raw = r#"{
            "editor.fontSize": 16,
            // not a setting
            "editor.tabSize": 0,
            "editor.wordWrap": "on",
            "other": {"url": "https://example.org/a/*x*/", "token": 42,},
            "terminal.integrated.env.osx": {"A": "B"},
        }"#;
        let safe = export(raw).unwrap().unwrap();
        let keys: Settings = serde_json::from_str(&safe).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys["editor.fontSize"], 16);
        assert_eq!(keys["editor.wordWrap"], "on");
        let original = "\u{feff}{/*注释*/\"unrelated\":[1,2,],\"editor.fontSize\":12, // text\n}";
        let merged = merge(original, &safe).unwrap();
        assert!(merged.contains("/*注释*/\"unrelated\":[1,2,],\"editor.fontSize\":16, // text"));
        assert_eq!(merge(&merged, &safe).unwrap(), merged);
        assert!(merge("{}", r#"{"terminal.external.osxExec":"test"}"#).is_err());
        assert!(merge(r#"{"a":1,"a":2}"#, &safe).is_err());
        assert!(export("{/* missing end").is_err());
        assert!(export("{,}").is_err());
    }
}
