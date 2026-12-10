use crate::Credentials;
use mail_core::Uuid;
use mail_core::{Result, service};
use orion::aead::{self, SecretKey};
use rusqlite::{Connection, params};

// Store a fixed-size wrapping key in the OS keyring. Some OAuth responses exceed the
// native Windows credential size limit. Replacing the sealed value is a SQLite transaction.
pub(super) fn write(
    db: &Connection,
    id: Uuid,
    key: &SecretKey,
    credentials: &Credentials,
) -> Result<()> {
    let bytes = serde_json::to_vec(credentials).map_err(service("Credentials"))?;
    let sealed = aead::seal(key, &bytes).map_err(service("Protect credentials"))?;
    db.execute(
        "INSERT OR REPLACE INTO credentials(account,sealed) VALUES(?,?)",
        params![id.to_string(), sealed],
    )
    .map_err(service("Credential store"))?;
    Ok(())
}
pub(super) fn read(db: &Connection, id: Uuid, key: &SecretKey) -> Result<Credentials> {
    let sealed: Vec<u8> = db
        .query_row(
            "SELECT sealed FROM credentials WHERE account=?",
            [id.to_string()],
            |r| r.get(0),
        )
        .map_err(service("Credential store"))?;
    let bytes = aead::open(key, &sealed).map_err(service("Unlock credentials"))?;
    serde_json::from_slice(&bytes).map_err(service("Credentials"))
}
