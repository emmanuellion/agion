use regex::Regex;

/// Redact common credential shapes before writing tool output to the audit log.
pub fn secrets(input: &str) -> String {
    let patterns = [
        r"(?i)bearer\s+[A-Za-z0-9._~+/=-]{12,}",
        r"\bsk-[A-Za-z0-9_-]{12,}",
        r"\bghp_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        // A key cut before its END line is masked to the end of the text.
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?:[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----|[\s\S]*)",
    ];
    let mut output = input.to_string();
    for pattern in patterns {
        if let Ok(regex) = Regex::new(pattern) {
            output = regex.replace_all(&output, "[secret masqué]").to_string();
        }
    }
    output
}

/// Redacted, then shortened: a cut would hide a secret from its pattern.
pub fn excerpt(input: &str, max_chars: usize) -> String {
    crate::tools::truncate_chars(&secrets(input), max_chars).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_tokens() {
        let text = "Authorization: Bearer abcdefghijklmnop123456\nkey=sk-abcdefghijklmnopqrstuv";
        let redacted = secrets(text);
        assert!(!redacted.contains("abcdefghijklmnop123456"));
        assert!(!redacted.contains("sk-abcdefghijklmnopqrstuv"));
        assert!(redacted.contains("[secret masqué]"));
    }

    #[test]
    fn redacts_a_private_key_without_its_end_line() {
        let text = "avant\n-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA1234\nabcd";
        assert_eq!(secrets(text), "avant\n[secret masqué]");
        let whole = "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----\napres";
        assert_eq!(secrets(whole), "[secret masqué]\napres");
    }

    #[test]
    fn excerpt_redacts_before_truncating() {
        // Cut first, the token would be too short for its pattern.
        let text = format!("{} sk-abcdefghijklmnopqrstuv", "x".repeat(20));
        let short = excerpt(&text, 30);
        assert!(!short.contains("sk-abcdefg"), "{short}");
        assert!(short.contains("[secret"), "{short}");
    }
}
