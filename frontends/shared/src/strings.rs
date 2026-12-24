//! The UI strings, for the front-ends in Rust (spec §2): one file per language
//! in resources/strings, the `.strings` format the Mac reads as
//! Localizable.strings. The keys are the Mac app's English titles; strings
//! that only the other front-ends use have keys of their own in the same files.

use std::collections::HashMap;
use std::sync::OnceLock;

const EN: &str = include_str!("../../../resources/strings/en.strings");
const ET: &str = include_str!("../../../resources/strings/et.strings");

static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();

/// Takes the strings of `language`, "et" or "en"; English for any other.
pub fn load(language: &str) {
    let text = if language == "et" { ET } else { EN };
    let _ = TABLE.set(parse(text));
}

/// The string for `key` in the chosen language, or the key itself.
pub fn localized(key: &str) -> &str {
    lookup(key).unwrap_or(key)
}

fn lookup(key: &str) -> Option<&'static str> {
    TABLE.get()?.get(key).map(String::as_str)
}

/// A menu item's title with `&` before its underlined letter (§11.3): the
/// string `&<key>`. None if the title has no letter underlined.
pub fn marked_title(key: &str) -> Option<&'static str> {
    lookup(&format!("&{key}"))
}

/// `format` with each `%@` replaced by the next of `args`, and `%1$@`,
/// `%2$@` by the one they name, as NSString formats them: a translation may
/// put the arguments in another order.
pub fn format(format: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = format;
    let mut next = 0;

    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];

        if let Some(after) = tail.strip_prefix('@') {
            out.push_str(args.get(next).copied().unwrap_or_default());
            next += 1;
            rest = after;
        } else if let Some((n, after)) = tail.split_once("$@").filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            let index = n.parse::<usize>().unwrap_or(0);
            out.push_str(index.checked_sub(1).and_then(|i| args.get(i)).copied().unwrap_or_default());
            rest = after;
        } else {
            out.push('%');
            rest = tail;
        }
    }

    out.push_str(rest);
    out
}

/// Parses `"key" = "value";` pairs. Comments (`/* */`, `//`) and anything
/// outside the quotes are skipped; `\"`, `\\` and `\n` are unescaped.
fn parse(text: &str) -> HashMap<String, String> {
    let mut strings = Vec::new();
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();

                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => {}
                        },
                        other => s.push(other),
                    }
                }

                strings.push(s);
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';

                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }

                    last = c;
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    let mut pairs = strings.into_iter();
    let mut table = HashMap::new();

    while let (Some(key), Some(value)) = (pairs.next(), pairs.next()) {
        table.insert(key, value);
    }

    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_the_same_strings() {
        let (en, et) = (parse(EN), parse(ET));
        let missing = |a: &HashMap<String, String>, b: &HashMap<String, String>| {
            let mut keys: Vec<String> = a.keys().filter(|k| !b.contains_key(*k)).cloned().collect();
            keys.sort();
            keys
        };
        assert_eq!((missing(&en, &et), missing(&et, &en)), (vec![], vec![]));
    }

    #[test]
    fn arguments_go_where_the_format_says() {
        assert_eq!(format("“%@” in %@", &["a", "b"]), "“a” in b");
        assert_eq!(format("%2$@: %1$@, 100 %", &["a", "b"]), "b: a, 100 %");
        assert_eq!(format("%@ %@", &["%@"]), "%@ ");
    }

    #[test]
    fn comments_are_not_strings() {
        let table = parse("/* \"a\" = \"b\"; */ // \"c\"\n\"k \\\"q\\\"\" = \"1\\n2\";");
        assert_eq!(table, HashMap::from([("k \"q\"".to_string(), "1\n2".to_string())]));
    }
}
