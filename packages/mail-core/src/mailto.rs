//! Compose fields from a mailto URI. A plus sign in an address is literal.
use crate::Draft;
use percent_encoding::percent_decode_str;

fn decode(value: &str, body: bool) -> Option<String> {
    let text = percent_decode_str(value).decode_utf8().ok()?;
    if text
        .chars()
        .any(|c| c.is_control() && !(body && matches!(c, '\r' | '\n' | '\t')))
    {
        return None;
    }
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn append(addresses: &mut String, more: String) {
    if !more.is_empty() {
        if !addresses.is_empty() {
            addresses.push_str(", ");
        }
        addresses.push_str(&more);
    }
}

/// A destination a user can activate in a received message.
pub fn message_link(value: &str) -> Option<String> {
    let value = value.trim();
    crate::web_address(value).or_else(|| Draft::from_mailto(value).map(|_| value.to_owned()))
}

impl Draft {
    pub fn from_mailto(uri: &str) -> Option<Self> {
        let (scheme, value) = uri.split_once(':')?;
        if !scheme.eq_ignore_ascii_case("mailto") || value.starts_with("//") {
            return None;
        }
        let value = value.split('#').next()?;
        let (to, fields) = value.split_once('?').unwrap_or((value, ""));
        let mut draft = Self {
            to: decode(to, false)?,
            ..Self::default()
        };
        for field in fields.split('&') {
            let Some((key, value)) = field.split_once('=') else {
                continue;
            };
            match decode(key, false)?.to_ascii_lowercase().as_str() {
                "to" => append(&mut draft.to, decode(value, false)?),
                "cc" => append(&mut draft.cc, decode(value, false)?),
                "bcc" => append(&mut draft.bcc, decode(value, false)?),
                "subject" => draft.subject = decode(value, false)?,
                "body" => draft.body = decode(value, true)?,
                _ => {}
            }
        }
        Some(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mail_links_prefill_only_composition_fields() {
        let d = Draft::from_mailto("MAILTO:studio+news@example.org?to=other%40example.org&CC=a+b@example.org&bcc=b@example.org&subject=Caf%C3%A9%20%26%20plans&body=A%0D%0AB%2BC&attach=file:///tmp/ignored&from=ignored").unwrap();
        assert_eq!(d.to, "studio+news@example.org, other@example.org");
        assert_eq!(d.cc, "a+b@example.org");
        assert_eq!(d.bcc, "b@example.org");
        assert_eq!(d.subject, "Café & plans");
        assert_eq!(d.body, "A\nB+C");
        assert!(d.attachments.is_empty());
        assert!(Draft::from_mailto("mailto:").is_some());
        assert!(Draft::from_mailto("mailto:a@b.org?subject=x%0d%0abcc:y").is_none());
        assert!(Draft::from_mailto("https://example.org").is_none());
    }
}
