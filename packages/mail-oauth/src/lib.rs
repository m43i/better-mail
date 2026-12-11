//! Browser authorization for installed apps with PKCE and a loopback callback.
use mail_core::{MailError, Result, service};
use oauth2::{CsrfToken, PkceCodeChallenge};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cloud {
    Google,
    Microsoft,
}
#[derive(Serialize, Deserialize)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
}
impl ClientConfig {
    pub fn from_env(cloud: Cloud) -> Option<Self> {
        let key = match cloud {
            Cloud::Google => "BETTER_MAIL_GOOGLE_CLIENT_ID",
            Cloud::Microsoft => "BETTER_MAIL_MICROSOFT_CLIENT_ID",
        };
        let packaged = match cloud {
            Cloud::Google => option_env!("BETTER_MAIL_GOOGLE_CLIENT_ID"),
            Cloud::Microsoft => option_env!("BETTER_MAIL_MICROSOFT_CLIENT_ID"),
        };
        let client_id = std::env::var(key)
            .ok()
            .or_else(|| packaged.map(String::from))
            .filter(|v| !v.is_empty())?;
        let client_secret = if cloud == Cloud::Google {
            std::env::var("BETTER_MAIL_GOOGLE_CLIENT_SECRET")
                .ok()
                .or_else(|| option_env!("BETTER_MAIL_GOOGLE_CLIENT_SECRET").map(String::from))
        } else {
            None
        };
        if cloud == Cloud::Google && client_secret.as_deref().is_none_or(str::is_empty) {
            return None;
        }
        Some(Self {
            client_id,
            client_secret,
        })
    }
}
pub struct Registration<'a> {
    config: &'a ClientConfig,
    authorize: &'static str,
    token: &'static str,
    scope: &'static str,
    cloud: Cloud,
}
#[derive(Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    refresh: String,
    expires: u64,
    #[serde(default)]
    scope: Option<String>,
}
#[derive(Deserialize)]
struct Response {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    scope: Option<String>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Tokens {
    pub fn full_google_mail(&self) -> bool {
        self.scope
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .any(|scope| scope == "https://mail.google.com/")
    }
    pub fn can_edit_calendar(&self, provider: Cloud) -> bool {
        self.scope
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .any(|scope| match provider {
                Cloud::Google => matches!(
                    scope,
                    "https://www.googleapis.com/auth/calendar.events"
                        | "https://www.googleapis.com/auth/calendar"
                ),
                Cloud::Microsoft => scope
                    .trim_start_matches("https://graph.microsoft.com/")
                    .eq_ignore_ascii_case("Calendars.ReadWrite"),
            })
    }

    pub fn can_list_google_calendars(&self) -> bool {
        self.scope
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .any(|scope| {
                matches!(
                    scope,
                    "https://www.googleapis.com/auth/calendar.calendarlist.readonly"
                        | "https://www.googleapis.com/auth/calendar.calendarlist"
                        | "https://www.googleapis.com/auth/calendar.readonly"
                        | "https://www.googleapis.com/auth/calendar"
                )
            })
    }

    pub fn can_read_contacts(&self, provider: Cloud) -> bool {
        self.scope
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .any(|scope| match provider {
                Cloud::Google => matches!(
                    scope,
                    "https://www.googleapis.com/auth/contacts.readonly"
                        | "https://www.googleapis.com/auth/contacts"
                ),
                Cloud::Microsoft => {
                    let name = scope.trim_start_matches("https://graph.microsoft.com/");
                    name.eq_ignore_ascii_case("Contacts.Read")
                        || name.eq_ignore_ascii_case("Contacts.ReadWrite")
                }
            })
    }

    pub fn expires_soon(&self) -> bool {
        self.expires <= now() + 60
    }
}
impl<'a> Registration<'a> {
    pub fn new(cloud: Cloud, config: &'a ClientConfig) -> Result<Self> {
        let (authorize, token, scope) = match cloud {
            Cloud::Google => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                "https://www.googleapis.com/auth/gmail.modify https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/contacts.readonly",
            ),
            Cloud::Microsoft => (
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
                "https://login.microsoftonline.com/common/oauth2/v2.0/token",
                "offline_access User.Read Mail.ReadWrite Mail.Send Calendars.ReadWrite Contacts.Read",
            ),
        };
        if config.client_id.trim().is_empty() {
            return Err(MailError::Invalid(
                "Enter the registered OAuth application client ID.".into(),
            ));
        }
        Ok(Self {
            config,
            authorize,
            token,
            scope,
            cloud,
        })
    }
    pub fn with_permanent_delete(mut self, enabled: bool) -> Self {
        if enabled && self.cloud == Cloud::Google {
            self.scope = "https://mail.google.com/ https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/contacts.readonly";
        }
        self
    }
    pub fn authorize_for(&self, email: Option<&str>) -> Result<Tokens> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(service("Sign-in callback"))?;
        let port = listener
            .local_addr()
            .map_err(service("Sign-in callback"))?
            .port();
        let host = match self.cloud {
            Cloud::Google => "127.0.0.1",
            Cloud::Microsoft => "localhost",
        };
        let redirect = format!("http://{host}:{port}/");
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let state = CsrfToken::new_random();
        let mut url = Url::parse(self.authorize).map_err(service("Sign-in URL"))?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.config.client_id.as_str()),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("scope", self.scope),
            ("state", state.secret()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ]);
        if let Some(email) = email.filter(|v| !v.is_empty()) {
            url.query_pairs_mut().append_pair("login_hint", email);
        }
        match self.cloud {
            Cloud::Google => {
                url.query_pairs_mut().extend_pairs([
                    ("access_type", "offline"),
                    ("prompt", "consent select_account"),
                ]);
            }
            Cloud::Microsoft => {
                url.query_pairs_mut()
                    .append_pair("prompt", "select_account");
            }
        }
        webbrowser::open(url.as_str()).map_err(service("Open sign-in in browser"))?;
        let code = callback(listener, state.secret())?;
        self.exchange(
            vec![
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &redirect),
                ("code_verifier", verifier.secret()),
            ],
            None,
        )
    }
    pub fn refresh(&self, old: &Tokens) -> Result<Tokens> {
        self.exchange(
            vec![
                ("grant_type", "refresh_token"),
                ("refresh_token", &old.refresh),
            ],
            Some(old),
        )
    }
    fn exchange<'b>(
        &'b self,
        mut form: Vec<(&str, &'b str)>,
        previous: Option<&Tokens>,
    ) -> Result<Tokens> {
        form.push(("client_id", &self.config.client_id));
        if let Some(secret) = &self.config.client_secret {
            form.push(("client_secret", secret));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(service("OAuth"))?;
        let res = client
            .post(self.token)
            .form(&form)
            .send()
            .map_err(service("OAuth"))?;
        if !res.status().is_success() {
            return Err(service("OAuth token exchange")(res.status()));
        }
        let data: Response = res.json().map_err(service("OAuth token"))?;
        let refresh = data
            .refresh_token
            .or_else(|| previous.map(|old| old.refresh.clone()))
            .ok_or_else(|| {
                MailError::Invalid("Offline access was not granted. Sign in again.".into())
            })?;
        Ok(Tokens {
            access: data.access_token,
            refresh,
            expires: now().saturating_add(data.expires_in),
            scope: data.scope.or_else(|| match previous {
                Some(old) => old.scope.clone(),
                None => Some(self.scope.to_owned()),
            }),
        })
    }
}
fn callback(listener: TcpListener, state: &str) -> Result<String> {
    use std::io::Read;
    listener
        .set_nonblocking(true)
        .map_err(service("Sign-in callback"))?;
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(80));
                continue;
            }
            Err(e) => return Err(service("Sign-in callback")(e)),
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(service("Sign-in callback"))?;
        let mut line = String::new();
        if BufReader::new((&stream).take(8192))
            .read_line(&mut line)
            .is_err()
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        let target = parts
            .next()
            .filter(|m| *m == "GET")
            .and_then(|_| parts.next())
            .filter(|p| p.starts_with("/?"));
        let Some(url) = target.and_then(|p| Url::parse(&format!("http://localhost{p}")).ok())
        else {
            continue;
        };
        let get = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        if get("state").as_deref() != Some(state) {
            let _ = stream.write_all(
                b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nInvalid callback.",
            );
            continue;
        }
        let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nReturn to Better Mail to finish signing in.");
        return get("code").ok_or_else(|| {
            MailError::Invalid("Sign-in was cancelled or access was denied.".into())
        });
    }
    Err(MailError::Invalid(
        "Browser sign-in timed out. Try again.".into(),
    ))
}

#[cfg(test)]
mod calendar_scopes {
    use super::*;
    #[test]
    fn legacy_and_read_only_grants_require_reconnect_before_writes() {
        for (scope, cloud, editable) in [
            (None, Cloud::Google, false),
            (
                Some("https://www.googleapis.com/auth/calendar.events.readonly"),
                Cloud::Google,
                false,
            ),
            (
                Some("https://www.googleapis.com/auth/calendar.events"),
                Cloud::Google,
                true,
            ),
            (Some("Mail.Send Calendars.Read"), Cloud::Microsoft, false),
            (
                Some("Mail.Send Calendars.ReadWrite"),
                Cloud::Microsoft,
                true,
            ),
        ] {
            let config = ClientConfig {
                client_id: "desktop".into(),
                client_secret: None,
            };
            let reg = Registration::new(cloud, &config).unwrap();
            let tokens = Tokens {
                access: String::new(),
                refresh: String::new(),
                expires: 0,
                scope: scope.map(str::to_owned),
            };
            assert_eq!(tokens.can_edit_calendar(cloud), editable);
            let fresh = Tokens {
                scope: Some(reg.scope.to_string()),
                ..tokens
            };
            assert!(fresh.can_edit_calendar(cloud));
        }
    }
}
