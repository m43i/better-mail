use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
/// New IMAP mailbox names use modified UTF-7. Encode each run of non-ASCII
/// characters together and represent a literal ampersand as "&-".
pub(super) fn encode(mut name: &str) -> String {
    let mut wire = String::new();
    while let Some(c) = name.chars().next() {
        if c.is_ascii() {
            wire.push(c);
            if c == '&' {
                wire.push('-');
            }
            name = &name[1..];
        } else {
            let end = name.find(|c: char| c.is_ascii()).unwrap_or(name.len());
            let bytes: Vec<_> = name[..end]
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect();
            wire.push('&');
            wire.push_str(&STANDARD_NO_PAD.encode(bytes).replace('/', ","));
            wire.push('-');
            name = &name[end..];
        }
    }
    wire
}

/// Modify only the display name. Every command uses the exact wire name returned by LIST.
pub(super) fn display(mut wire: &str) -> Option<String> {
    let mut name = String::new();
    while let Some((before, rest)) = wire.split_once('&') {
        name.push_str(before);
        let (encoded, after) = rest.split_once('-')?;
        if encoded.is_empty() {
            name.push('&');
        } else {
            let bytes = STANDARD_NO_PAD.decode(encoded.replace(',', "/")).ok()?;
            let (units, remainder) = bytes.as_chunks::<2>();
            if !remainder.is_empty() {
                return None;
            }
            name.push_str(
                &String::from_utf16(
                    &units
                        .iter()
                        .copied()
                        .map(u16::from_be_bytes)
                        .collect::<Vec<_>>(),
                )
                .ok()?,
            );
        }
        wire = after;
    }
    name.push_str(wire);
    Some(name)
}

/// `imap::Session::uid_copy` takes its destination verbatim, unlike `uid_mv`.
pub(super) fn copy_argument(wire: &str) -> mail_core::Result<String> {
    if wire.contains(['\0', '\r', '\n']) {
        return Err(mail_core::MailError::Invalid(
            "Invalid IMAP folder name.".into(),
        ));
    }
    Ok(format!(
        "\"{}\"",
        wire.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}
