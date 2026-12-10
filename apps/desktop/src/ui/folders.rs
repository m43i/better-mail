use super::components::*;
use crate::i18n::Label as L;
use mail_core::{Folder, FolderRole::*};
use rune::Icon;

glyph!(ARCHIVE, "M3 4h18v5H3z M5 9v11h14V9 M10 13h4");
glyph!(SPAM, "M8 3h8l5 5v8l-5 5H8l-5-5V8z M12 7v6 M12 16v.5");
glyph!(SEND, "M3 11 21 3l-6 18-3-7-9-3z M12 14l9-11");
glyph!(ALL, "M3 8h18v12H3z M5 5h14 M7 2h10 M3 9l9 6 9-6");
glyph!(FLAG, "M5 21V4h12l-2 4 2 4H5");
pub(crate) fn presentation(folder: &Folder) -> (&str, &'static Icon) {
    let (label, icon) = match folder.effective_role() {
        Inbox => (L::Inbox, &INBOX),
        Sent => (L::SentMail, &SEND),
        Drafts => (L::Drafts, &PEN),
        Archive => (L::ArchiveFolder, &ARCHIVE),
        Spam => (L::SpamFolder, &SPAM),
        Trash => (L::TrashFolder, &TRASH),
        AllMail => (L::AllMailFolder, &ALL),
        Starred => (L::FilterStarred, &STAR),
        Important => (L::ImportantFolder, &FLAG),
        Unread => (L::FilterUnread, &MAIL),
        Outbox => (L::OutboxFolder, &SEND),
        Custom | Unknown => return (&folder.name, &FOLDER),
    };
    (label.get(), icon)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    #[test]
    fn system_folders_follow_the_app_language_and_custom_folder_names_remain_literal() {
        let mut f = Folder {
            id: "opaque".into(),
            name: "Deleted Messages".into(),
            role: Trash,
            inbox: false,
        };
        for (locale, name) in [
            (Language::English, "Trash"),
            (Language::German, "Papierkorb"),
            (Language::French, "Corbeille"),
        ] {
            locale.activate();
            assert_eq!(presentation(&f).0, name);
            assert_eq!(presentation(&f).1.name, TRASH.name);
        }
        f.role = Custom;
        assert_eq!(presentation(&f).0, "Deleted Messages");
        Language::System.activate();
    }
}
