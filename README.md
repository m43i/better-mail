<div align="center">

<img src="apps/desktop/assets/icon.svg" width="96" alt="">

# Better Mail

**A mail client for Linux, macOS and Windows, built around several accounts side by side.**

[![CI](https://github.com/m43i/better-mail/actions/workflows/ci.yml/badge.svg)](https://github.com/m43i/better-mail/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/m43i/better-mail?include_prereleases)](https://github.com/m43i/better-mail/releases/latest)

![Better Mail: Focus, the mail that needs you, and the day overview](docs/desktop.png)

</div>

## What it does

- **Every account at once.** IMAP and SMTP, Gmail, Microsoft 365 and Outlook.com, Exchange Server,
  iCloud and Fastmail in one window. Start with an address; Better Mail finds the servers and the
  sign-in. **Focus** opens on what still needs you (returned, unread, starred and set-aside mail from
  every account); **Inboxes** shows every account newest first. Google and Microsoft sign-in use an
  OAuth client of your own (see [Sign-in with Google and Microsoft](#sign-in-with-google-and-microsoft))
  unless your build carries one.
- **Your mail, sorted by you.** Conversations are yours to title and group. **Reply later** and
  **Set aside** hold what's waiting and bring it back to the inbox when you choose. Use account
  folders for newsletters and receipts. The **Screener** asks before a new sender reaches the inbox.
  Tags and filing rules do the rest, and **Power through** steps through what's new, with archive,
  delete, move and later one key away. Conversations, piles, screening, filing rules and tags stay
  on your computer and leave your server as it is.
- **Search across views.** Press Ctrl+K or ⌘K to find saved mail, contacts, appointments, folders
  reminders and tags from any view. Choose a section to narrow results or use the sliders for detailed mail filters.
- **Calendar and contacts.** Your accounts' calendars and address books next to your mail, with
  invitations you can send and answer, guest replies, appointment alerts and one-click meeting links.
- **Notifications.** Mail stays quiet while you’re looking at the receiving inbox. Other views show
  an in-app banner. Enable desktop notifications in Settings to get new mail alerts while you’re
  away. Calendar and reminder alerts use the operating system in every view.
- **Reminders.** Create colored lists, set priorities and due dates, and check off subtasks.
  Choose **New reminder** from a message’s More menu to link a follow-up to that message.
  Scheduled reminders also appear in Calendar. Lists stay on this device. Local alerts work while
  Better Mail is running, including in the tray. On supported desktops you can complete a reminder
  or snooze it for ten minutes directly from the notification.
- **Mail as it was designed.** A designed newsletter is drawn as authored; everything else reads in
  the app's theme. Remote images load only when you allow them.
- **Offline and fast to search.** Every folder downloads in the background into a local index, so
  mail opens at once and search covers all of it, with or without a connection.
- **Fast and native.** Rust from the network to the pixels, rendered on the GPU with
  [Rune](https://github.com/anomalyco/rune). It keeps running in the tray when you close the window,
  can be your default mail app, and comes in English, German and French with themes of your own.

## Install

> [!NOTE]
> Better Mail has no stable release yet. Until the first one, build it from source as described
> under [Develop](#develop), or take a pre-release from
> [Releases](https://github.com/m43i/better-mail/releases); the commands below work from then on.

Everything comes from the latest release on
[Releases](https://github.com/m43i/better-mail/releases/latest). On macOS and Windows, download the
disk image or the installer below. On Linux, copy the line for your system into a terminal, or
download the files by hand. Linux packages come for x86_64 and ARM (aarch64); the commands pick the
right one. They need glibc 2.39 or newer: Ubuntu 24.04, Debian 13, Fedora 40 or later.

### Linux

**Debian, Ubuntu, Linux Mint, Pop!\_OS**

```sh
curl -fLo /tmp/better-mail.deb "https://github.com/m43i/better-mail/releases/latest/download/better-mail-linux-$(uname -m).deb" && sudo apt install -y /tmp/better-mail.deb
```

**Fedora**

```sh
sudo dnf install -y "https://github.com/m43i/better-mail/releases/latest/download/better-mail-linux-$(uname -m).rpm"
```

**Arch Linux, Manjaro, EndeavourOS**

```sh
curl -fLo /tmp/better-mail.pkg.tar.zst "https://github.com/m43i/better-mail/releases/latest/download/better-mail-linux-$(uname -m).pkg.tar.zst" && sudo pacman -U --noconfirm /tmp/better-mail.pkg.tar.zst
```

Or build the package yourself from the release's `PKGBUILD`:

```sh
mkdir -p ~/.cache/better-mail && cd ~/.cache/better-mail && curl -fLO https://github.com/m43i/better-mail/releases/latest/download/PKGBUILD && makepkg -si
```

**openSUSE and any other distribution: AppImage**

```sh
mkdir -p ~/.local/bin && curl -fLo ~/.local/bin/better-mail "https://github.com/m43i/better-mail/releases/latest/download/better-mail-linux-$(uname -m).AppImage" && chmod +x ~/.local/bin/better-mail && ~/.local/bin/better-mail
```

AppImages need FUSE 2 (`libfuse2`, called `fuse2` or `fuse-libs` on some distributions). Without it,
start it with `--appimage-extract-and-run`. The release's `better-mail-linux-x86_64.tar.gz` and
`better-mail-linux-aarch64.tar.gz` hold the plain binary with its desktop entry and icon.

### macOS (Apple silicon)

Download
[`better-mail-macos-arm64.dmg`](https://github.com/m43i/better-mail/releases/latest/download/better-mail-macos-arm64.dmg),
open it and drag Better Mail to Applications. A release that isn't signed with an Apple Developer
ID and notarized is blocked the first time you open it: open **System Settings → Privacy &
Security**, scroll down to the message about Better Mail, choose **Open Anyway** and confirm with
**Open**. You only do this once per version.

### Windows (x64)

Download and run
[`better-mail-windows-x86_64-setup.exe`](https://github.com/m43i/better-mail/releases/latest/download/better-mail-windows-x86_64-setup.exe).
It installs for your user only (no administrator rights needed), adds Better Mail to the Start menu,
registers it for `mailto:` links and appears in **Settings → Apps** to uninstall. Windows may show a
SmartScreen warning for an unsigned release: choose **More info**, then **Run anyway**. Prefer no
installer? The release's `better-mail-windows-x86_64.zip` holds the same app to unpack anywhere you
can write.

### Updating and removing

Install a newer release the same way as the first to update; your accounts, mail and settings stay
where they are. To remove the app, uninstall the package (`sudo apt remove better-mail`,
`sudo dnf remove better-mail`, `sudo pacman -R better-mail`, or `sudo pacman -R better-mail-bin`
after a `PKGBUILD` install), delete the AppImage or the app in Applications, or on Windows uninstall
it in **Settings → Apps**.

## Develop

You need [Bun](https://bun.sh) and [rustup](https://rustup.rs); the pinned Rust toolchain installs
itself. On Linux, also a C and C++ compiler (for the bundled HTML renderer) and the development
packages for `curl`, `openssl`, `dbus`, `wayland`, `libxkbcommon` and `alsa`. On Debian or Ubuntu:

```sh
sudo apt install build-essential pkg-config libcurl4-openssl-dev libssl-dev libdbus-1-dev \
  libwayland-dev libxkbcommon-dev libasound2-dev
```

```sh
bun install
bun run dev:desktop    # run the desktop app (dev is an alias)
bun run test           # Rust workspace tests
bun run lint           # clippy, formatting and the third-party list
bun run format         # rustfmt
bun run build          # debug build (dev profile)
bun run build:release  # what ships: optimized, thin LTO
bun run build:quick    # optimized without LTO, to try near-release speed
bun run build:perf     # build:quick with line info, for profilers
```

To look at the UI without a window, render a scene to a PNG:
`cargo run -p better-mail-desktop -- --snap shot.png --scene calendar`. The scenes are listed in
`apps/desktop/src/main.rs`. Tests against live servers are ignored by default:
`cargo test -p <crate> -- --ignored`.

Architecture decisions are in [docs/adr](docs/adr/README.md), terms in
[docs/glossary.md](docs/glossary.md), and working conventions in [AGENTS.md](AGENTS.md).

```
apps/desktop            the desktop app (Rust, Rune UI)
packages/mail-core      the protocol-neutral model: letters, mailboxes, outboxes, calendars
packages/mail-engine    routing to providers, the SQLite cache, search, filing and tags
packages/mail-imap …    providers: IMAP, SMTP, Gmail, Exchange, CalDAV, OAuth, discovery
packages/mail-maps      the maps of appointment places
packages/litehtml       the vendored HTML renderer for designed letters
packaging/              icons, desktop entry and the per-platform packaging
scripts/                Bun and Python scripts
```

### Sign-in with Google and Microsoft

Gmail and Microsoft 365 sign in through OAuth, which needs a client registered with Google or
Microsoft. A build made with `BETTER_MAIL_GOOGLE_CLIENT_ID` and `BETTER_MAIL_GOOGLE_CLIENT_SECRET`
(a Google desktop client) or `BETTER_MAIL_MICROSOFT_CLIENT_ID` (a Microsoft Entra application) in
its environment carries them; the same variables at runtime override them. Without one, the
sign-in step asks for your own client ID (and, for Google, its secret).

### Releasing

In **Actions → Release → Run workflow**, enter the version (like `0.2.0`, or `0.2.0-rc.1` for a
pre-release). The workflow sets it in `Cargo.toml` through a pull request it merges into `main`,
tests the commit (unless the same code already passed CI there), builds every package, and
publishes them under the tag `v0.2.0` with checksums and generated notes. A failed run leaves no
tag behind, so you can start it again with the same version. If `main`'s rules require more review
or checks than the workflow can give, set the version in a pull request first and run the workflow
with it.

Pushing a tag works too, once `Cargo.toml` carries its version:

```sh
git tag v0.2.0 && git push origin v0.2.0
```

Releases are signed with whatever the repository has set up, and build as before without it: a
Developer ID (and notarization) for macOS, a signtool certificate for Windows. The secrets are
listed in `.github/workflows/release.yml`.

### Privacy

Better Mail has no telemetry and collects nothing for the project. It connects only to what you
choose:

- the mail, calendar and contact servers of your accounts, and the sign-in servers they point it to;
- while setting up an account whose provider it doesn't recognize, Thunderbird's autoconfiguration
  service and your domain's own servers, which learn the address's domain;
- on Linux and macOS, with maps shown (on by default; the calendar's options turn them off),
  OpenStreetMap's Nominatim, which learns an appointment's location when you open its details, and
  OpenFreeMap for the map tiles;
- images in letters you allow, and links you open.

Your mail, its index and your conversations, piles and tags stay on your computer. Passwords and
sign-in tokens are encrypted in its local database, with each account's key in your system's
keychain.

## Third-party software

The third-party libraries and assets the app ships, with their licenses, are listed in the app under
**Settings → Info**.
