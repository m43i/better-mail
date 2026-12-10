CREATE TABLE IF NOT EXISTS threads(id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '', pile TEXT NOT NULL DEFAULT 'inbox');
CREATE TABLE IF NOT EXISTS thread_keys(account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    key TEXT NOT NULL, thread TEXT NOT NULL REFERENCES threads(id), PRIMARY KEY(account,key));
CREATE TABLE IF NOT EXISTS thread_messages(account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder TEXT NOT NULL, remote TEXT NOT NULL, thread TEXT NOT NULL REFERENCES threads(id), data BLOB NOT NULL,
    PRIMARY KEY(account,folder,remote));
CREATE INDEX IF NOT EXISTS thread_messages_by_thread ON thread_messages(thread);
CREATE INDEX IF NOT EXISTS thread_keys_by_thread ON thread_keys(thread);
CREATE TABLE IF NOT EXISTS filing_rules(
    id TEXT NOT NULL PRIMARY KEY, account TEXT REFERENCES accounts(id) ON DELETE CASCADE,
    sender TEXT NOT NULL, subject TEXT NOT NULL, destination TEXT NOT NULL CHECK(destination IN ('later','aside','feed','paper')), enabled INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS rule_receipts(account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    identity TEXT NOT NULL, PRIMARY KEY(account,identity));
CREATE TABLE IF NOT EXISTS manually_filed_threads(thread TEXT PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS screened_accounts(account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    since INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS sender_decisions(sender TEXT PRIMARY KEY COLLATE NOCASE,
    destination TEXT NOT NULL CHECK(destination IN ('inbox','feed','paper','out')));

CREATE TRIGGER IF NOT EXISTS remove_local_body AFTER DELETE ON thread_messages BEGIN
    DELETE FROM cache WHERE account=OLD.account AND kind='letter' AND folder=OLD.folder AND resource=OLD.remote;
END;
