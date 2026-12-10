//! SMTP submission over implicit TLS or mandatory STARTTLS.
use lettre::{SmtpTransport, Transport, transport::smtp::authentication::Credentials};
use mail_core::{Draft, Endpoint, Outbox, Result, service};

pub struct Smtp(SmtpTransport);
impl Smtp {
    pub fn new(server: &Endpoint, user: &str, password: &str) -> Result<Self> {
        let builder = if server.starttls {
            SmtpTransport::starttls_relay(&server.host)
        } else {
            SmtpTransport::relay(&server.host)
        };
        let mut builder = builder.map_err(service("SMTP"))?;
        if let Some(pem) = &server.bridge_certificate {
            use lettre::transport::smtp::client::{
                Certificate, CertificateStore, Tls, TlsParameters,
            };
            server.validate()?;
            let cert =
                Certificate::from_pem(pem.as_bytes()).map_err(service("Bridge certificate"))?;
            let tls = TlsParameters::builder(server.host.clone())
                .certificate_store(CertificateStore::None)
                .add_root_certificate(cert)
                .build()
                .map_err(service("Bridge TLS"))?;
            builder = builder.tls(if server.starttls {
                Tls::Required(tls)
            } else {
                Tls::Wrapper(tls)
            });
        }
        Ok(Self(
            builder
                .port(server.port)
                .credentials(Credentials::new(user.into(), password.into()))
                .build(),
        ))
    }
    pub fn verify(&self) -> Result<()> {
        if self.0.test_connection().map_err(service("SMTP login"))? {
            Ok(())
        } else {
            Err(mail_core::MailError::Invalid(
                "SMTP connection closed.".into(),
            ))
        }
    }
    pub fn submit(&self, from: &str, draft: &Draft) -> Result<Vec<u8>> {
        let message = draft.mime(from, false)?;
        self.submit_message(&message)
    }
    pub fn submit_message(&self, message: &lettre::Message) -> Result<Vec<u8>> {
        self.0.send(message).map_err(service("SMTP submission"))?;
        Ok(message.formatted())
    }
}
impl Outbox for Smtp {
    fn send(&mut self, from: &str, draft: &Draft) -> Result<()> {
        self.submit(from, draft).map(|_| ())
    }
}
