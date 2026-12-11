//! Email-first setup. Discovery uses only the domain and never needs credentials.
use hickory_resolver::{TokioResolver, proto::rr::RData};
use mail_core::Endpoint;
use reqwest::blocking::Client;
use std::{io::Read, time::Duration};

#[derive(Debug, PartialEq, Eq)]
pub struct Server {
    pub endpoint: Endpoint,
    pub username: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Settings {
    Google,
    Microsoft,
    Imap {
        name: String,
        incoming: Server,
        outgoing: Server,
        apple: bool,
    },
    Manual,
}

/// Explicit choices also support mailboxes hosted under a customer's own domain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    ICloud,
    Yahoo,
    Fastmail,
    ProtonBridge,
}

impl Preset {
    pub fn name(self) -> &'static str {
        match self {
            Self::ICloud => "iCloud Mail",
            Self::Yahoo => "Yahoo Mail",
            Self::Fastmail => "Fastmail",
            Self::ProtonBridge => "Proton Mail Bridge",
        }
    }

    pub fn settings(self, address: &Address) -> Settings {
        let email = address.email();
        let (incoming, outgoing) = match self {
            Self::ICloud => (
                server("imap.mail.me.com", 993, false, address.0.user()),
                server("smtp.mail.me.com", 587, true, email),
            ),
            Self::Yahoo => (
                server("imap.mail.yahoo.com", 993, false, email),
                server("smtp.mail.yahoo.com", 465, false, email),
            ),
            Self::Fastmail => (
                server("imap.fastmail.com", 993, false, email),
                server("smtp.fastmail.com", 465, false, email),
            ),
            Self::ProtonBridge => (
                server("127.0.0.1", 1143, true, email),
                server("127.0.0.1", 1025, true, email),
            ),
        };
        Settings::Imap {
            name: self.name().into(),
            incoming,
            outgoing,
            apple: self == Self::ICloud,
        }
    }
}

pub struct Address(lettre::Address);
impl Address {
    pub fn parse(value: &str) -> Option<Self> {
        let address: lettre::Address = value.trim().parse().ok()?;
        let domain = address.domain().to_ascii_lowercase();
        if !valid_host(&domain) {
            return None;
        }
        lettre::Address::new(address.user(), domain).ok().map(Self)
    }
    pub fn email(&self) -> &str {
        self.0.as_ref()
    }
    pub fn proton_domain(&self) -> bool {
        matches!(
            self.0.domain(),
            "proton.me" | "protonmail.com" | "protonmail.ch" | "pm.me"
        )
    }
    pub fn known(&self) -> Option<Settings> {
        let settings = match self.0.domain() {
            "gmail.com" | "googlemail.com" => Settings::Google,
            "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => Settings::Microsoft,
            "fastmail.com" | "fastmail.fm" => Preset::Fastmail.settings(self),
            "icloud.com" | "mac.com" | "me.com" => Preset::ICloud.settings(self),
            "yahoo.com" | "ymail.com" | "rocketmail.com" => Preset::Yahoo.settings(self),
            _ => return None,
        };
        Some(settings)
    }
    /// Run on a worker. Missing records and network failures leave manual setup available.
    pub fn discover(&self) -> Settings {
        if let Some(settings) = self.known() {
            return settings;
        }
        let domain = self.0.domain();
        if !domain.contains('.') {
            return Settings::Manual;
        }
        if let Some(hosts) = mx(domain) {
            for host in hosts {
                if matches!(
                    host.as_str(),
                    "in1-smtp.messagingengine.com" | "in2-smtp.messagingengine.com"
                ) {
                    return Preset::Fastmail.settings(self);
                }
                if host == "smtp.google.com"
                    || host == "aspmx.l.google.com"
                    || host.ends_with(".aspmx.l.google.com")
                {
                    return Settings::Google;
                }
                if host.ends_with(".mail.protection.outlook.com") || host.ends_with(".mx.microsoft")
                {
                    return Settings::Microsoft;
                }
            }
        }
        let config = (|| {
            let client = Client::builder()
                .https_only(true)
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok()?;
            let urls = [
                format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
                format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
                format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"),
            ];
            urls.iter().find_map(|url| {
                let res = client.get(url).send().ok()?.error_for_status().ok()?;
                let mut xml = String::new();
                res.take(128 * 1024 + 1).read_to_string(&mut xml).ok()?;
                if xml.len() > 128 * 1024 {
                    return None;
                }
                self.parse_config(&xml)
            })
        })();
        config.unwrap_or(Settings::Manual)
    }
    fn parse_config(&self, xml: &str) -> Option<Settings> {
        let doc = roxmltree::Document::parse(xml).ok()?;
        let provider = doc
            .descendants()
            .find(|n| n.has_tag_name("emailProvider"))?;
        let text = |tag: &str| {
            provider
                .children()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
        };
        let find = |tag: &str, protocol: &str| {
            provider
                .children()
                .filter(|n| n.has_tag_name(tag) && n.attribute("type") == Some(protocol))
                .find_map(|node| {
                    let part = |tag: &str| {
                        node.children()
                            .find(|n| n.has_tag_name(tag))
                            .and_then(|n| n.text())
                            .map(str::trim)
                    };
                    if !node.children().any(|n| {
                        n.has_tag_name("authentication")
                            && matches!(n.text(), Some("password-cleartext" | "plain"))
                    }) {
                        return None;
                    }
                    let starttls = match part("socketType")? {
                        "SSL" => false,
                        "STARTTLS" => true,
                        _ => return None,
                    };
                    let host = part("hostname")?.replace("%EMAILDOMAIN%", self.0.domain());
                    if !valid_host(&host) {
                        return None;
                    }
                    let port = part("port")?.parse().ok().filter(|p| *p > 0)?;
                    let user = match part("username")? {
                        "%EMAILADDRESS%" => self.email(),
                        "%EMAILLOCALPART%" => self.0.user(),
                        _ => return None,
                    };
                    Some(server(&host, port, starttls, user))
                })
        };
        let incoming = find("incomingServer", "imap")?;
        let outgoing = find("outgoingServer", "smtp")?;
        Some(Settings::Imap {
            name: text("displayShortName")
                .or_else(|| text("displayName"))
                .unwrap_or(self.0.domain())
                .into(),
            incoming,
            outgoing,
            apple: false,
        })
    }
}
fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}
fn server(host: &str, port: u16, starttls: bool, user: &str) -> Server {
    Server {
        endpoint: Endpoint {
            bridge_certificate: None,
            host: host.into(),
            port,
            starttls,
        },
        username: user.into(),
    }
}
fn mx(domain: &str) -> Option<Vec<String>> {
    // The resolver is asynchronous; discovery runs on a worker, which waits for it here.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let response = runtime.block_on(async {
        let mut builder = TokioResolver::builder_tokio().ok()?;
        builder.options_mut().attempts = 1;
        builder.options_mut().timeout = Duration::from_secs(2);
        builder
            .build()
            .ok()?
            .mx_lookup(format!("{domain}."))
            .await
            .ok()
    })?;
    preferred(
        response
            .answers()
            .iter()
            .filter_map(|record| match &record.data {
                RData::MX(mx) => Some((mx.preference, mx.exchange.to_utf8())),
                _ => None,
            }),
    )
}

/// The hosts of the most preferred (lowest-numbered) mail exchanges, without the root dot.
fn preferred(exchanges: impl Iterator<Item = (u16, String)>) -> Option<Vec<String>> {
    let exchanges: Vec<_> = exchanges.collect();
    let best = exchanges.iter().map(|(preference, _)| *preference).min()?;
    Some(
        exchanges
            .into_iter()
            .filter(|(preference, _)| *preference == best)
            .map(|(_, host)| host.trim_end_matches('.').to_ascii_lowercase())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "queries the system's DNS resolver"]
    fn a_domain_should_resolve_its_mail_exchanges() {
        assert!(mx("gmail.com").is_some_and(|hosts| !hosts.is_empty()));
    }
    #[test]
    fn every_equally_preferred_mail_exchange_should_be_kept_and_backups_left_out() {
        let records = [
            (20, "Backup.Example.org.".to_string()),
            (10, "MX1.example.org.".to_string()),
            (10, "mx2.example.org.".to_string()),
        ];
        assert_eq!(
            preferred(records.into_iter()),
            Some(vec!["mx1.example.org".into(), "mx2.example.org".into()])
        );
    }
    #[test]
    fn icloud_uses_distinct_usernames_and_the_same_password_workflow() {
        let a = Address::parse("  Jane@ICLOUD.com ").unwrap();
        let Some(Settings::Imap {
            incoming, outgoing, ..
        }) = a.known()
        else {
            panic!()
        };
        assert_eq!(incoming.username, "Jane");
        assert_eq!(outgoing.username, "Jane@icloud.com");
        assert_eq!(outgoing.endpoint.port, 587);
        assert!(outgoing.endpoint.starttls);
        assert!(Address::parse("example.com").is_none());
    }
    #[test]
    fn explicit_presets_support_custom_domains_and_yahoo_discovery() {
        let custom = Address::parse("Sam@example.org").unwrap();
        for (preset, imap, smtp, username) in [
            (
                Preset::ICloud,
                "imap.mail.me.com",
                "smtp.mail.me.com",
                "Sam",
            ),
            (
                Preset::Fastmail,
                "imap.fastmail.com",
                "smtp.fastmail.com",
                custom.email(),
            ),
            (
                Preset::Yahoo,
                "imap.mail.yahoo.com",
                "smtp.mail.yahoo.com",
                custom.email(),
            ),
            (
                Preset::ProtonBridge,
                "127.0.0.1",
                "127.0.0.1",
                custom.email(),
            ),
        ] {
            let Settings::Imap {
                incoming, outgoing, ..
            } = preset.settings(&custom)
            else {
                panic!()
            };
            assert_eq!(incoming.endpoint.host, imap);
            assert_eq!(outgoing.endpoint.host, smtp);
            assert_eq!(incoming.username, username);
            assert_eq!(outgoing.username, custom.email());
        }
        let yahoo = Address::parse("sam@ymail.com").unwrap();
        assert_eq!(yahoo.known(), Some(Preset::Yahoo.settings(&yahoo)));
        assert!(Address::parse("me@pm.me").unwrap().proton_domain());
        assert!(
            !Address::parse("me@pm.me.example.org")
                .unwrap()
                .proton_domain()
        );
    }

    #[test]
    fn configuration_selects_supported_secure_endpoints() {
        let xml = r#"<clientConfig><emailProvider><incomingServer type="imap"><socketType>SSL</socketType><hostname>imap.example.com</hostname><port>993</port><authentication>password-cleartext</authentication><username>%EMAILLOCALPART%</username></incomingServer><outgoingServer type="smtp"><socketType>STARTTLS</socketType><hostname>smtp.%EMAILDOMAIN%</hostname><port>587</port><authentication>password-cleartext</authentication><username>%EMAILADDRESS%</username></outgoingServer></emailProvider></clientConfig>"#;
        let a = Address::parse("me@example.com").unwrap();
        assert!(matches!(a.parse_config(xml), Some(Settings::Imap { .. })));
        assert!(a.parse_config(&xml.replace("STARTTLS", "plain")).is_none());
    }
}
