//! Each desktop string has an English, German and French entry at compile time.
use serde::{Deserialize, Serialize};
use std::{cell::Cell, sync::LazyLock};

/// The saved choice stays "system" when the user follows their desktop language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Language {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "fr")]
    French,
}

#[derive(Clone, Copy)]
struct Catalog {
    index: usize,
    dates: chrono::Locale,
}

impl Catalog {
    const ENGLISH: Self = Self {
        index: 0,
        dates: chrono::Locale::en_US,
    };
    const GERMAN: Self = Self {
        index: 1,
        dates: chrono::Locale::de_DE,
    };
    const FRENCH: Self = Self {
        index: 2,
        dates: chrono::Locale::fr_FR,
    };

    fn system(locale: &str) -> Self {
        let locale = locale
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .replace('-', "_");
        let base = match locale
            .split('_')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "de" => Self::GERMAN,
            "fr" => Self::FRENCH,
            "en" => Self::ENGLISH,
            _ => return Self::ENGLISH,
        };
        Self {
            dates: locale.parse().unwrap_or(base.dates),
            ..base
        }
    }
}
static SYSTEM: LazyLock<Catalog> =
    LazyLock::new(|| Catalog::system(&sys_locale::get_locale().unwrap_or_default()));
// Rune renders a window and runs its input handlers on its UI thread. Choosing
// the window's catalog on each frame also isolates independent headless runtimes.
thread_local! { static ACTIVE: Cell<Catalog> = Cell::new(*SYSTEM); }

impl Language {
    pub(crate) fn activate(self) {
        ACTIVE.set(match self {
            Self::System => *SYSTEM,
            Self::English => Catalog::ENGLISH,
            Self::German => Catalog::GERMAN,
            Self::French => Catalog::FRENCH,
        });
    }
}
pub(crate) fn calendar_locale() -> chrono::Locale {
    ACTIVE.get().dates
}
/// The active language as a BCP 47 tag, for services that name places in it.
pub(crate) fn language_tag() -> &'static str {
    ["en", "de", "fr"][ACTIVE.get().index]
}
pub(crate) fn localized(labels: [&'static str; 3]) -> &'static str {
    labels[ACTIVE.get().index]
}

macro_rules! catalog {
    ($($key:ident: $en:literal, $de:literal, $fr:literal;)*)=>{
        #[derive(Clone,Copy)] pub enum Label {$($key),*}
        impl Label {pub fn get(self)->&'static str { match self {$(Self::$key=>localized([$en,$de,$fr])),*} }}
    }
}
catalog! {
    Reminders: "Reminders","Erinnerungen","Rappels";
    MyLists: "My lists","Meine Listen","Mes listes";
    NewList: "New list","Neue Liste","Nouvelle liste";
    EditList: "Edit list","Liste bearbeiten","Modifier la liste";
    RemoveList: "Delete this list? Its reminders will move to Reminders.","Liste löschen? Ihre Einträge werden nach Erinnerungen verschoben.","Supprimer cette liste ? Ses rappels seront déplacés dans Rappels.";
    NewReminder: "New reminder","Neue Erinnerung","Nouveau rappel";
    OpenLinkedMail: "Open original message","Ursprüngliche Nachricht öffnen","Ouvrir le message d’origine";
    LinkedMailMissing: "This message is no longer available on this device.","Diese Nachricht ist auf diesem Gerät nicht mehr verfügbar.","Ce message n’est plus disponible sur cet appareil.";
    EditReminder: "Edit reminder","Erinnerung bearbeiten","Modifier le rappel";
    RemoveReminder: "Delete this reminder?","Erinnerung löschen?","Supprimer ce rappel ?";
    ReminderList: "List","Liste","Liste";
    EmptyReminders: "No reminders","Keine Erinnerungen","Aucun rappel";
    QuickReminder: "Add a reminder","Erinnerung hinzufügen","Ajouter un rappel";
    Scheduled: "Scheduled","Geplant","Programmés";
    Flagged: "Flagged","Markiert","Avec drapeau";
    Completed: "Completed","Erledigt","Terminés";
    CompleteReminder: "Mark complete","Als erledigt markieren","Marquer comme terminé";
    SnoozeReminder: "Remind me in 10 minutes","In 10 Minuten erinnern","Me le rappeler dans 10 minutes";
    Overdue: "Overdue","Überfällig","En retard";
    Tomorrow: "Tomorrow","Morgen","Demain";
    NoDate: "No date","Ohne Datum","Sans date";
    DueDate: "Due date","Fällig am","Échéance";
    DueTime: "Time","Uhrzeit","Heure";
    Priority: "Priority","Priorität","Priorité";
    PriorityLow: "Low","Niedrig","Basse";
    PriorityMedium: "Medium","Mittel","Moyenne";
    PriorityHigh: "High","Hoch","Haute";
    NoPriority: "None","Keine","Aucune";
    Subtasks: "Subtasks","Teilaufgaben","Sous-tâches";
    SubtaskHint: "One subtask per line","Eine Teilaufgabe pro Zeile","Une sous-tâche par ligne";
    InvalidReminder: "Enter a title and a valid date if you set a time or repeat.","Gib einen Titel an. Uhrzeit und Wiederholung benötigen ein gültiges Datum.","Saisissez un titre et une date valide si vous indiquez une heure ou une répétition.";
    ListNameNeeded: "Enter a list name.","Gib einen Listennamen ein.","Saisissez le nom de la liste.";
    ReminderAlertHint: "Without a time, dated reminders notify you at 09:00.","Ohne Uhrzeit wirst du am Fälligkeitstag um 09:00 erinnert.","Sans heure, le rappel est envoyé à 09:00 le jour prévu.";
    Guests: "Guests","Gäste","Invités";
    GuestHint: "Email addresses separated by commas","E-Mail-Adressen mit Kommas trennen","Adresses e-mail séparées par des virgules";
    BadGuests: "Check guest addresses and leave out your own.","Prüfe die Gastadressen und lass deine eigene weg.","Vérifiez les adresses des invités et retirez la vôtre.";
    InviteHint: "Choose an account calendar to invite guests.","Wähle einen Kontokalender, um Gäste einzuladen.","Choisissez le calendrier d’un compte pour envoyer des invitations.";
    SaveInvite: "Save and invite","Speichern und einladen","Enregistrer et inviter";
    EventHost: "Organizer","Organisiert von","Organisateur";
    Accepted: "Accepted","Zugesagt","Accepté";
    Tentative: "Maybe","Vielleicht","Peut-être";
    Declined: "Declined","Abgesagt","Refusé";
    AwaitingReply: "Pending","Ausstehend","En attente";
    GuestPeople: "{count} people","{count} Personen","{count} personnes";
    OneGuestPerson: "1 person","1 Person","1 personne";
    GuestsAccepted: "{count} accepted","{count} zugesagt","{count} accepté(s)";
    GuestsMaybe: "{count} maybe","{count} vielleicht","{count} peut-être";
    GuestsDeclined: "{count} declined","{count} abgesagt","{count} refusé(s)";
    GuestsPending: "{count} pending","{count} ausstehend","{count} en attente";
    DateAndTime: "Date & time","Datum & Uhrzeit","Date et heure";
    MeetingLink: "Meeting link","Meeting-Link","Lien de la réunion";
    OverlapsEvent: "Overlaps with {event}","Überschneidung mit {event}","Chevauchement avec {event}";
    EventAlert: "Alert","Erinnerung","Alerte";
    NoAlert: "No alert","Keine Erinnerung","Aucune alerte";
    AlertDefault: "Calendar default","Kalenderstandard","Par défaut";
    AtStart: "At start","Bei Beginn","Au début";
    AlertBefore: "{time} before","{time} vorher","{time} avant";
    AllDayAlert: "All-day alerts count from 09:00.","Ganztägige Erinnerungen beziehen sich auf 09:00 Uhr.","Les alertes de journée entière sont calculées à partir de 09:00.";
    ReminderSort: "Sort by","Sortieren nach","Trier par";
    Preferences: "Settings","Einstellungen","Réglages";
    CloseSettings: "Close settings","Einstellungen schließen","Fermer les réglages";
    General: "General","Allgemein","Général";
    Appearance: "Appearance","Darstellung","Apparence";
    Signatures: "Signatures","Signaturen","Signatures";
    Signature: "Signature","Signatur","Signature";
    SignatureHint: "Added to new messages and replies from this account.","Wird neuen Nachrichten und Antworten dieses Kontos hinzugefügt.","Ajoutée aux nouveaux messages et aux réponses de ce compte.";
    DefaultMail: "Default mail app","Standard-Mailprogramm","Application de messagerie par défaut";
    DefaultMailHint: "Open email links in Better Mail.","E-Mail-Links in Better Mail öffnen.","Ouvrir les liens de messagerie dans Better Mail.";
    SetDefaultMail: "Set as default mail app","Als Standard-Mailprogramm festlegen","Définir comme messagerie par défaut";
    DefaultMailChooser: "Select Better Mail for email links in Windows Settings.","Wähle Better Mail für E-Mail-Links in den Windows-Einstellungen.","Sélectionnez Better Mail pour les liens de messagerie dans les paramètres Windows.";
    DefaultMailSelected: "Better Mail is your default mail app.","Better Mail ist dein Standard-Mailprogramm.","Better Mail est votre messagerie par défaut.";
    InvalidMailLink: "This email link could not be opened.","Dieser E-Mail-Link konnte nicht geöffnet werden.","Impossible d’ouvrir ce lien de messagerie.";
    DefaultSender: "Default sender","Standardabsender","Expéditeur par défaut";
    UseCurrentAccount: "Use the current account","Aktuelles Konto verwenden","Utiliser le compte actif";
    MarkOnOpen: "Mark messages as read when opened","Nachrichten beim Öffnen als gelesen markieren","Marquer les messages ouverts comme lus";
    Composing: "Composing","Verfassen","Rédaction";
    AppSettings: "App settings","App-Einstellungen","Réglages de l’application";
    YourMail: "Your mail","Dein Postfach","Votre messagerie";
    Info: "Info","Info","Informations";
    Privacy: "Privacy","Datenschutz","Confidentialité";
    InboxLayout: "Message list","Nachrichtenliste","Liste des messages";
    CompactList: "Use compact rows","Kompakte Zeilen verwenden","Utiliser des lignes compactes";
    ShowSnippets: "Show message previews","Nachrichtenvorschau anzeigen","Afficher un aperçu des messages";
    GroupThreads: "Group messages into conversations","Nachrichten als Unterhaltungen gruppieren","Regrouper les messages par conversation";
    ReplyOptions: "Replies","Antworten","Réponses";
    ReplyAllDefault: "Reply to everyone by default","Standardmäßig allen antworten","Répondre à tous par défaut";
    QuoteReplies: "Include the original message in replies","Ursprüngliche Nachricht in Antworten zitieren","Citer le message d’origine dans les réponses";
    BccMyself: "Blind copy my sending address","Blindkopie an meine Absenderadresse","M’envoyer une copie cachée";
    UndoDelay: "Undo Send window","Zeit zum Zurücknehmen","Délai pour annuler l’envoi";
    SendImmediately: "Send immediately","Sofort senden","Envoyer immédiatement";
    SyncFrequency: "Check for new mail","Neue Nachrichten abrufen","Relever les nouveaux messages";
    OnlyManually: "Manually","Manuell","Manuellement";
    Notifications: "Notifications","Mitteilungen","Notifications";
    DesktopAlerts: "New mail on the desktop","Neue E-Mails auf dem Desktop","Nouveaux messages sur le bureau";
    MailBanners: "New mail in Better Mail","Neue E-Mails in Better Mail","Nouveaux messages dans Better Mail";
    MailBannersHint: "Show a banner while you’re in another view. The open inbox stays quiet.","Zeigt in anderen Ansichten einen Hinweis. Im offenen Posteingang bleibt es ruhig.","Afficher une bannière dans les autres vues. La boîte de réception ouverte reste silencieuse.";
    DismissNotification: "Dismiss notification","Mitteilung schließen","Masquer la notification";
    NotificationPreview: "Show notification previews","Vorschau in Mitteilungen anzeigen","Afficher les aperçus des notifications";
    ConfirmLinks: "Ask before opening links in messages","Vor dem Öffnen von Links in Nachrichten fragen","Demander avant d’ouvrir les liens des messages";
    ExternalContent: "External content","Externe Inhalte","Contenus externes";
    OpeningMessage: "Opening message…","Nachricht wird geöffnet …","Ouverture du message…";
    LoadMailImages: "Load images","Bilder laden","Charger les images";
    LoadingMailImages: "Loading images…","Bilder werden geladen …","Chargement des images…";
    MissingMailImages: "Some images could not be loaded.","Einige Bilder konnten nicht geladen werden.","Certaines images n’ont pas pu être chargées.";
    CalendarInbox: "Calendar inbox","Kalenderposteingang","Invitations";
    CloseInbox: "Close calendar inbox","Kalenderposteingang schließen","Fermer les invitations";
    CheckingInvites: "Checking invitations…","Einladungen werden geladen …","Recherche des invitations…";
    NoInvites: "No invitations awaiting your reply.","Keine Einladungen warten auf deine Antwort.","Aucune invitation en attente de réponse.";
    AcceptInvite: "Accept","Zusagen","Accepter";
    MaybeInvite: "Maybe","Vielleicht","Peut-être";
    DeclineInvite: "Decline","Absagen","Refuser";
    RemoteMailImages: "External images","Externe Bilder","Images distantes";
    AllowSenderImages: "Always allow","Immer erlauben","Toujours autoriser";
    LoadImagesOnce: "Load once","Einmal laden","Charger une fois";
    RetryMailImages: "Try again","Erneut versuchen","Réessayer";
    AutomaticMailImages: "Load images automatically","Bilder automatisch laden","Charger les images automatiquement";
    AlwaysAllowSenderImages: "Always load images from","Bilder immer laden von","Toujours charger les images de";
    AskForSenderImages: "Ask before loading images from","Vor dem Laden von Bildern fragen bei","Demander avant de charger les images de";
    RevokeImagePermission: "Remove image permission","Bildfreigabe aufheben","Retirer l’autorisation";
    AllowedImageSenders: "Allowed senders","Zugelassene Absender","Expéditeurs autorisés";
    ImagePrivacy: "Embedded images appear automatically. For hosted images, choose Load images for one message or allow a sender for this account.","Eingebettete Bilder erscheinen automatisch. Externe Bilder kannst du einmalig laden oder für einen Absender in diesem Konto erlauben.","Les images intégrées s’affichent automatiquement. Chargez les images externes pour un seul message ou autorisez un expéditeur pour ce compte.";
    Reading: "Reading","Lesen","Lecture";
    SyncFrequencyHint: "How often Better Mail checks your accounts for new messages.","Wie oft Better Mail deine Konten auf neue Nachrichten prüft.","Fréquence à laquelle Better Mail relève les nouveaux messages de vos comptes.";
    AccountsHint: "Add, reconnect or remove mailboxes.","Postfächer hinzufügen, neu verbinden oder entfernen.","Ajouter, reconnecter ou supprimer des boîtes aux lettres.";
    ManageAccounts: "Connected accounts","Verbundene Konten","Comptes connectés";
    InboxLayoutHint: "How conversations appear in your inbox.","Wie Unterhaltungen in deinem Posteingang erscheinen.","Présentation des conversations dans votre boîte de réception.";
    MarkOnOpenHint: "Otherwise messages stay unread until you mark them.","Sonst bleiben Nachrichten ungelesen, bis du sie markierst.","Sinon, les messages restent non lus jusqu’à ce que vous les marquiez.";
    DefaultSenderHint: "Used for new messages. Replies start from the receiving account.","Gilt für neue Nachrichten. Antworten starten vom empfangenden Konto.","Utilisé pour les nouveaux messages. Les réponses partent du compte destinataire.";
    UndoDelayHint: "How long you can still stop a message after choosing Send.","Wie lange du eine Nachricht nach dem Senden noch zurückhalten kannst.","Délai pendant lequel vous pouvez encore retenir un message après l’envoi.";
    BccHint: "Keeps a copy of every message you send in your inbox.","Legt eine Kopie jeder gesendeten Nachricht in deinem Posteingang ab.","Conserve une copie de chaque message envoyé dans votre boîte de réception.";
    ReplyOptionsHint: "Defaults for answering a message.","Voreinstellungen zum Beantworten von Nachrichten.","Réglages par défaut pour répondre à un message.";
    DesktopAlertsHint: "Notify me when Better Mail is in the background or in the tray.","Benachrichtige mich, wenn Better Mail im Hintergrund oder im Infobereich läuft.","Me prévenir lorsque Better Mail est en arrière-plan ou dans la zone de notification.";
    NotificationPreviewHint: "Include senders, subjects, appointment and reminder titles.","Absender, Betreff und Titel von Terminen und Erinnerungen anzeigen.","Inclure les expéditeurs, les objets et les titres des rendez-vous et des rappels.";
    ConfirmLinksHint: "Asks for confirmation before your browser opens a link.","Fragt nach, bevor dein Browser einen Link öffnet.","Demande une confirmation avant que votre navigateur ouvre un lien.";
    NoAccounts: "No accounts connected","Keine Konten verbunden","Aucun compte connecté";
    Formatting: "Formatting","Formatierung","Mise en forme";
    FormatBold: "Bold","Fett","Gras";
    FormatItalic: "Italic","Kursiv","Italique";
    FormatLink: "Insert or edit link","Link einfügen oder bearbeiten","Insérer ou modifier le lien";
    LinkAddress: "Link address","Linkadresse","Adresse du lien";
    ApplyLink: "Apply link","Link anwenden","Appliquer le lien";
    RemoveLink: "Remove link","Link entfernen","Supprimer le lien";
    InvalidLink: "Enter an http or https address.","Gib eine HTTP- oder HTTPS-Adresse ein.","Saisissez une adresse HTTP ou HTTPS.";
    Contacts: "Contacts","Kontakte","Contacts";
    RecentConversations: "Recent conversations","Letzte Unterhaltungen","Conversations récentes";
    EditContact: "Edit contact","Kontakt bearbeiten","Modifier le contact";
    UnreadMessage: "unread message","ungelesene Nachricht","message non lu";
    UnreadMessages: "unread messages","ungelesene Nachrichten","messages non lus";
    UnreadBadge: "Unread badge","Ungelesen-Zähler","Compteur de messages non lus";
    UnreadBadgeHint: "Show unread inbox mail on the app and tray icons.","Ungelesene Nachrichten am App-Symbol und im Infobereich anzeigen.","Afficher le courrier non lu sur les icônes de l’application et de la barre d’état.";
    ArrivalAttention: "Draw attention to new mail","Auf neue E-Mails aufmerksam machen","Signaler les nouveaux messages";
    ArrivalAttentionHint: "Flash the taskbar or bounce the Dock icon for new mail.","Bei neuen E-Mails die Taskleiste blinken oder das Dock-Symbol hüpfen lassen.","Faire clignoter la barre des tâches ou rebondir l’icône du Dock.";
    NewMail: "New mail","Neue E-Mail","Nouveau courrier";
    OneNewMessage: "1 new message","1 neue Nachricht","1 nouveau message";
    NewMessages: "new messages","neue Nachrichten","nouveaux messages";
    ContactName: "Name","Name","Nom";
    NewContact: "New contact","Neuer Kontakt","Nouveau contact";
    SearchEverywhere: "Search Better Mail","Better Mail durchsuchen","Rechercher dans Better Mail";
    SearchAll: "All","Alle","Tout";
    SearchHint: "Type to search across all accounts","Suchbegriff für alle Konten eingeben","Rechercher dans tous les comptes";
    SearchNone: "No matches","Keine Treffer","Aucun résultat";
    SearchSimilar: "Similar words","Ähnliche Wörter","Mots similaires";
    SearchFailed: "Some saved results could not be loaded.","Einige gespeicherte Treffer konnten nicht geladen werden.","Certains résultats enregistrés n’ont pas pu être chargés.";
    SearchShortcut: "Ctrl+K","Strg+K","Ctrl+K";
    SearchShortcutMac: "⌘ K","⌘ K","⌘ K";
    ShortcutModifier: "Ctrl+","Strg+","Ctrl+";
    ShortcutModifierMac: "⌘ ","⌘ ","⌘ ";
    ContextTabs: "Views","Ansichten","Vues";
    SearchContacts: "Search contacts","Kontakte suchen","Rechercher un contact";
    AddressBookConsent: "Reconnect to sync this address book.","Erneut verbinden, um dieses Adressbuch zu synchronisieren.","Reconnectez le compte pour synchroniser ce carnet d’adresses.";
    NoContacts: "No contacts yet","Noch keine Kontakte","Aucun contact pour le moment";
    NoMatchingContacts: "No matching contacts","Keine passenden Kontakte","Aucun contact correspondant";
    SelectContact: "Select a contact","Kontakt auswählen","Sélectionnez un contact";
    DeleteContact: "Delete contact?","Kontakt löschen?","Supprimer le contact ?";
    SaveContact: "Save a local copy","Lokale Kopie speichern","Enregistrer une copie locale";
    SyncedContactFrom: "Synced from {accounts}","Synchronisiert über {accounts}","Synchronisé depuis {accounts}";
    ContactNickname: "Nickname","Spitzname","Surnom";
    ContactOrganization: "Company","Firma","Entreprise";
    ContactJobTitle: "Job title","Position","Fonction";
    ContactBirthday: "Birthday","Geburtstag","Anniversaire";
    ContactBirthdayHint: "YYYY-MM-DD","JJJJ-MM-TT","AAAA-MM-JJ";
    ContactEmails: "Email addresses","E-Mail-Adressen","Adresses e-mail";
    ContactPhones: "Phone numbers","Telefonnummern","Numéros de téléphone";
    ContactAddresses: "Addresses","Adressen","Adresses";
    ContactWebsites: "Websites","Websites","Sites web";
    ContactNote: "Note","Notiz","Note";
    ContactEmail: "Email","E-Mail","E-mail";
    ContactPhone: "Phone","Telefon","Téléphone";
    ContactAddress: "Address","Adresse","Adresse";
    ContactWebsite: "Website","Website","Site web";
    AddContactEmail: "Add email address","E-Mail-Adresse hinzufügen","Ajouter une adresse e-mail";
    AddContactPhone: "Add phone number","Telefonnummer hinzufügen","Ajouter un numéro";
    AddContactAddress: "Add address","Adresse hinzufügen","Ajouter une adresse";
    AddContactWebsite: "Add website","Website hinzufügen","Ajouter un site web";
    ContactDetailsNeeded: "Enter a name, company, phone number or email address.","Gib einen Namen, eine Firma, eine Telefonnummer oder eine E-Mail-Adresse ein.","Saisissez un nom, une entreprise, un numéro de téléphone ou une adresse e-mail.";
    EntryWorkFax: "Work fax","Fax (Arbeit)","Fax professionnel";
    EntryHomeFax: "Home fax","Fax (privat)","Fax personnel";
    EntryFax: "Fax","Fax","Fax";
    RemoveContactEntry: "Remove","Entfernen","Retirer";
    ContactEntryKind: "Label","Bezeichnung","Libellé";
    EntryHome: "Home","Privat","Domicile";
    EntryWork: "Work","Arbeit","Travail";
    EntryMobile: "Mobile","Mobil","Portable";
    EntryOther: "Other","Andere","Autre";
    EntryUnlabelled: "No label","Ohne Bezeichnung","Sans libellé";
    EnterMail: "Enter your email","Gib deine E-Mail-Adresse ein","Saisissez votre adresse e-mail";
    FindProvider: "We’ll find the settings for your mailbox.","Wir suchen die Einstellungen für dein Postfach.","Nous trouverons les paramètres de votre boîte mail.";
    Continue: "Continue","Weiter","Continuer";
    Discovering: "Finding your provider…","Anbieter wird gesucht …","Recherche de votre fournisseur…";
    InvalidEmail: "Enter a valid email address.","Gib eine gültige E-Mail-Adresse ein.","Saisissez une adresse e-mail valide.";
    AlreadyAdded: "This account is already connected.","Dieses Konto ist bereits verbunden.","Ce compte est déjà connecté.";
    Settings: "Server settings","Servereinstellungen","Paramètres du serveur";
    OtherProvider: "Choose another provider","Anderen Anbieter wählen","Choisir un autre fournisseur";
    AppPassword: "Use an app password from your provider.","Verwende ein App-Passwort deines Anbieters.","Utilisez un mot de passe pour application de votre fournisseur.";
    ApplePassword: "Use an app-specific password from your Apple Account.","Verwende ein anwendungsspezifisches Passwort deines Apple Accounts.","Utilisez un mot de passe pour application de votre compte Apple.";
    AppleManage: "Create an app-specific password","App-spezifisches Passwort erstellen","Créer un mot de passe pour application";
    Reconnect: "Reconnect account","Konto erneut verbinden","Reconnecter le compte";
    Add: "Add an account","Konto hinzufügen","Ajouter un compte";
    ManualSetup: "Set up manually","Manuell einrichten","Configurer manuellement";
    ProviderMissing: "We couldn’t find settings for this address. Choose your provider below.","Für diese Adresse wurden keine Einstellungen gefunden. Wähle unten deinen Anbieter.","Aucun paramètre trouvé pour cette adresse. Choisissez votre fournisseur ci-dessous.";
    ICloud: "iCloud Mail","iCloud Mail","iCloud Mail";
    Yahoo: "Yahoo Mail","Yahoo Mail","Yahoo Mail";
    Fastmail: "Fastmail","Fastmail","Fastmail";
    ProtonBridge: "Proton Mail Bridge","Proton Mail Bridge","Proton Mail Bridge";
    BridgeHint: "Use the username and password shown in Bridge. Check the ports in server settings if you changed them in Bridge.","Verwende Benutzername und Passwort aus Bridge. Geänderte Ports kannst du in den Servereinstellungen anpassen.","Utilisez le nom d’utilisateur et le mot de passe affichés dans Bridge. Si vous avez modifié les ports, adaptez les paramètres du serveur.";
    InvalidBridgeCert: "Select the public cert.pem exported from Bridge.","Wähle die von Bridge exportierte öffentliche Datei cert.pem.","Sélectionnez le certificat public cert.pem exporté depuis Bridge.";
    BridgeCertificate: "Import Bridge certificate","Bridge-Zertifikat importieren","Importer le certificat Bridge";
    BridgeCertReady: "Bridge certificate imported","Bridge-Zertifikat importiert","Certificat Bridge importé";
    BridgeLoopback: "Use 127.0.0.1 for Proton Mail Bridge.","Verwende 127.0.0.1 für Proton Mail Bridge.","Utilisez 127.0.0.1 pour Proton Mail Bridge.";
    Google: "Gmail","Gmail","Gmail";
    Microsoft: "Exchange Online","Exchange Online","Exchange Online";
    Ews: "Exchange Server","Exchange Server","Exchange Server";
    EwsHint: "On-premises Exchange Web Services","Lokale Exchange Web Services","Services web Exchange sur site";
    Other: "IMAP and SMTP","IMAP und SMTP","IMAP et SMTP";
    GoogleHint: "Gmail or Google Workspace","Gmail oder Google Workspace","Gmail ou Google Workspace";
    OAuthGoogle: "Enter the credentials of a Google desktop OAuth client with Gmail and Google Calendar APIs enabled.","Gib die Anmeldedaten eines Google-Desktop-OAuth-Clients mit aktivierten Gmail- und Calendar-APIs ein.","Saisissez les identifiants d’un client OAuth Google pour ordinateur avec les API Gmail et Google Agenda activées.";
    OAuthMicrosoft: "Enter the application ID of an Entra desktop app registered with the http://localhost redirect URI.","Gib die Anwendungs-ID einer Entra-Desktop-App mit der Umleitungs-URI http://localhost ein.","Saisissez l’identifiant d’une application de bureau Entra avec l’URI de redirection http://localhost.";
    ClientID: "Application client ID","Client-ID der Anwendung","Identifiant client de l’application";
    ClientSecret: "Application client secret","Clientschlüssel der Anwendung","Secret client de l’application";
    SignIn: "Sign in with browser","Im Browser anmelden","Se connecter avec le navigateur";
    MicrosoftHint: "Microsoft 365 or Outlook.com","Microsoft 365 oder Outlook.com","Microsoft 365 ou Outlook.com";
    OtherHint: "Connect with your mail server settings","Mit den Einstellungen deines Mailservers verbinden","Utiliser les paramètres de votre serveur";
    Cancel: "Cancel","Abbrechen","Annuler";
    Back: "Back","Zurück","Retour";
    Connect: "Connect account","Konto verbinden","Connecter le compte";
    Email: "Email address","E-Mail-Adresse","Adresse e-mail";
    Incoming: "Incoming mail","Posteingangsserver","Courrier entrant";
    IncomingTab: "Incoming","Posteingang","Entrant";
    OutgoingTab: "Outgoing","Postausgang","Sortant";
    Encryption: "Encryption","Verschlüsselung","Chiffrement";
    Outgoing: "Outgoing mail","Postausgangsserver","Courrier sortant";
    Host: "Server","Server","Serveur";
    Port: "Port","Port","Port";
    Login: "Username","Benutzername","Identifiant";
    Password: "Password","Passwort","Mot de passe";
    Same: "Use the same password for sending","Dasselbe Passwort zum Senden verwenden","Utiliser le même mot de passe pour l’envoi";
    UseEmail: "Defaults to email address","Standard ist die E-Mail-Adresse","Adresse e-mail par défaut";
    UndoSendAction: "Undo","Rückgängig","Annuler";
    SendingInSeconds: "Sending in {seconds} s","Senden in {seconds} s","Envoi dans {seconds} s";
    SendNow: "Send now","Jetzt senden","Envoyer maintenant";
    Working: "Working…","Wird ausgeführt …","En cours…";
    SyncingAccounts: "Checking {count} accounts…","{count} Konten werden abgerufen …","Vérification de {count} comptes…";
    FindingHistory: "Finding older mail…","Ältere E-Mails werden gesucht …","Recherche d’anciens messages…";
    DiscoveringHistory: "Finding older mail · {count} found","E-Mail-Suche · {count} gefunden","Recherche · {count} messages trouvés";
    StartingHistory: "Importing older mail · {total} to go","E-Mail-Import · {total} ausstehend","Import des messages · {total} en attente";
    ImportingHistory: "Importing older mail · {done} of {total}","E-Mail-Import · {done} von {total}","Import des messages · {done} sur {total}";
    HistoryRetryCount: "Import paused · {count} to go","Import pausiert · {count} ausstehend","Import en pause · {count} en attente";
    WaitingHistory: "Import paused · retrying soon","Import pausiert · neuer Versuch in Kürze","Import en pause · nouvel essai bientôt";
    CheckingMail: "Checking for new mail…","Neue Nachrichten werden abgerufen …","Recherche de nouveaux messages…";
    UpToDate: "Up to date · {time}","Aktuell · {time}","À jour · {time}";
    AccountNotChecked: "One account couldn’t be checked","Ein Konto konnte nicht abgerufen werden","Un compte n’a pas pu être vérifié";
    AccountsNotChecked: "{count} accounts couldn’t be checked","{count} Konten konnten nicht abgerufen werden","{count} comptes n’ont pas pu être vérifiés";
    SyncStatus: "Sync status","Synchronisierungsstatus","État de la synchronisation";
    Browser: "Complete sign-in in your browser…","Anmeldung im Browser abschließen …","Terminez la connexion dans votre navigateur…";
    Mail: "Mail","E-Mail","Courrier";
    Day: "Day","Tag","Jour";
    CalendarPreferences: "Calendar options","Kalenderoptionen","Options du calendrier";
    VisibleCalendars: "Visible calendars","Sichtbare Kalender","Agendas visibles";
    FirstWeekday: "Start of week","Wochenbeginn","Début de semaine";
    ShowWeekends: "Weekends in week view","Wochenenden in Wochenansicht","Week-ends en vue semaine";
    NativeCalendar: "Show in desktop calendar","Im Systemkalender anzeigen","Afficher dans le calendrier du bureau";
    NativeCalendarHint: "Share visible calendars on this device, from last month through the next 11 months. Edit appointments in Better Mail.","Sichtbare Kalender auf diesem Gerät teilen, vom letzten Monat bis elf Monate im Voraus. Termine in Better Mail bearbeiten.","Partager les calendriers visibles sur cet appareil, du mois dernier aux onze prochains mois. Modifier les rendez-vous dans Better Mail.";
    NativeCalendarConnect: "Connect calendar app","Kalender-App verbinden","Connecter l’application de calendrier";
    NativeCalendarConnected: "Better Mail is linked to your desktop calendar.","Better Mail ist mit deinem Systemkalender verbunden.","Better Mail est lié au calendrier du bureau.";
    NativeCalendarHandedOff: "Confirm the subscription in your calendar app.","Bestätige das Abonnement in deiner Kalender-App.","Confirmez l’abonnement dans votre application de calendrier.";
    NativeCalendarCopyHint: "Copy the subscription link and add it in a calendar app on this device.","Kopiere den Abo-Link und füge ihn in einer Kalender-App auf diesem Gerät hinzu.","Copiez le lien d’abonnement dans une application de calendrier de cet appareil.";
    UnnamedCalendar: "Unnamed calendar","Unbenannter Kalender","Calendrier sans nom";
    DefaultCalendar: "Default calendar","Standardkalender","Calendrier par défaut";
    FullDayTimeline: "Start the time grid at midnight","Zeitraster um Mitternacht beginnen","Commencer la grille horaire à minuit";
    CalendarZoomOut: "Zoom out of time grid","Zeitraster verkleinern","Réduire le zoom de la grille horaire";
    CalendarZoomIn: "Zoom in on time grid","Zeitraster vergrößern","Agrandir la grille horaire";
    Week: "Week","Woche","Semaine";
    Month: "Month","Monat","Mois";
    Year: "Year","Jahr","Année";
    NewEvent: "New appointment","Neuer Termin","Nouveau rendez-vous";
    EventTitle: "Title","Titel","Titre";
    Location: "Location","Ort","Lieu";
    AllDay: "All day","Ganztägig","Toute la journée";
    NoEvents: "No appointments","Keine Termine","Aucun rendez-vous";
    TodaysAppointments: "Today’s appointments","Heutige Termine","Rendez-vous du jour";
    LocalCalendar: "On this device","Auf diesem Gerät","Sur cet appareil";
    Edit: "Edit","Bearbeiten","Modifier";
    Save: "Save","Speichern","Enregistrer";
    Delete: "Delete","Löschen","Supprimer";
    EventNotes: "Notes","Notizen","Notes";
    Repeat: "Repeat","Wiederholung","Répétition";
    Once: "Once","Einmal","Une fois";
    Daily: "Daily","Täglich","Quotidien";
    Weekly: "Weekly","Wöchentlich","Hebdo.";
    Monthly: "Monthly","Monatlich","Mensuel";
    RepeatUntil: "Repeat until (optional)","Wiederholen bis (optional)","Répéter jusqu’au (facultatif)";
    InvalidRepeatEnd: "Use an end date on or after the first appointment (YYYY-MM-DD).","Verwende ein Enddatum ab dem ersten Termin (JJJJ-MM-TT).","Choisissez une date de fin à partir du premier rendez-vous (AAAA-MM-JJ).";
    MissingSeriesZone: "Set a named time zone on this device to repeat a timed appointment.","Stelle für wiederkehrende Termine eine Zeitzone auf diesem Gerät ein.","Configurez le fuseau horaire de cet appareil pour répéter un rendez-vous à heure fixe.";
    SeriesZone: "Time zone","Zeitzone","Fuseau horaire";
    EditSeries: "Edit series","Serie bearbeiten","Modifier la série";
    DeleteSeries: "Delete series","Serie löschen","Supprimer la série";
    ConfirmSeriesDelete: "Delete every occurrence in this series?","Alle Termine dieser Serie löschen?","Supprimer toutes les occurrences de cette série ?";
    ConfirmEventDelete: "Delete this appointment?","Diesen Termin löschen?","Supprimer ce rendez-vous ?";
    CalendarUntil: "through","bis","jusqu’au";
    StartDate: "Start date","Startdatum","Date de début";
    EndDate: "End date","Enddatum","Date de fin";
    StartTime: "Start time","Startzeit","Heure de début";
    EndTime: "End time","Endzeit","Heure de fin";
    BadEvent: "Enter a title and an end after the start. Use YYYY-MM-DD and HH:MM.","Gib einen Titel und ein Ende nach dem Beginn ein. Verwende JJJJ-MM-TT und HH:MM.","Saisissez un titre et une fin après le début. Utilisez AAAA-MM-JJ et HH:MM.";
    Calendar: "Calendar","Kalender","Calendrier";
    Today: "Today","Heute","Aujourd’hui";
    Previous: "Previous period","Vorheriger Monat","Mois précédent";
    Next: "Next period","Nächster Monat","Mois suivant";
    Accounts: "Accounts","Konten","Comptes";
    Focus: "Focus","Fokus","Focus";
    Inboxes: "Inboxes","Posteingänge","Boîtes de réception";
    FocusEmpty: "You’re all caught up","Alles erledigt","Tout est à jour";
    FocusEmptyHint: "New and starred mail shows up here, and what you set aside comes back when its time is up.","Neue und markierte E-Mails erscheinen hier, und zur Seite Gelegtes kommt zur gewählten Zeit zurück.","Les messages nouveaux ou suivis apparaissent ici, et ce que vous mettez de côté revient le moment venu.";
    MailFilters: "Search filters","Suchfilter","Filtres de recherche";
    SearchMail: "Search mail","E-Mails suchen","Rechercher";
    ClearSearch: "Clear search","Suche löschen","Effacer";
    FilterUnread: "Unread","Ungelesen","Non lus";
    FilterStarred: "Starred","Markiert","Suivis";
    FilterAttachment: "Attachments","Anhänge","Pièces jointes";
    FilterAfter: "Since","Seit","Depuis";
    FilterBefore: "Before","Vor","Avant";
    FilterAccount: "Account","Konto","Compte";
    AllAccounts: "All accounts","Alle Konten","Tous les comptes";
    ApplyFilters: "Apply","Anwenden","Appliquer";
    SearchInbox: "Search all inboxes","Alle Posteingänge durchsuchen","Rechercher dans toutes les boîtes";
    ReplyLater: "Reply later","Später antworten","Répondre plus tard";
    SetAside: "Set aside","Zur Seite legen","De côté";
    SetAsideUntil: "Set aside until","Zur Seite legen bis","Mettre de côté jusqu’à";
    ReplyLaterUntil: "Reply later, back on","Später antworten, zurück am","Répondre plus tard, de retour le";
    LaterToday: "Later today","Später heute","Plus tard aujourd’hui";
    ThisWeekend: "This weekend","Am Wochenende","Ce week-end";
    NextWeek: "Next week","Nächste Woche","La semaine prochaine";
    PickReturn: "Pick a date and time","Datum und Uhrzeit wählen","Choisir une date et une heure";
    InvalidReturn: "Enter a time that is still to come (YYYY-MM-DD, HH:MM).","Gib einen zukünftigen Zeitpunkt ein (JJJJ-MM-TT, HH:MM).","Saisissez un moment à venir (AAAA-MM-JJ, HH:MM).";
    BackNow: "Back in your inbox","Zurück im Posteingang","De retour dans la boîte";
    Returns: "Returns","Kommt zurück","Retour";
    Join: "Join","Beitreten","Rejoindre";
    HappeningNow: "Now","Jetzt","En cours";
    StartsIn: "In {time}","In {time}","Dans {time}";
    NoMoreToday: "No more appointments today","Heute keine Termine mehr","Plus de rendez-vous aujourd’hui";
    DayHeading: "%A, %-d %B","%A, %-d. %B","%A %-d %B";
    CloseMessage: "Close message","Nachricht schließen","Fermer le message";
    NextReturn: "Next return","Nächste Rückkehr","Prochain retour";
    NewMailSection: "New","Neu","Nouveaux";
    Done: "Done","Erledigt","Terminé";
    MoveShort: "Move","Verschieben","Déplacer";
    FilterFolders: "Find a folder","Ordner suchen","Rechercher un dossier";
    NoFolders: "No matching folders","Keine passenden Ordner","Aucun dossier correspondant";
    AdvancedSettings: "Advanced","Erweitert","Avancé";
    FilingRules: "Filing rules","Ablageregeln","Règles de classement";
    EditFilingRule: "Edit filing rule","Ablageregel bearbeiten","Modifier la règle";
    NewFilingRule: "New filing rule","Neue Ablageregel","Nouvelle règle";
    RulesHint: "New conversations are filed on this device using the first matching rule.","Die erste passende Regel sortiert neue Unterhaltungen auf diesem Gerät.","Sur cet appareil, la première règle applicable classe chaque nouvelle conversation.";
    NoRules: "No filing rules yet","Noch keine Ablageregeln","Aucune règle de classement";
    RuleAllAccounts: "All accounts","Alle Konten","Tous les comptes";
    PauseRule: "Pause rule","Regel pausieren","Suspendre la règle";
    EnableRule: "Enable rule","Regel aktivieren","Activer la règle";
    DeleteRuleHint: "Delete this filing rule?","Diese Ablageregel löschen?","Supprimer cette règle ?";
    RuleConditions: "Conditions","Bedingungen","Conditions";
    RuleActions: "Actions","Aktionen","Actions";
    RuleDomain: "Sender domain","Absenderdomain","Domaine de l’expéditeur";
    RuleBody: "Message text","Nachrichtentext","Texte du message";
    RuleContains: "contains","enthält","contient";
    RuleEquals: "is exactly","ist genau","est égal à";
    RuleStarts: "starts with","beginnt mit","commence par";
    RuleEnds: "ends with","endet mit","se termine par";
    RuleNotContains: "doesn’t contain","enthält nicht","ne contient pas";
    RuleNotEquals: "is not","ist nicht","est différent de";
    RuleNotStarts: "doesn’t start with","beginnt nicht mit","ne commence pas par";
    RuleNotEnds: "doesn’t end with","endet nicht mit","ne se termine pas par";
    RuleValue: "Text to match","Vergleichstext","Texte à rechercher";
    RuleField: "Field","Feld","Champ";
    RuleComparison: "Comparison","Vergleich","Comparaison";
    RuleAnd: "AND","UND","ET";
    RuleOr: "OR","ODER","OU";
    RuleAddAnd: "Add AND condition","UND-Bedingung hinzufügen","Ajouter une condition ET";
    RuleAddOr: "Add OR group","ODER-Gruppe hinzufügen","Ajouter un groupe OU";
    RuleRemoveTerm: "Remove condition","Bedingung entfernen","Retirer la condition";
    RuleKeepFolder: "Keep current location","Ablage beibehalten","Conserver l’emplacement";
    RuleNeedAction: "Choose a destination or at least one tag.","Eine Ablage oder mindestens ein Tag auswählen.","Choisissez une destination ou au moins une étiquette.";
    RuleNeedText: "Enter text for every condition.","Für jede Bedingung einen Vergleichstext eingeben.","Saisissez du texte pour chaque condition.";
    RuleScope: "Apply to","Anwenden auf","Appliquer à";
    RuleDestination: "File conversation in","Unterhaltung ablegen in","Classer la conversation dans";
    ToInbox: "Return to inbox","Zurück in den Posteingang","Remettre dans la boîte de réception";
    Screener: "Screener","Absenderprüfung","Filtrage";
    ScreenedOut: "Screened out","Abgelehnt","Refusés";
    ScreenOut: "Screen out","Ablehnen","Refuser";
    ScreenPrompt: "New sender. Where should their mail go?","Neuer Absender. Wohin sollen diese Nachrichten gehen?","Nouvel expéditeur. Où classer ses messages ?";
    ScreenedOutPrompt: "You screened out this sender. Their mail stays here.","Dieser Absender ist abgelehnt. Die Nachrichten bleiben hier.","Cet expéditeur est refusé. Ses messages restent ici.";
    SenderDestination: "Sender’s mail goes to","Nachrichten des Absenders in","Messages de l’expéditeur dans";
    ScreenNewSenders: "Screen new senders","Neue Absender prüfen","Filtrer les nouveaux expéditeurs";
    ScreenNewSendersHint: "First emails from unknown senders wait in the Screener until you decide. Nothing is deleted.","Erste E-Mails unbekannter Absender warten in der Absenderprüfung, bis du entscheidest. Nichts wird gelöscht.","Les premiers e-mails d’expéditeurs inconnus attendent dans le filtrage jusqu’à votre décision. Rien n’est supprimé.";
    PowerThrough: "Power through","Durcharbeiten","Tout traiter";
    TriageOf: "of","von","sur";
    TriageNext: "Next","Weiter","Suivant";
    TriageSkip: "Skip","Überspringen","Passer";
    TriageStop: "Stop powering through","Durcharbeiten beenden","Arrêter le traitement";
    TriageDone: "Review complete","Durchsicht abgeschlossen","Revue terminée";
    TriageDoneHint: "Skipped messages stay in your inbox for next time.","Übersprungene Nachrichten bleiben für das nächste Mal im Posteingang.","Les messages passés restent dans votre boîte de réception pour la prochaine fois.";
    Conversation: "Conversation","Unterhaltung","Conversation";
    Messages: "messages","Nachrichten","messages";
    MoveMessage: "Move message","Nachricht verschieben","Déplacer le message";
    MergeConversations: "Merge threads","Unterhaltungen verbinden","Fusionner les conversations";
    SplitMessage: "Split message","Nachricht abtrennen","Isoler le message";
    PrivateTitle: "Private title","Privater Titel","Titre privé";
    Organize: "Organize conversation","Unterhaltung organisieren","Organiser la conversation";
    Rename: "Rename for me","Für mich umbenennen","Renommer pour moi";
    AddToThread: "Add this message to a conversation","Nachricht zu einer Unterhaltung hinzufügen","Ajouter ce message à une conversation";
    MergeThreads: "Merge this conversation into another","Unterhaltung mit einer anderen verbinden","Fusionner avec une autre conversation";
    SplitThread: "Split this message into its own conversation","Nachricht als eigene Unterhaltung abtrennen","Isoler ce message dans une conversation";
    FindThread: "Find a conversation","Unterhaltung suchen","Rechercher une conversation";
    NoThreads: "No matching conversations","Keine passenden Unterhaltungen","Aucune conversation correspondante";
    Folders: "Folders","Ordner","Dossiers";
    NewMessage: "New message","Neue Nachricht","Nouveau message";
    Minimize: "Minimize","Minimieren","Réduire";
    Maximize: "Maximize","Maximieren","Agrandir";
    Restore: "Restore","Wiederherstellen","Rétablir";
    CloseDraft: "Close draft","Entwurf schließen","Fermer le brouillon";
    CloseDraftPrompt: "Close this draft?","Diesen Entwurf schließen?","Fermer ce brouillon ?";
    Compose: "Compose","Verfassen","Écrire";
    AddFolder: "Add new folder","Neuer Ordner","Nouveau dossier";
    FolderName: "Folder name","Ordnername","Nom du dossier";
    CreateFolder: "Create folder","Ordner erstellen","Créer le dossier";
    SearchFolder: "Search this folder","Diesen Ordner durchsuchen","Rechercher dans ce dossier";
    Refresh: "Refresh","Aktualisieren","Actualiser";
    More: "Load more","Weitere laden","Charger la suite";
    NoMessages: "No messages","Keine Nachrichten","Aucun message";
    NoSubject: "(No subject)","(Kein Betreff)","(Sans objet)";
    MessageDetails: "Message details","Nachrichtendetails","Détails du message";
    CopySelection: "Copy selection","Auswahl kopieren","Copier la sélection";
    RuleForSender: "Create rule for sender","Regel für Absender erstellen","Créer une règle pour l’expéditeur";
    ViewSender: "Open sender in Contacts","Absender in Kontakten öffnen","Voir l’expéditeur dans Contacts";
    ConfirmOpenLink: "Open this link in your browser?","Diesen Link im Browser öffnen?","Ouvrir ce lien dans votre navigateur ?";
    TrayOpen: "Open Better Mail","Better Mail öffnen","Ouvrir Better Mail";
    TrayCheck: "Check for new mail","Neue Nachrichten abrufen","Relever le courrier";
    TrayQuit: "Quit Better Mail","Better Mail beenden","Quitter Better Mail";
    CloseToTray: "Keep running in the system tray","Im Infobereich weiterlaufen","Rester actif dans la zone de notification";
    CloseToTrayHint: "Keep checking mail after the window closes. Open it again from the tray icon.","Auch bei geschlossenem Fenster E-Mails abrufen. Über das Symbol öffnest du das Fenster wieder.","Continuer à relever le courrier après la fermeture de la fenêtre. Cliquez sur l’icône pour la rouvrir.";
    OpenLink: "Open link","Link öffnen","Ouvrir le lien";
    CopyLink: "Copy link address","Link-Adresse kopieren","Copier l’adresse du lien";
    MoreActions: "More actions","Weitere Aktionen","Autres actions";
    SentOn: "Date","Datum","Date";
    ReplyAddress: "Reply to","Antwort an","Répondre à";
    To: "To","An","À";
    Cc: "Cc","Cc","Cc";
    Bcc: "Bcc","Bcc","Cci";
    Subject: "Subject","Betreff","Objet";
    Body: "Write a message…","Nachricht schreiben …","Écrivez un message…";
    Archive: "Archive","Archivieren","Archiver";
    ReplyAll: "Reply all","Allen antworten","Répondre à tous";
    Reply: "Reply","Antworten","Répondre";
    Forward: "Forward","Weiterleiten","Transférer";
    MarkRead: "Mark read","Als gelesen markieren","Marquer comme lu";
    MarkUnread: "Mark unread","Als ungelesen markieren","Marquer comme non lu";
    Star: "Star","Markieren","Ajouter aux favoris";
    Unstar: "Unstar","Markierung entfernen","Retirer des favoris";
    Move: "Move to folder","In Ordner verschieben","Déplacer vers un dossier";
    Trash: "Move to trash","In Papierkorb verschieben","Mettre à la corbeille";
    Attach: "Attach file","Datei anhängen","Joindre un fichier";
    Send: "Send","Senden","Envoyer";
    ArchiveFolder: "Archive","Archiv","Archives";
    SpamFolder: "Spam","Spam","Indésirables";
    TrashFolder: "Trash","Papierkorb","Corbeille";
    ImportantFolder: "Important","Wichtig","Importants";
    AllMailFolder: "All mail","Alle Nachrichten","Tous les messages";
    OutboxFolder: "Outbox","Postausgang","Boîte d’envoi";
    SentMail: "Sent","Gesendet","Envoyés";
    Drafts: "Drafts","Entwürfe","Brouillons";
    MailboxBehavior: "Mailbox behavior","Postfachverhalten","Comportement de la boîte";
    DraftLocation: "Save drafts to","Entwürfe speichern in","Enregistrer les brouillons dans";
    OnDelete: "When I delete a message","Beim Löschen einer Nachricht","À la suppression d’un message";
    ThisDevice: "This device","Dieses Gerät","Cet appareil";
    AccountDrafts: "Account Drafts folder","Entwurfsordner des Kontos","Dossier Brouillons du compte";
    Permanent: "Delete permanently","Endgültig löschen","Supprimer définitivement";
    ConfirmPermanent: "Permanently delete this message from the account?","Diese Nachricht endgültig aus dem Konto löschen?","Supprimer définitivement ce message du compte ?";
    Sent: "Message sent","Nachricht gesendet","Message envoyé";
    SaveAsDraft: "Save as draft","Als Entwurf speichern","Enregistrer comme brouillon";
    Saved: "Draft saved","Entwurf gespeichert","Brouillon enregistré";
    Remove: "Remove account","Konto entfernen","Retirer le compte";
    ConfirmRemove: "Remove this account and its local mail and drafts from this device?","Dieses Konto und seine lokalen Nachrichten und Entwürfe von diesem Gerät entfernen?","Retirer ce compte et ses messages et brouillons locaux de cet appareil ?";
    RemoveFile: "Remove attachment","Anhang entfernen","Retirer la pièce jointe";
    From: "From","Von","De";
    InvalidPort: "Enter a port between 1 and 65535.","Gib einen Port zwischen 1 und 65535 ein.","Saisissez un port entre 1 et 65535.";
    Inbox: "Inbox","Posteingang","Boîte de réception";
    Tags: "Tags","Tags","Étiquettes";
    NewTag: "New tag","Neues Tag","Nouvelle étiquette";
    EditTag: "Edit tag","Tag bearbeiten","Modifier l’étiquette";
    TagName: "Tag name","Tag-Name","Nom de l’étiquette";
    TagColor: "Color","Farbe","Couleur";
    DeleteTag: "Delete tag","Tag löschen","Supprimer l’étiquette";
    ConfirmTagDelete: "Delete this tag? Conversations and appointments keep their content.","Dieses Tag löschen? Unterhaltungen und Termine bleiben erhalten.","Supprimer cette étiquette ? Les conversations et rendez-vous sont conservés.";
    TagsDevice: "Tags stay on this device. Provider labels and categories are unchanged.","Tags bleiben auf diesem Gerät. Labels und Kategorien des Anbieters bleiben unverändert.","Les étiquettes restent sur cet appareil. Les libellés et catégories du fournisseur ne changent pas.";
    NoTags: "No tags yet","Noch keine Tags","Aucune étiquette";
    NoTagged: "Nothing has this tag","Nichts hat dieses Tag","Rien ne porte cette étiquette";
    RemoveTag: "Remove tag","Tag entfernen","Retirer l’étiquette";
    ShowTagged: "Show appointments with this tag","Termine mit diesem Tag anzeigen","Afficher les rendez-vous avec cette étiquette";
    Calendars: "Calendars","Kalender","Agendas";
    CalendarNavigator: "Calendars and dates","Kalender und Daten","Agendas et dates";
    PreviousMonth: "Previous month","Vorheriger Monat","Mois précédent";
    NextMonth: "Next month","Nächster Monat","Mois suivant";
    TimeNow: "Current time","Aktuelle Uhrzeit","Heure actuelle";
    MoreEvents: "more","weitere","de plus";
    ReadOnlyCalendar: "Read-only calendar","Schreibgeschützter Kalender","Agenda en lecture seule";
    SeriesDragHint: "Open the series to change repeated appointments.","Öffne die Serie, um wiederkehrende Termine zu ändern.","Ouvrez la série pour modifier des rendez-vous répétés.";
    EventCount: "{count} appointments","{count} Termine","{count} rendez-vous";
    OneEvent: "1 appointment","1 Termin","1 rendez-vous";
    BookedTime: "{time} booked","{time} belegt","{time} occupé";
    FreeTime: "{time} free","{time} frei","{time} libre";
    FreeSlot: "Free {start} to {end}","Frei von {start} bis {end}","Libre de {start} à {end}";
    BlockFocusTime: "Block focus time","Fokuszeit blocken","Bloquer du temps";
    FocusTime: "Focus time","Fokuszeit","Temps de concentration";
    OnlineMeeting: "Online meeting","Online-Meeting","Réunion en ligne";
    JoinMeeting: "Join {service}","{service} beitreten","Rejoindre {service}";
    CopyMeetingLink: "Copy meeting link","Meeting-Link kopieren","Copier le lien de la réunion";
    ShowPlaceMaps: "Show maps for places","Karten für Orte anzeigen","Afficher les cartes des lieux";
    PlaceMapsHint: "Looks up appointment places on OpenStreetMap and draws their maps from OpenFreeMap.","Sucht Terminorte bei OpenStreetMap und zeichnet ihre Karten mit OpenFreeMap.","Recherche les lieux des rendez-vous sur OpenStreetMap et dessine leurs cartes avec OpenFreeMap.";
    OpenMap: "Open in OpenStreetMap","In OpenStreetMap öffnen","Ouvrir dans OpenStreetMap";
    MapCredit: "© OpenMapTiles © OpenStreetMap","© OpenMapTiles © OpenStreetMap","© OpenMapTiles © OpenStreetMap";
    Schedule: "Schedule","Zeitplan","Programme";
    DateSpan: "{start} to {end}","{start} bis {end}","du {start} au {end}";
    FilterEvents: "Filter appointments","Termine filtern","Filtrer les rendez-vous";
    DayPanel: "Day details","Tagesdetails","Détails du jour";
    EditEvent: "Edit appointment","Termin bearbeiten","Modifier le rendez-vous";
    HoursMinutes: "{h}h {m}m","{h} Std. {m} Min.","{h} h {m} min";
    HoursOnly: "{h}h","{h} Std.","{h} h";
    MinutesOnly: "{m}m","{m} Min.","{m} min";
    ColorRed: "Red","Rot","Rouge";
    ColorOrange: "Orange","Orange","Orange";
    ColorYellow: "Yellow","Gelb","Jaune";
    ColorGreen: "Green","Grün","Vert";
    ColorTeal: "Teal","Petrol","Bleu canard";
    ColorBlue: "Blue","Blau","Bleu";
    ColorPurple: "Purple","Lila","Violet";
    ColorPink: "Pink","Rosa","Rose";
    ColorGray: "Gray","Grau","Gris";
    Selected: "selected","ausgewählt","sélectionnés";
    SelectMessage: "Select","Auswählen","Sélectionner";
    SelectAll: "Select all","Alle auswählen","Tout sélectionner";
    ClearSelection: "Clear selection","Auswahl aufheben","Désélectionner";
    AddTag: "Add tag","Tag hinzufügen","Ajouter une étiquette";
    MovedTo: "Moved to","Verschoben nach","Déplacés vers";
    Tagged: "Tagged","Getaggt mit","Étiquetés";
    Archived: "Archived","Archiviert","Archivés";
    Deleted: "Deleted","Gelöscht","Supprimés";
    NotChanged: "could not be changed","konnten nicht geändert werden","n’ont pas pu être modifiés";
    OtherAccountStays: "from other accounts stayed in place","aus anderen Konten bleiben, wo sie sind","d’autres comptes restent en place";
    NotInConversation: "not in a conversation yet","noch in keiner Unterhaltung","pas encore dans une conversation";
    AlreadyThere: "Already there","Bereits dort","Déjà à cet endroit";
    ConfirmPermanentMany: "Permanently delete the selected messages from their accounts?","Die ausgewählten Nachrichten endgültig aus ihren Konten löschen?","Supprimer définitivement les messages sélectionnés de leurs comptes ?";
    OutOf: "of","von","sur";
    SelectionHint: "Drag them to a pile, tag or folder, or choose an action.","Ziehe sie auf einen Stapel, ein Tag oder einen Ordner oder wähle eine Aktion.","Faites-les glisser vers une pile, une étiquette ou un dossier, ou choisissez une action.";
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_language_keeps_regional_date_formats_for_supported_languages() {
        for (locale, index, dates) in [
            ("de-CH", 1, chrono::Locale::de_CH),
            ("fr_CA.UTF-8", 2, chrono::Locale::fr_CA),
            ("en-GB", 0, chrono::Locale::en_GB),
            ("fr", 2, chrono::Locale::fr_FR),
            ("unknown", 0, chrono::Locale::en_US),
        ] {
            let actual = Catalog::system(locale);
            assert_eq!(actual.index, index);
            assert_eq!(actual.dates, dates);
        }
    }
}
