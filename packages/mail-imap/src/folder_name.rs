use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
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
