<img src="assets/icon.svg" width="64" height="64" alt="">

# Better Mail

Better Mail is a native Rust and Rune desktop client. **All inboxes** shows conversations from every account in one newest-first list. Each row identifies the receiving account. Open **Sent** or **Drafts** in the mail sidebar to see those messages across accounts. Expand an account to browse its server folders. Folder inventories refresh automatically at the configured interval. Message history loads as you browse. The rail switches between Mail, Calendar and Contacts.

The native reader displays headings, lists, quotations, links and embedded email images. Original attachments can be saved from the reader.

The footer of the message list reports mail checks. While inboxes refresh it shows how many accounts have finished and a progress bar. Afterwards it shows the last successful update. On narrow windows the same status stays visible while reading a message.

![Unified inbox and conversation reader with two connected accounts](docs/desktop.png)

## Organize your inbox

Right-click a message in the list or reader to mark it read, star it, move it to a folder, file its conversation or send it to the trash. A sender address also gives you shortcuts to Contacts and a new filing rule for that sender. The Menu key and Shift+F10 open the same menu on the focused row. Right-click a link to open it or copy its address.

- Open a message and choose **Reply later** to take it out of the unified inbox until you have time to answer. **Set aside** keeps material you want to refer to. Both views live in the sidebar. Use **Return to inbox** to bring a conversation back.
- Open **Organize conversation → Move message**, search by title, sender or account, select a destination, then choose **Move message**. Any indexed conversation can receive a message, including one from another account. Expand its member list to read or reply to a particular message.
- Use **Rename for me** to give a conversation a private title. You can also merge whole conversations or split an individual message back out. The original messages, subjects and recipients stay attached to their own accounts.

**Settings → Advanced → Filing rules** can send newly indexed inbox conversations to Reply Later, Set Aside, Feed or Paper Trail. A rule can also apply several conversation tags or apply tags alone. Match the sender’s address or domain, a To address, the subject, or the full message body. Each condition supports contains, equals, starts with and ends with, including their negative forms. Matching ignores case. Combine conditions with **AND** inside a group and add **OR** groups for alternatives. Scope a rule to one account or all accounts. Body conditions wait for the full text when it is unavailable and are retried when the message is indexed again. The first matching enabled rule in the list wins. Moving a conversation back to the inbox manually takes precedence on future refreshes and replies. Rules act on this device. [Filing rules in Settings](docs/filing-rules.png) · [Rule editor](docs/filing-rule-editor.png).

## Screen senders and power through new mail

Turn on **Screen new senders** for an account in **Settings → Reading**. From then on, a conversation started by someone you have not heard from waits in the **Screener**. Saved contacts, your own addresses and senders already in your indexed mail skip it, and mail received before you opted in stays in the inbox. Open a waiting message and choose **Inbox**, **Feed**, **Paper Trail** or **Screen out**. The choice applies to that sender's existing conversations and to new ones in every account. The next waiting message opens.

Better Mail never deletes, moves or answers screened mail on the server. Screened-out mail stays under **Screened out** in the Screener header, where you can screen a sender back in. Turning screening off returns that account's waiting conversations to the inbox. Screened and routed mail does not raise new-mail alerts.

**Feed** collects newsletters and **Paper Trail** collects receipts and confirmations. To change where a sender's mail goes, right-click a message and open **Sender’s mail goes to**. Reply Later and Set Aside keep the conversations you filed there. Filing rules run before sender choices.

The bolt in the All inboxes header starts **Power through new**. It opens the unread messages in the current inbox results, newest first, including older unread replies inside collapsed conversations. **Next** (J or →) marks it read, **Skip** (S) keeps it unread, and the reader's Reply later (L) and Set aside (A) buttons file it and move on. Archiving a message also advances after the provider confirms the change. Esc or the close button stops. Opening another message also ends the session.

![A first-time sender waiting in the Screener](docs/screener.png)

[Power through new](docs/power-through.png)

**Compose** opens a draft in the bottom-right corner. Minimize it and start another message. Minimized drafts sit side by side at the bottom of the window. Select a subject to restore its editor, or maximize the editor to 90% of the window. Choose the sender in the composer. Replies start from the receiving account. The formatting control adds bold, italic and links. Recipients receive an HTML version and a plain-text alternative. Edits autosave locally. Choose **Save as draft** or **Delete** when closing the composer. Escape returns to editing. To, Cc and Bcc suggest matching contacts as you type.

## Settings

The gear at the bottom of the right rail opens settings from Mail, Calendar or Contacts. **Accounts** connects new mailboxes. Open the folder control beside an account to choose where **Save as draft** files mail and whether Delete moves a message to Trash, archives it, or asks before permanently deleting it. Draft autosave stays on this device. Explicit saves can also use the provider’s Drafts folder or a chosen IMAP or Exchange folder. Gmail requires additional consent for permanent deletion. IMAP requires UIDPLUS or IMAP4rev2 for server draft replacement and permanent deletion. **General** controls the interface language and automatic mail checks. **Reading** controls conversation grouping, previews, row density and whether opening a message marks it as read. **Composing** sets the sending account, Undo Send window, blind copies to yourself, preferred reply mode and quoted text. **Signatures** keeps separate text for each account.

**Keep running in the system tray** is enabled by default in General. Close the window to keep checking all accounts at the chosen interval. The tray menu can reopen the same window, check for mail immediately or quit Better Mail. Closing the window exits when there is no tray host or when this preference is off.

**Notifications** can announce new mail with an optional sender and subject. **Privacy** controls the confirmation before opening email links. **Info** shows the app version and the bundled third-party license inventory.

**Appearance** supports system, light and dark modes. Choose a theme independently for each mode, duplicate a preset, edit individual colors or import CSS. On Omarchy, selecting the desktop palette follows live theme changes. The theme editor and presets are adapted from [Better Matrix](https://github.com/m43i/better-matrix) under its [MIT license](apps/desktop/src/themes/LICENSE).

[General settings](docs/settings.png) · [Info](docs/settings-info.png) · [Third-party licenses](docs/settings-licenses.png) · [Appearance with the Omarchy palette](docs/appearance.png) · [Composer and Send controls](docs/compose.png)

## Contacts

Open **Contacts** in the rail to search by name or address. Saved contacts and correspondents from indexed mail appear in separate groups. A contact card shows recent conversations and lets you choose which account sends a new message. Use **+** to add a contact or save a suggested correspondent, and the pencil to update a saved address. Contacts are stored on this device.

![Contacts and recent mail for the selected correspondent](docs/contacts.png)

## Search and filter

Press the filter icon next to the search field to combine sender, recipient, subject, account, unread, starred, attachments and received dates. Apply the filters and remove individual chips to broaden the results. You can also type a query such as `from:"Avery Chen" subject:proof is:unread has:attachment after:2026-03-01 before:2026-04-01`. Dates use local time. The start date is included, and the end date is exclusive.

All inboxes searches the connected inboxes in date order. Opening an account folder scopes the same search to that folder. Reply Later and Set Aside search the indexed messages and private titles in each pile. Online free text uses the provider’s message search. Offline searches use indexed headers, private titles and available cached bodies. Load more continues the search from the next page.

## Calendar

Switch between **Day**, **Week**, **Month** and **Year**. Day and week place appointments on a time grid with overlapping events side by side, all-day appointments in a lane across the days they cover and a line at the current time. Month shows times and titles and year highlights days with appointments. Select a date or appointment for details.

Wide windows keep a date navigator beside the grid. Its arrows page through months without moving the grid, and a day opens in the current view. Below it, check or clear a calendar or tag to show or hide its appointments. An appointment stays visible while any of its tags is shown. Narrow windows open the navigator from the button beside the title. On the grid, T returns to today, D, W, M and Y switch the view, J and K step forward and back, and Ctrl+N (⌘N on macOS) starts an appointment. Use **New appointment** to choose an on-device calendar, Google primary calendar or Exchange Online default calendar. You can create, edit and delete appointments on those calendars. iCloud, Fastmail and Exchange Server calendars display appointments read-only.

Use Calendar options to pick visible accounts, choose Sunday or Monday as the first day of the week, hide weekends or show a full 24-hour timeline. Local appointments support notes and daily, weekly or monthly recurrence with an optional end date. Opening an occurrence lets you edit or delete the series.

![Week with the date navigator, tags, an all-day lane and overlapping appointments](docs/calendar.png)

## Tags

Tags are colored names for conversations and appointments. Use **+** beside **Tags** in the mail or calendar sidebar to create one. Right-click a message and open **Tags** to add or remove a tag on its conversation, or use the tag button under the subject in the reader. Open an appointment to tag it. **New tag** in those lists creates a tag and applies it in one step. Select a tag in the mail sidebar to list its conversations from every account and pile. The pencil in Mail or **···** in Calendar renames, recolors or deletes a tag.

Tags are stored on this device. They do not change Gmail labels, Exchange categories, server folders or provider calendars, and they do not sync to other devices. Every occurrence of an on-device series shares its tags. Merged conversations keep the tags of both.

[Conversations with the Editorial tag](docs/tags.png)

## Run the desktop app

Install Bun and Rust via rustup. The repository pins the Rust toolchain and the Rune revision. Linux builds require a C toolchain, pkg-config, OpenSSL and the native graphics and windowing libraries used by Rune. Saving credentials requires an unlocked system credential store (Secret Service on Linux).

```sh
bun install --frozen-lockfile
bun run dev
```

## Connect an account

Enter an email address to discover the provider from known settings, domain mail routing or HTTPS autoconfiguration. You can also expand **Set up manually** and choose Gmail, Exchange Online, iCloud Mail, Yahoo Mail, Fastmail, Exchange Server or IMAP and SMTP. The Proton Mail Bridge card appears while Bridge is running on this computer. Use the credentials shown in Bridge and adjust the local ports if needed. If your system does not already trust Bridge’s certificate, export it from Bridge and choose **Import Bridge certificate** in setup. Select the public `cert.pem`. Better Mail uses it only for that account’s loopback connections. If discovery finds no settings, the same choices open automatically with your address preserved. **Choose another provider** returns to those choices. Manual IMAP and SMTP settings have separate incoming and outgoing tabs.

[Desktop account setup](docs/account-setup.png)

| Account | Authentication and calendar |
| --- | --- |
| iCloud Mail | Supply an Apple app-specific password. Better Mail fills the IMAP and SMTP hosts, ports and usernames and discovers the account’s CalDAV calendars. |
| Fastmail | Use an app password with mail and calendar access. Better Mail fills the server settings and discovers CalDAV calendars. |
| Other IMAP and SMTP accounts | Review the discovered settings or supply both endpoints. SMTP can use its own login. The on-device calendar is available for every account. |
| Gmail and Google Workspace | Sign in with Google in the browser. Enable the Gmail and Google Calendar APIs for the desktop OAuth registration. The app requests mail access and access to read and edit appointments on the primary calendar. |
| Exchange Online | Sign in through Microsoft Entra. Register a mobile and desktop application with the redirect URI `http://localhost` and delegated `User.Read`, `Mail.ReadWrite`, `Mail.Send`, `Calendars.ReadWrite` and `offline_access` permissions. The default Exchange calendar appears in Calendar. |
| Exchange Server | Enter the HTTPS Exchange Web Services endpoint and server credentials. Better Mail uses EWS for mail and the default calendar. |

Set `BETTER_MAIL_GOOGLE_CLIENT_ID`, `BETTER_MAIL_GOOGLE_CLIENT_SECRET` and `BETTER_MAIL_MICROSOFT_CLIENT_ID` when building or launching to distribute browser sign-in with your own registrations. Development builds also accept registration details in setup. Existing cloud accounts can reconnect from the sidebar to grant calendar editing access. Google projects in testing must list the mailbox as a test user.

Account metadata, private organization, drafts and cached messages live in SQLite. Credential records are encrypted with an individual key for each account held in the system keyring.

## Workspace

The desktop UI lives in `apps/desktop`. Other interfaces can use `mail-engine` directly. The shared message types, MIME handling and provider interfaces live in `mail-core`. Protocol adapters, cloud authentication and HTTP transport are separate crates under `packages/`. [Architecture](docs/adr/0001-mail-workspace.md)

## Verification

```sh
bun run lint
bun run test
bun run test:delivery
```

On Linux, `bun run test:tray` exercises the native tray, close, reopen and quit behavior on a private D-Bus session and a headless Sway display. It requires Sway, dbus-python and PyGObject.

The delivery test runs a temporary TLS mail server and exercises two accounts through the engine, including attaching an unrelated delivered message to a conversation, reopening the database and splitting it back out. It requires a Linux host with Java, curl, OpenSSL, Python, D-Bus and gnome-keyring. Headless UI scenes include `mailbox`, `mailbox-syncing`, `settings`, `settings-privacy`, `settings-info`, `settings-licenses`, `appearance`, `servers`, `icloud`, `calendar`, `calendar-week`, `calendar-day`, `calendar-year`, `calendar-navigator`, `calendar-event`, `tag-editor`, `mail-tags`, `compose`, `compose-minimized` and `compose-maximized`. For example, run `target/debug/better-mail --scene mailbox --snap /tmp/mailbox.png` after building.

The account picker includes the original provider SVG artwork. [Google G](https://www.gstatic.com/images/branding/productlogos/googleg/v6/24px.svg) · [Microsoft Exchange artwork and attribution](https://commons.wikimedia.org/wiki/File:Microsoft_Exchange_(2019-present).svg)
