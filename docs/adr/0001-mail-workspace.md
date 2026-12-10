# Desktop and shared mail engine

Bun exposes the repository commands and Turborepo runs Cargo workspace tasks. The native Rune application owns view state, collapsible account folders and composer windows. The core merges inbox pages by receipt time and uses the message date as a fallback. Every mailbox operation carries an account identifier alongside the provider's folder and message identifiers because two accounts can reuse the same remote identifiers.

Client interfaces depend on the blocking Rust `mail-engine` API and execute network, storage and keyring operations on workers. The engine routes requests to a provider, manages authentication and provides cached responses with an explicit warning when a provider is unavailable. The UI can display cached content and identify the affected account independently.

The protocol-neutral model and the `Mailbox` and `Outbox` interfaces live in `mail-core`. IMAP and SMTP implement receiving and submission separately. Gmail uses its REST API. Exchange Online uses Microsoft Graph. Exchange Server uses Exchange Web Services. Only the desktop binary depends on Rune.

Account setup begins with an address. The reusable `mail-discovery` crate resolves provider presets, custom-domain MX records and HTTPS server configuration. The desktop presents the resulting sign-in flow and can override the discovered settings.

A conversation has a local UUID, an optional private title, a filing state and a set of account-scoped message keys. The engine indexes provider conversation IDs and message references as pages arrive. Clients use `Engine::conversations` and `Engine::edit_conversation` to file, rename, split, move or merge. SQLite transactions persist edits across refreshes and keep the original message available through its provider.

`mail_core::calendar::CalendarSource` accepts a date range and returns timed or all-day appointments with an exclusive end. The engine routes calendar reads to Google Calendar, Microsoft Graph, EWS or CalDAV and caches the result per account and range. Local appointments share the same model and have separate engine methods for saving and deletion. The desktop owns the navigation and presentation of these appointments.

Google Calendar and Microsoft Graph also implement `CalendarWriter` for their default calendars. Creates reuse the editor’s request UUID on retries, edits patch changed fields on the selected occurrence, and range-cache revisions keep older in-flight reads separate from a committed change.


Mail search is represented by `mail_core::MailSearch`. Each adapter translates its criteria to the provider’s query format. The engine can also search indexed mail, private conversation titles and cached message bodies.

Sender screening lives in `mail_engine::screener`. Accounts opt in through `Engine::set_screening`, which records the opt-in time. While a message is indexed, a new conversation in an inbox runs through filing rules, then a remembered sender decision, then the Screener. Mail received before the opt-in, saved contacts, the user's own addresses and senders already seen outside the Screener stay in the inbox, as does mail without a date. `Engine::screen_sender` stores a decision for one address and moves conversations that sender started between the inbox, Screener, Feed, Paper Trail and Screened out in the same transaction. Reply Later and Set Aside are left alone. Screening only changes the local pile, so nothing is deleted, moved or answered on a server. Stores created before Feed and Paper Trail rebuild the filing-rule table once to widen its destination constraint and keep rule order.

Tags live in `mail_engine::tags`. A tag has a UUID, a unique name and a named color; interfaces pick the shade for their theme. `Engine::save_tag`, `Engine::delete_tag` and `Engine::set_tag` change tags, and `Engine::tag_book` returns every tag with its assignments for in-memory filtering. A `TagTarget` names a private conversation or an appointment by calendar source and identifier; occurrences of a local series resolve to the series. Merging or relocating a conversation carries its tags, deleting an appointment or account removes its assignments, and nothing is written to a provider, so Gmail labels, Exchange categories and provider calendars stay as they are. Calendar preferences record hidden tags next to hidden calendars.

The local address book and filing rules live in the engine. A rule records whether it has processed an incoming message in the same transaction that indexes the message. User filing decisions take precedence over automatic processing. The Contacts view and composer suggestions share one directory.

Google Calendar and Microsoft Graph implement `CalendarWriter` for their default calendars. The engine routes writes by account, checks the OAuth scope, and invalidates affected cached ranges. Local recurrence is expanded only for the requested interval, retaining the series’ time zone. The desktop stores calendar display preferences through the engine.
