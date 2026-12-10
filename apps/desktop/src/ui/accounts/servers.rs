//! IMAP/SMTP server settings: a compact read-only summary on the password step, and the full
//! editor that shows the incoming or the outgoing server on a tab.
use super::super::components::*;
use super::{FIELD_GAP, SLIDERS, intro};
use crate::{i18n::Label as L, state::State};
use rune::{El, TextStyle, col, el, icon, row};

glyph!(CHECK, "M4 12l5 5L20 6");

/// Port column width: five digits plus the input's 12 pt insets.
const PORT_W: f32 = 84.;
const TAG: TextStyle = TextStyle::new(11., 650.).tracking(0.4);

fn security_name(starttls: bool) -> &'static str {
    if starttls { "STARTTLS" } else { "TLS" }
}

/// Discovered servers on one quiet inset with an icon-led "edit" action.
pub fn summary(s: &State, p: Palette) -> El {
    let login = &s.login;
    let line = |tag: &str, host: &str, port: &str, starttls: bool| {
        row()
            .gap(10.)
            .center_y()
            .child(row().w(38.).child(label(tag, TAG, p.faint)))
            .child(
                label(format!("{host}:{port}"), FIGURE, p.ink)
                    .truncate_middle()
                    .shrink()
                    .min_w(0.),
            )
            .child(el().grow(1.))
            .child(label(security_name(starttls), FIGURE, p.muted))
    };
    row()
        .w_full()
        .pl(12.)
        .pr(4.)
        .py(6.)
        .gap(8.)
        .center_y()
        .radius(8.)
        .border(1., p.rule)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(4.)
                .py(4.)
                .child(line(
                    "IMAP",
                    &login.incoming.text,
                    &login.imap_port.text,
                    login.imap_starttls,
                ))
                .child(line(
                    "SMTP",
                    &login.outgoing.text,
                    &login.smtp_port.text,
                    login.smtp_starttls,
                )),
        )
        .child(el().w(1.).h(28.).fill(p.rule))
        .child(icon_button(p, "settings", L::Settings, &SLIDERS, |s| {
            s.screen = crate::state::Screen::Servers
        }))
}

pub fn form(s: &State, p: Palette) -> El {
    let incoming = section(
        p,
        L::Incoming,
        "imap-security",
        s.login.imap_starttls,
        |s, starttls| {
            s.login.imap_starttls = starttls;
            if !s.login.bridge_setup {
                s.login.imap_port = rune::TextEdit::new(if starttls { "143" } else { "993" });
            }
        },
    )
    .child(host_port(
        p,
        field!(s, p, "imap-host", "imap.example.com", login.incoming),
        field!(s, p, "imap-port", "993", login.imap_port),
    ))
    .child(form_row(
        p,
        L::Login.get(),
        field!(s, p, "imap-user", L::UseEmail.get(), login.username),
    ))
    .child(form_row(
        p,
        L::Password.get(),
        field!(s, p, "imap-password", L::Password.get(), login.password),
    ));

    let mut outgoing = section(
        p,
        L::Outgoing,
        "smtp-security",
        s.login.smtp_starttls,
        |s, starttls| {
            s.login.smtp_starttls = starttls;
            if !s.login.bridge_setup {
                s.login.smtp_port = rune::TextEdit::new(if starttls { "587" } else { "465" });
            }
        },
    )
    .child(host_port(
        p,
        field!(s, p, "smtp-host", "smtp.example.com", login.outgoing),
        field!(s, p, "smtp-port", "587", login.smtp_port),
    ))
    .child(form_row(
        p,
        L::Login.get(),
        field!(s, p, "smtp-user", L::UseEmail.get(), login.smtp_user),
    ));
    outgoing = outgoing.child(same_password(s, p));
    if !s.login.same {
        outgoing = outgoing.child(form_row(
            p,
            L::Password.get(),
            field!(
                s,
                p,
                "smtp-password",
                L::Password.get(),
                login.smtp_password
            ),
        ));
    }

    let server = if s.login.outgoing_tab {
        outgoing
    } else {
        incoming
    };
    col()
        .gap(20.)
        .child(intro(p, L::Other.get(), Some(L::OtherHint.get())))
        .child(form_row(
            p,
            L::Email.get(),
            field!(s, p, "email", "you@example.com", login.email),
        ))
        .child(col().w_full().gap(16.).child(tabs(s, p)).child(server))
}

/// Incoming and outgoing servers as two equal tabs.
fn tabs(s: &State, p: Palette) -> El {
    let mut strip = row()
        .w_full()
        .role("tablist")
        .gap(2.)
        .padding(3.)
        .radius(9.)
        .fill(p.bg)
        .border(1., p.rule);
    for (outgoing, title, key) in [
        (false, L::IncomingTab, "server-tab-incoming"),
        (true, L::OutgoingTab, "server-tab-outgoing"),
    ] {
        let selected = s.login.outgoing_tab == outgoing;
        let segment = row()
            .w(0.)
            .grow(1.)
            .min_w(0.)
            .min_h(32.)
            .px(10.)
            .center()
            .radius(6.)
            .fill(if selected {
                p.selected
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(if selected { p.selected } else { p.hover })
            .child(
                label(
                    title.get(),
                    TextStyle::new(13., if selected { 650. } else { 500. }),
                    if selected { p.ink } else { p.muted },
                )
                .truncate(),
            );
        strip = strip.child(
            press(segment, key, title.get(), move |s| {
                s.login.outgoing_tab = outgoing
            })
            .role("tab")
            .focus_selected(selected),
        );
    }
    strip
}

/// A server column: titled hairline header with the security choice on the trailing edge.
fn section(p: Palette, title: L, key: &str, starttls: bool, action: fn(&mut State, bool)) -> El {
    col().w_full().min_w(0.).gap(FIELD_GAP).child(
        row()
            .w_full()
            .gap(12.)
            .center_y()
            .child(
                label(L::Encryption.get(), NAV, p.muted)
                    .truncate()
                    .shrink()
                    .min_w(0.),
            )
            .child(el().grow(1.))
            .child(security(p, key, starttls, action).label(title.get())),
    )
}

fn host_port(p: Palette, host: El, port: El) -> El {
    row()
        .w_full()
        .gap(8.)
        .child(form_row(p, L::Host.get(), host).w(0.).grow(1.))
        .child(form_row(p, L::Port.get(), port).w(PORT_W).min_w(PORT_W))
}

/// Checkbox row at control height so it keeps the field rhythm of the neighbouring column.
fn same_password(s: &State, p: Palette) -> El {
    let on = s.login.same;
    press(
        row()
            .min_h(30.)
            .gap(10.)
            .center_y()
            .child(
                row()
                    .size(18., 18.)
                    .radius(5.)
                    .center()
                    .border(1., if on { p.accent } else { p.line })
                    .fill(if on { p.accent } else { p.bg })
                    .child(if on {
                        icon(&CHECK, 13.).color(p.on_accent)
                    } else {
                        el()
                    }),
            )
            .child(label(L::Same.get(), NAV, p.ink).shrink().wrap()),
        "same-password",
        L::Same.get(),
        |s| s.login.same = !s.login.same,
    )
    .role("checkbox")
    .checked(on)
}

/// Two-segment TLS/STARTTLS choice; the selected segment takes the app-wide accent selection.
fn security(p: Palette, key: &str, starttls: bool, action: fn(&mut State, bool)) -> El {
    let mut modes = row()
        .key(key)
        .role("radiogroup")
        .gap(2.)
        .padding(2.)
        .radius(8.)
        .fill(p.bg)
        .border(1., p.rule);
    for mode in [false, true] {
        let title = security_name(mode);
        let selected = starttls == mode;
        let segment = row().h(26.).px(10.).center().radius(6.).child(label(
            title,
            TextStyle::new(12., if selected { 650. } else { 500. }),
            if selected { p.accent } else { p.muted },
        ));
        let segment = if selected {
            segment.fill(p.selected)
        } else {
            segment.hover(p.hover)
        };
        modes = modes.child(
            press(segment, format!("{key}-{title}"), title, move |s| {
                if !selected {
                    action(s, mode)
                }
            })
            .role("radio")
            .checked(selected),
        );
    }
    modes
}
