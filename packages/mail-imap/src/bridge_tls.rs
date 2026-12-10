//! Account-scoped trust for the public certificate exported by Proton Mail Bridge.
use imap::{Client, Connection};
use mail_core::{Endpoint, MailError, Result, service};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

pub(super) fn connect(server: &Endpoint, pem: &str) -> Result<Client<Connection>> {
    server.validate()?;
    let mut stream =
        TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).map_err(service("Bridge IMAP"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(service("Bridge IMAP"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(service("Bridge IMAP"))?;
    if server.starttls {
        let mut reader = BufReader::new(&mut stream);
        if !line_starts_with(&mut reader, &["*", "OK"])? {
            return Err(MailError::Invalid(
                "Unexpected Bridge IMAP greeting.".into(),
            ));
        }
        reader
            .get_mut()
            .write_all(b"BM1 STARTTLS\r\n")
            .map_err(service("Bridge IMAP"))?;
        if !line_starts_with(&mut reader, &["BM1", "OK"])? {
            return Err(MailError::Invalid(
                "Bridge IMAP did not accept STARTTLS.".into(),
            ));
        }
    }
    let cert =
        native_tls::Certificate::from_pem(pem.as_bytes()).map_err(service("Bridge certificate"))?;
    let connector = native_tls::TlsConnector::builder()
        .disable_built_in_roots(true)
        .add_root_certificate(cert)
        .build()
        .map_err(service("Bridge TLS"))?;
    let tls = connector
        .connect(&server.host, stream)
        .map_err(service("Bridge TLS"))?;
    let mut client = Client::new(Box::new(tls) as Connection);
    if !server.starttls {
        client.read_greeting().map_err(service("Bridge IMAP"))?;
    }
    Ok(client)
}

fn line_starts_with(reader: &mut impl BufRead, prefix: &[&str]) -> Result<bool> {
    let mut line = Vec::new();
    reader
        .take(8192)
        .read_until(b'\n', &mut line)
        .map_err(service("Bridge IMAP"))?;
    let mut words = line.split(|c| c.is_ascii_whitespace());
    Ok(line.ends_with(b"\r\n")
        && prefix.iter().all(|word| {
            words
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(word.as_bytes()))
        }))
}
