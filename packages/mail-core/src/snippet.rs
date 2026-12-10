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
    let parser = mail_parser::MessageParser::default();
    let Some(message) = parser.parse(raw.as_slice()) else {
        return String::new();
    };
    let Some(part) = message.text_part(0) else {
        return String::new();
    };
    // A PEEK prefix can end inside a multipart body. Without the closing boundary
    // the parser recovers the part as raw text. Decode that leaf with its own MIME headers.
    if part.is_encoding_problem && part.offset_header > 0 {
        return raw
            .get(part.offset_header as usize..part.offset_end as usize)
            .and_then(|leaf| parser.parse(leaf))
            .filter(|leaf| leaf.text_part(0).is_some_and(|p| !p.is_encoding_problem))
            .and_then(|leaf| leaf.body_text(0).map(|body| message_snippet(&body)))
            .unwrap_or_default();
    }
    message
        .body_text(0)
        .map(|body| message_snippet(&body))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_multipart_previews_decode_the_selected_part() {
        let header = b"Content-Type: multipart/alternative; boundary=example\r\n\r\n";
        let prefix = b"--example\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHinweis f=C3=BCr deinen Apple-Account";
        assert_eq!(
            mime_snippet(header, prefix),
            "Hinweis für deinen Apple-Account"
        );
        assert_eq!(
            mime_snippet(b"Content-Type: text/plain\r\n\r\n", b"Literal =C3=BC"),
            "Literal =C3=BC"
        );
    }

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
