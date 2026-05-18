use std::process::{Command, Stdio};

/// Escape a string for inclusion inside an AppleScript double-quoted literal.
/// AppleScript needs `"` and `\` doubled; newlines are dropped so we can't
/// accidentally close the script mid-message.
pub fn escape_applescript(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .flat_map(|c| match c {
            '"' => vec!['\\', '"'],
            '\\' => vec!['\\', '\\'],
            other => vec![other],
        })
        .collect()
}

/// Build the AppleScript invocation used by `notify`. Exposed so it's covered
/// by unit tests without needing to actually spawn `osascript`.
pub fn build_script(title: &str, body: &str) -> String {
    let title = escape_applescript(title);
    let body = escape_applescript(body);
    format!(
        "display notification \"{body}\" with title \"mac_fan_mpc\" subtitle \"{title}\""
    )
}

/// Fire-and-forget macOS notification via `osascript`. Best-effort; ignores
/// errors so the TUI keeps running on machines without notification entitlement.
pub fn notify(title: &str, body: &str) {
    let script = build_script(title, body);
    let _ = Command::new("osascript")
        .arg("-e")
        .arg(&script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_double_quotes() {
        assert_eq!(escape_applescript(r#"a"b"#), r#"a\"b"#);
    }

    #[test]
    fn escape_backslash() {
        assert_eq!(escape_applescript(r"a\b"), r"a\\b");
    }

    #[test]
    fn escape_strips_newlines() {
        // Newlines could prematurely terminate the AppleScript line.
        assert_eq!(escape_applescript("a\nb\rc"), "abc");
    }

    #[test]
    fn escape_passes_through_unicode() {
        // Apple's notification system accepts UTF-8, just not the escape chars.
        assert_eq!(escape_applescript("47.5°C"), "47.5°C");
    }

    #[test]
    fn build_script_contains_title_and_body() {
        let s = build_script("Threshold", "CPU 95% ≥ 90%");
        assert!(s.contains("Threshold"));
        assert!(s.contains("95% ≥ 90%"));
        assert!(s.starts_with("display notification "));
        assert!(s.contains("with title \"mac_fan_mpc\""));
    }

    #[test]
    fn build_script_escapes_injection_attempt() {
        // A malicious-looking string with embedded quotes shouldn't be able to
        // close the literal and inject extra AppleScript.
        let s = build_script("ok", r#"hi" & (do shell script "rm /") & ""#);
        // The literal should still be a single contiguous string.
        let body_open = s.find("display notification \"").unwrap() + 22;
        let rest = &s[body_open..];
        // Find the next unescaped quote; everything up to it is one string literal.
        let mut i = 0;
        while i < rest.len() {
            let bytes = rest.as_bytes();
            if bytes[i] == b'\\' && i + 1 < rest.len() {
                i += 2;
            } else if bytes[i] == b'"' {
                break;
            } else {
                i += 1;
            }
        }
        // Everything up to position i is the body string literal — it must
        // contain the injection attempt's escaped quote, not raw.
        let body_literal = &rest[..i];
        assert!(
            body_literal.contains(r#"\""#),
            "embedded quotes should be escaped: {body_literal}"
        );
    }
}
