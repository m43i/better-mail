/// A single readable line suitable for mailbox rows and offline summaries.
pub fn message_snippet(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if count + usize::from(space) >= 180 {
            out.push('…');
            break;
        }
        if space {
            out.push(' ');
            count += 1;
            space = false;
        }
        out.push(ch);
        count += 1;
    }
    out
}

/// Decode the first textual MIME body from a bounded IMAP BODY.PEEK[TEXT] prefix.
pub fn mime_snippet(header: &[u8], prefix: &[u8]) -> String {
    if prefix.is_empty() {
        return String::new();
    }
    let mut raw = header.to_vec();
    if !header.ends_with(b"\r\n\r\n") && !header.ends_with(b"\n\n") {
        raw.extend_from_slice(b"\r\n");
    }
    raw.extend_from_slice(prefix);
    mail_parser::MessageParser::default()
        .parse(raw.as_slice())
        .and_then(|message| message.body_text(0).map(|body| message_snippet(&body)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_are_decoded_bounded_and_stay_on_one_line() {
        assert_eq!(message_snippet("  Hi\n\t Denise   📬\0  "), "Hi Denise 📬");
        assert_eq!(
            message_snippet(&"🌴".repeat(181)),
            format!("{}…", "🌴".repeat(180))
        );
        let head =
            b"Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n";
        assert_eq!(mime_snippet(head, b"SGVsbG8gV29ybGQ="), "Hello World");
    }
}
