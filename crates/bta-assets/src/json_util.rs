//! Lenient JSON for hand-edited game data (`bg/backgrounds.json` ships a trailing comma).

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

/// Parse JSON strictly, falling back to a pass that drops `//` / `/* */` comments and
/// trailing commas before `]` / `}` (outside strings).
pub(crate) fn parse_lenient<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    match serde_json::from_slice(bytes) {
        Ok(v) => Ok(v),
        Err(strict) => {
            let text = std::str::from_utf8(bytes).context("JSON is not UTF-8")?;
            let cleaned = clean(text.trim_start_matches('\u{feff}'));
            serde_json::from_str(&cleaned).with_context(|| format!("invalid JSON ({strict})"))
        }
    }
}

fn clean(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut in_str = false;
    let mut start = 0; // start of the pending verbatim run
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => {
                in_str = true;
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                out.push_str(&src[start..i]);
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                start = i;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                out.push_str(&src[start..i]);
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
                start = i;
            }
            b',' => {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                out.push_str(&src[start..i]);
                if !matches!(b.get(j), Some(b']') | Some(b'}')) {
                    out.push(',');
                }
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&src[start.min(b.len())..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_commas_and_comments() {
        let v: serde_json::Value = parse_lenient(
            br#"{ "a": [1, 2, 3,], // c
                 "s": "x,]//y", /* block */ "b": {"k": 1,}, }"#,
        )
        .unwrap();
        assert_eq!(v["a"].as_array().unwrap().len(), 3);
        assert_eq!(v["s"], "x,]//y");
        assert_eq!(v["b"]["k"], 1);
    }
}
