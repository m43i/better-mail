//! Account setup: one centred card per step (email → provider → credentials → servers).
//!
//! This is the reference form layout for the app. Every control row shares one 38 pt height
//! (`form_input`), labels sit 6 pt above their control (`form_row`), and all control edges share
//! the card's content edges, so nothing is indented by hover padding or nested chrome.
mod servers;

use super::components::*;
use crate::{
    forms::LoginForm,
    i18n::Label as L,
    state::{Screen, State},
};
use mail_engine::{Cloud, discovery::Preset};
use rune::{Color, El, Icon, Image, ImageCache, TextStyle, col, el, icon, row};

glyph!(PREV, "M14.5 6l-6 6 6 6");
glyph!(SLIDERS, "M3 7h8m4 0h6M3 17h3m4 0h11 M13 4v6 M8 14v6");
glyph!(
    KEY,
    "M14.5 4a5.5 5.5 0 1 1-4.9 8L3 18.6V21h3v-2h2v-2h2l1.6-1.6A5.5 5.5 0 0 1 14.5 4 M16 8h.01"
);
glyph!(
    CLOUD,
    "M6 18a4.5 4.5 0 0 1-.7-8.9A6.2 6.2 0 0 1 17 8a5 5 0 1 1 1 10z"
);
glyph!(YAHOO, "M3 7l4 7 4-7 M7 14l-2 5 M17 5l-3 9 M13 18h.01");
glyph!(FAST, "M3 7h17 M4 11h11 M7 15h5 M10 19l9-12");
glyph!(PROTON, "M3 7l9 7 9-7v11H3z M3 7l4-2 5 4 5-4 4 2");
glyph!(SERVER, "M4 4h16v6H4z M4 14h16v6H4z M8 7h.01 M8 17h.01");

/// Step heading: quieter than the app-wide `TITLE` so the card reads as a form, not a poster.
const HEADING_XL: TextStyle = TextStyle::new(22., 680.).lh(28.);
const LEAD: TextStyle = TextStyle::new(14., 420.).lh(20.);
const ACTION: TextStyle = TextStyle::new(14., 600.);
/// Height every control row shares with `form_input`.
const CONTROL_H: f32 = 38.;
/// Card widths: single-column steps, and the two-column server editor.
const CARD_W: f32 = 440.;
const CARD_PAD: f32 = 24.;
/// Space between the blocks of a card (header, intro, form, footer).
const BLOCK_GAP: f32 = 20.;
/// Space between fields inside one form block.
const FIELD_GAP: f32 = 14.;

pub struct ProviderMarks {
    google: Image,
    exchange: Image,
}
impl ProviderMarks {
    pub fn new(waker: rune::Waker) -> Self {
        let cache = ImageCache::new(waker);
        Self {
            google: cache.svg(
                &include_bytes!("../../assets/providers/google.svg")[..],
                24.,
                3.,
            ),
            exchange: cache.svg(
                &include_bytes!("../../assets/providers/exchange.svg")[..],
                26.,
                3.,
            ),
        }
    }
}
fn logo(image: Option<&Image>, width: f32, height: f32) -> El {
    let element = el().size(width, height);
    if let Some(image) = image {
        element.pixels(image.pixels())
    } else {
        element
    }
}
/// Provider mark on a quiet square tile, so SVG logos and the generic glyph share one footprint.
fn tile(p: Palette, mark: El, size: f32) -> El {
    row()
        .size(size, size)
        .radius((size * 0.26).round())
        .center()
        .fill(p.bg)
        .border(1., p.rule)
        .child(mark)
}

pub fn accounts(s: &State, p: Palette) -> El {
    let mut card = col()
        .key("account-card")
        .w_full()
        .max_w(CARD_W)
        .padding(CARD_PAD)
        .gap(BLOCK_GAP)
        .radius(14.)
        .border(1., p.rule)
        .fill(p.card)
        .child(header(s, p));
    card = match s.screen {
        Screen::Password => password_step(card, s, p),
        Screen::Preset(preset) => {
            card.child(intro(p, preset.name(), None))
                .child(email_input(s, p, move |s| s.start_preset(preset)))
        }
        Screen::Servers => card.child(servers::form(s, p)),
        Screen::OAuth(cloud) => oauth_step(card, s, p, cloud),
        Screen::Ews => ews_step(card, s, p),
        _ => email_step(card, s, p),
    };
    if s.busy.is_some() || !s.notice.is_empty() {
        card = card.child(notice(s, p));
    }
    if let Some(action) = footer_action(s, p) {
        let busy = s.busy.is_some();
        let action = action.disabled(busy).opacity(if busy { 0.55 } else { 1. });
        card = card.child(footer(p, action));
    }
    col()
        .key("onboarding")
        .w_full()
        .h_full()
        .padding(16.)
        .center()
        .fill(p.bg)
        .child(scroll(card))
}

/// Leading back chevron, brand, and a trailing close only when setup can be dismissed.
fn header(s: &State, p: Palette) -> El {
    let mut header = row().h(32.).gap(4.).center_y();
    if s.screen != Screen::Accounts {
        // Back leads, as in every navigation stack; the -8 pt pull puts the chevron's
        // stroke on the content edge instead of the button's hover inset.
        header = header.child(icon_button(p, "back", L::Back, &PREV, State::back_to_email).ml(-8.));
    }
    header = header.child(brand(p)).child(el().grow(1.));
    if s.screen == Screen::Accounts && (s.active.is_some() || s.settings.connecting) {
        // Dismissing setup is a close, which trails.
        header = header.child(
            icon_button(p, "cancel", L::Cancel, &CLOSE, |s| {
                if s.settings.connecting {
                    s.cancel_settings_setup();
                } else {
                    s.login = LoginForm::default();
                    s.screen = Screen::Mail;
                }
                s.notice.clear();
            })
            .mr(-8.),
        );
    }
    header
}

/// Heading plus an optional one-line explanation.
fn intro(p: Palette, title: &str, lead: Option<&str>) -> El {
    let block = col().gap(6.).child(label(title, HEADING_XL, p.ink).wrap());
    match lead {
        Some(lead) => block.child(label(lead, LEAD, p.muted).wrap()),
        None => block,
    }
}

/// Provider identity: mark tile, provider name and the address being connected.
fn identity(p: Palette, mark: El, name: &str, email: &str) -> El {
    row().gap(14.).center_y().child(tile(p, mark, 44.)).child(
        col()
            .grow(1.)
            .min_w(0.)
            .gap(2.)
            .child(label(name, HEADING_XL, p.ink).truncate())
            .child(label(email, LEAD, p.muted).truncate()),
    )
}

fn email_step(card: El, s: &State, p: Palette) -> El {
    let missing = s.login.manual_open
        && s.login.undiscovered_email.as_deref() == Some(s.login.email.text.trim());
    let looking = s
        .login
        .discovery_request
        .as_ref()
        .is_some_and(|(_, address)| address == s.login.email.text.trim());
    let lead = if looking {
        L::Discovering
    } else if missing {
        L::ProviderMissing
    } else {
        L::FindProvider
    };
    card.child(intro(p, L::EnterMail.get(), Some(lead.get())))
        .child(email_input(s, p, State::discover))
        .child(manual_setup(s, p))
}

fn email_input(s: &State, p: Palette, submit: impl Fn(&mut State) + Copy + 'static) -> El {
    col()
        .gap(6.)
        .child(label(L::Email.get(), META, p.muted))
        .child(
            row()
                .gap(8.)
                .child(
                    field!(s, p, "setup-email", "you@example.com", login.email)
                        .label(L::Email.get())
                        .w(0.)
                        .grow(1.)
                        .autofocus()
                        .on_submit(move |s: &mut State, _| submit(s)),
                )
                .child(submit_icon(p, "continue", L::Continue, &ARROW, submit).default_button()),
        )
}

fn password_step(card: El, s: &State, p: Palette) -> El {
    let mut card = card.child(identity(
        p,
        icon(&MAIL, 22.).color(p.accent),
        &s.login.provider_name,
        &s.login.email.text,
    ));
    if s.login.apple {
        card = card.child(hint(
            p,
            L::ApplePassword.get(),
            Some(link(p, "apple-password", L::AppleManage, |s| {
                if let Err(err) = webbrowser::open("https://account.apple.com/") {
                    s.notice = err.to_string();
                }
            })),
        ));
    } else if s.login.bridge_setup {
        let cert = if s.login.bridge_certificate.is_some() {
            L::BridgeCertReady
        } else {
            L::BridgeCertificate
        };
        card = card.child(hint(
            p,
            L::BridgeHint.get(),
            Some(link(
                p,
                "bridge-cert",
                cert,
                State::choose_bridge_certificate,
            )),
        ));
    } else if s.login.provider_name == Preset::Yahoo.name()
        || s.login.provider_name == Preset::Fastmail.name()
    {
        card = card.child(hint(p, L::AppPassword.get(), None));
    }
    let form = col().gap(FIELD_GAP).child(form_row(
        p,
        L::Password.get(),
        field!(s, p, "account-password", L::Password.get(), login.password)
            .autofocus()
            .on_submit(|s: &mut State, _| s.add_imap()),
    ));
    card.child(form.child(servers::summary(s, p)))
}

fn oauth_step(card: El, s: &State, p: Palette, cloud: Cloud) -> El {
    let google = cloud == Cloud::Google;
    let mark = if google {
        logo(s.marks.as_ref().map(|m| &m.google), 26., 26.)
    } else {
        logo(s.marks.as_ref().map(|m| &m.exchange), 28., 25.)
    };
    let name = if google { L::Google } else { L::Microsoft };
    let detail = if s.login.email.text.trim().is_empty() {
        if google {
            L::GoogleHint.get()
        } else {
            L::MicrosoftHint.get()
        }
    } else {
        &s.login.email.text
    };
    let card = card.child(identity(p, mark, name.get(), detail));
    if mail_engine::ClientConfig::from_env(cloud).is_some() {
        return card;
    }
    let lead = if google {
        L::OAuthGoogle
    } else {
        L::OAuthMicrosoft
    };
    let mut form = col().gap(FIELD_GAP).child(form_row(
        p,
        L::ClientID.get(),
        field!(s, p, "client-id", L::ClientID.get(), login.client_id).autofocus(),
    ));
    if google {
        form = form.child(form_row(
            p,
            L::ClientSecret.get(),
            field!(
                s,
                p,
                "client-secret",
                L::ClientSecret.get(),
                login.client_secret
            ),
        ));
    }
    card.child(hint(p, lead.get(), None)).child(form)
}

fn ews_step(card: El, s: &State, p: Palette) -> El {
    card.child(intro(p, L::Ews.get(), Some(L::EwsHint.get())))
        .child(
            col()
                .gap(FIELD_GAP)
                .child(form_row(
                    p,
                    L::Email.get(),
                    field!(s, p, "ews-email", "you@example.com", login.email),
                ))
                .child(form_row(
                    p,
                    L::Host.get(),
                    field!(
                        s,
                        p,
                        "ews-url",
                        "https://host/EWS/Exchange.asmx",
                        login.ews_url
                    )
                    .help("https://mail.example.com/EWS/Exchange.asmx"),
                ))
                .child(form_row(
                    p,
                    L::Login.get(),
                    field!(s, p, "ews-username", L::UseEmail.get(), login.username),
                ))
                .child(form_row(
                    p,
                    L::Password.get(),
                    field!(s, p, "ews-password", L::Password.get(), login.password),
                )),
        )
}

fn manual_setup(s: &State, p: Palette) -> El {
    let open = s.login.manual_open;
    let toggle = press(
        row()
            .w_full()
            .min_h(36.)
            .gap(8.)
            .center_y()
            .radius(5.)
            .hover(p.hover)
            .child(icon(if open { &DOWN } else { &ARROW }, 16.).color(p.muted))
            .child(label(L::ManualSetup.get(), ACTION, p.ink)),
        "manual-setup",
        L::ManualSetup.get(),
        State::toggle_manual_setup,
    )
    .expanded(open)
    .press_on_return()
    .controls("manual-setup-list");
    let section = col()
        .w_full()
        .gap(6.)
        .pt(8.)
        .border_sides([1., 0., 0., 0.], p.rule)
        .child(toggle);
    if !open {
        return section;
    }
    let marks = s.marks.as_ref();
    let exchange = || logo(marks.map(|m| &m.exchange), 24., 21.);
    let mut cards = vec![
        provider(
            p,
            "google",
            L::Google,
            L::GoogleHint,
            logo(marks.map(|m| &m.google), 22., 22.),
            Screen::OAuth(Cloud::Google),
        ),
        provider(
            p,
            "exchange",
            L::Microsoft,
            L::MicrosoftHint,
            exchange(),
            Screen::OAuth(Cloud::Microsoft),
        ),
        provider(
            p,
            "icloud",
            L::ICloud,
            L::ApplePassword,
            icon(&CLOUD, 22.).color(p.accent),
            Screen::Preset(Preset::ICloud),
        ),
        provider(
            p,
            "yahoo",
            L::Yahoo,
            L::AppPassword,
            icon(&YAHOO, 22.).color(p.ink),
            Screen::Preset(Preset::Yahoo),
        ),
        provider(
            p,
            "fastmail",
            L::Fastmail,
            L::AppPassword,
            icon(&FAST, 22.).color(p.accent),
            Screen::Preset(Preset::Fastmail),
        ),
        provider(p, "ews", L::Ews, L::EwsHint, exchange(), Screen::Ews),
    ];
    if s.login.bridge_seen {
        cards.push(provider(
            p,
            "proton-bridge",
            L::ProtonBridge,
            L::BridgeHint,
            icon(&PROTON, 22.).color(p.ink),
            Screen::Preset(Preset::ProtonBridge),
        ));
    }
    cards.push(provider(
        p,
        "imap",
        L::Other,
        L::OtherHint,
        icon(&SERVER, 22.).color(p.muted),
        Screen::Servers,
    ));
    let mut options = col().w_full().gap(6.).padding(4.);
    let mut cards = cards.into_iter();
    while let Some(left) = cards.next() {
        let mut line = row().w_full().gap(8.).child(left);
        if let Some(right) = cards.next() {
            line = line.child(right);
        }
        options = options.child(line);
    }
    super::select::float(
        super::select::popover(
            "manual-setup",
            rune::Align::Start,
            CARD_W - 2. * CARD_PAD,
            options,
            p,
            None,
            |s| s.login.manual_open = false,
        )
        .label(L::ManualSetup.get())
        .focus_group(),
    );
    section
}
fn provider(p: Palette, key: &str, title: L, hint: L, mark: El, screen: Screen) -> El {
    press(
        row()
            .w(0.)
            .min_w(0.)
            .grow(1.)
            .min_h(50.)
            .px(10.)
            .py(8.)
            .gap(8.)
            .center_y()
            .radius(8.)
            .border(1., p.line)
            .fill(p.bg)
            .hover(p.hover)
            .focus_fill(p.selected)
            .press(p.line.alpha(0.4))
            .child(mark)
            .child(label(title.get(), NAV_ON, p.ink).grow(1.).min_w(0.).wrap()),
        key,
        title.get(),
        move |s| s.select_provider(screen),
    )
    .help(hint.get())
}

/// Secondary guidance in a quiet inset with a leading key glyph; optional inline link below.
fn hint(p: Palette, text: &str, action: Option<El>) -> El {
    let mut body = col()
        .grow(1.)
        .min_w(0.)
        .gap(4.)
        .child(label(text, LEAD, p.ink).wrap());
    if let Some(action) = action {
        body = body.child(action);
    }
    row()
        .w_full()
        .px(12.)
        .py(10.)
        .gap(10.)
        .radius(8.)
        .fill(p.bg)
        .child(
            row()
                .h(20.)
                .center_y()
                .child(icon(&KEY, 16.).color(p.muted)),
        )
        .child(body)
}

/// Accent text action without padding, so its text sits on the content edge.
fn link(p: Palette, key: &str, name: L, action: impl Fn(&mut State) + 'static) -> El {
    press(
        row().min_h(24.).center_y().child(
            label(name.get(), TextStyle::new(13., 550.).lh(18.), p.accent)
                .wrap()
                .shrink(),
        ),
        key,
        name.get(),
        action,
    )
}

/// Every half of a two-up field row: at least 150 pt, otherwise it wraps to full width.
/// 38 pt accent square that sits flush with a `form_input`.
fn submit_icon(
    p: Palette,
    key: &str,
    name: L,
    glyph: &'static Icon,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .size(CONTROL_H, CONTROL_H)
            .radius(7.)
            .center()
            .fill(p.accent)
            .hover(p.accent.mix(Color::WHITE, 0.1))
            .press(Color::BLACK.alpha(0.1))
            .child(icon(glyph, 18.).color(p.on_accent)),
        key,
        name.get(),
        action,
    )
    .help(name.get())
}

/// Primary text action at control height: the step's single filled button.
fn primary(p: Palette, key: &str, name: L, action: impl Fn(&mut State) + 'static) -> El {
    let fill = p.accent;
    press(
        row()
            .h(CONTROL_H)
            .px(16.)
            .gap(8.)
            .center()
            .radius(7.)
            .fill(fill)
            .hover(fill.mix(Color::WHITE, 0.1))
            .press(Color::BLACK.alpha(0.1))
            .child(label(name.get(), ACTION, p.on_accent)),
        key,
        name.get(),
        action,
    )
    .default_button()
}

fn footer_action(s: &State, p: Palette) -> Option<El> {
    Some(match s.screen {
        Screen::Password | Screen::Servers => primary(p, "connect", L::Connect, State::add_imap),
        Screen::Ews => primary(p, "connect", L::Connect, State::add_ews),
        Screen::OAuth(cloud) => {
            let env = mail_engine::ClientConfig::from_env(cloud);
            primary(p, "authorize", L::SignIn, move |s| {
                let config = match &env {
                    Some(client) => mail_engine::ClientConfig {
                        client_id: client.client_id.clone(),
                        client_secret: client.client_secret.clone(),
                    },
                    None => {
                        let secret = s.login.client_secret.text.trim();
                        mail_engine::ClientConfig {
                            client_id: s.login.client_id.text.trim().into(),
                            client_secret: (!secret.is_empty() && cloud == Cloud::Google)
                                .then(|| secret.into()),
                        }
                    }
                };
                s.authorize(cloud, config);
            })
        }
        _ => return None,
    })
}

/// Hairline, then "another provider" on the leading edge and the primary action trailing.
/// The link wraps rather than the row, so the primary action never leaves the trailing edge.
fn footer(p: Palette, action: El) -> El {
    col()
        .gap(16.)
        .child(el().h(1.).w_full().fill(p.rule))
        .child(
            row()
                .gap(12.)
                .center_y()
                .child(
                    link(
                        p,
                        "other-provider",
                        L::OtherProvider,
                        State::choose_another_provider,
                    )
                    .grow(1.)
                    .shrink()
                    .min_w(0.),
                )
                .child(action),
        )
}
