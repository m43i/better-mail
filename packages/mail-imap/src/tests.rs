use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

#[test]
fn icloud_can_list_mail_and_search_attachments_without_requesting_bodystructure() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let reader = BufReader::new(socket.try_clone().unwrap());
        let header = "Subject: Report\r\nContent-Type: multipart/mixed; boundary=a\r\n\r\n";
        let raw = format!(
            "{header}--a\r\nContent-Type: text/plain\r\n\r\nHello\r\n--a\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=report.pdf\r\n\r\nExample\r\n--a--\r\n"
        );
        let mut full_reads = 0;
        for line in reader.lines() {
            let line = line.unwrap();
            let (tag, command) = line.split_once(' ').unwrap();
            assert!(!command.contains("BODYSTRUCTURE"));
            if command.starts_with("SELECT ") {
                write!(socket, "* 1 EXISTS\r\n* OK [UIDVALIDITY 12] valid\r\n").unwrap();
            } else if command == "CAPABILITY" {
                write!(socket, "* CAPABILITY IMAP4rev1 SORT\r\n").unwrap();
            } else if command.starts_with("UID SORT ") {
                write!(socket, "* SORT 23\r\n").unwrap();
            } else if command.contains("BODY.PEEK[HEADER]") {
                write!(
                    socket,
                    "* 1 FETCH (UID 23 FLAGS () BODY[HEADER] {{{}}}\r\n{header})\r\n",
                    header.len()
                )
                .unwrap();
            } else if command == "UID FETCH 23 (UID BODY.PEEK[])" {
                full_reads += 1;
                write!(
                    socket,
                    "* 1 FETCH (UID 23 BODY[] {{{}}}\r\n{raw})\r\n",
                    raw.len()
                )
                .unwrap();
            } else {
                assert!(
                    command.starts_with("LOGIN "),
                    "unexpected command {command}"
                );
            }
            write!(socket, "{tag} OK completed\r\n").unwrap();
        }
        full_reads
    });

    let session = Client::new(Box::new(client) as Connection)
        .login("user", "pass")
        .unwrap();
    let mut mailbox = Imap {
        session,
        profile: Profile::ICloud,
        selected: None,
    };
    let page = mailbox.list("INBOX", "", None).unwrap();
    assert_eq!(page.messages[0].id, "12:23");
    assert_eq!(page.messages[0].has_attachments, None);
    let search = mail_core::MailSearch::parse("has:attachment").unwrap();
    let page = mailbox.search("INBOX", &search, None).unwrap();
    assert_eq!(page.messages[0].has_attachments, Some(true));
    drop(mailbox);
    assert_eq!(server.join().unwrap(), 1);
}

#[test]
fn explicit_roles_win_over_similar_names_and_icloud_defaults_win_among_aliases() {
    use FolderRole::*;
    let mut folders: Vec<_> = [
        ("Trash", Unknown),
        ("Deleted Messages", Unknown),
        ("Sent", Unknown),
        ("Sent Messages", Unknown),
        ("Projects/Spam", Unknown),
        ("Junk", Unknown),
        ("My quarantine", Spam),
    ]
    .into_iter()
    .map(|(name, role)| Folder {
        id: name.into(),
        name: name.into(),
        inbox: false,
        role,
    })
    .collect();
    resolve_aliases(&mut folders, Profile::ICloud);
    let roles: Vec<_> = folders.iter().map(Folder::effective_role).collect();
    assert_eq!(roles, [Custom, Trash, Custom, Sent, Custom, Custom, Spam]);
}

#[test]
fn trashing_a_message_should_address_iclouds_deleted_messages_as_one_folder() {
    for native_move in [false, true] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let reader = BufReader::new(socket.try_clone().unwrap());
            let mut mutations = Vec::new();
            for line in reader.lines() {
                let line = line.unwrap();
                let (tag, command) = line.split_once(' ').unwrap();
                let data = match command {
                    cmd if cmd.starts_with("LOGIN ") => "",
                    "SELECT \"INBOX\"" => "* 1 EXISTS\r\n* OK [UIDVALIDITY 12] valid\r\n",
                    "LIST \"\" *" => "* LIST () \"/\" \"Deleted Messages\"\r\n",
                    "CAPABILITY" if native_move => "* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n",
                    "CAPABILITY" => "* CAPABILITY IMAP4rev1 UIDPLUS\r\n",
                    cmd => {
                        mutations.push(cmd.to_owned());
                        if !matches!(
                            cmd,
                            "UID MOVE 23 \"Deleted Messages\""
                                | "UID COPY 23 \"Deleted Messages\""
                                | "UID STORE 23 +FLAGS.SILENT (\\Deleted)"
                                | "UID EXPUNGE 23"
                        ) {
                            write!(socket, "{tag} BAD Parse Error\r\n").unwrap();
                            continue;
                        }
                        ""
                    }
                };
                write!(socket, "{data}{tag} OK completed\r\n").unwrap();
            }
            mutations
        });
        let mut mailbox = Imap {
            session: Client::new(Box::new(client) as Connection)
                .login("user", "pass")
                .unwrap(),
            profile: Profile::ICloud,
            selected: None,
        };
        let result = mailbox.change("INBOX", "12:23", Change::Trash);
        drop(mailbox);
        let mutations = server.join().unwrap();
        result.unwrap();
        if native_move {
            assert_eq!(mutations, ["UID MOVE 23 \"Deleted Messages\""]);
        } else {
            assert_eq!(
                mutations,
                [
                    "UID COPY 23 \"Deleted Messages\"",
                    "UID STORE 23 +FLAGS.SILENT (\\Deleted)",
                    "UID EXPUNGE 23"
                ]
            );
        }
    }
}

#[test]
fn copy_destinations_should_preserve_wire_names_inside_a_quoted_argument() {
    assert_eq!(
        folder_name::copy_argument(r#"Archive/&AMQ- "old"\2026"#).unwrap(),
        r#""Archive/&AMQ- \"old\"\\2026""#
    );
    for name in ["line\nbreak", "carriage\rreturn", "embedded\0null"] {
        assert!(folder_name::copy_argument(name).is_err());
    }
}
