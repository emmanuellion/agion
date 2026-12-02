use regex::Regex;

/// Redact common credential shapes before writing tool output to the audit log.
pub fn secrets(input: &str) -> String {
    let patterns = [
        r"(?i)bearer\s+[A-Za-z0-9._~+/=-]{12,}",
        r"\bsk-[A-Za-z0-9_-]{12,}",
        r"\bghp_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
    ];
    let mut output = input.to_string();
    for pattern in patterns {
        if let Ok(regex) = Regex::new(pattern) {
            output = regex.replace_all(&output, "[secret masqué]").to_string();
        }
    }
    output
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
}
