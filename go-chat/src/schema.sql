CREATE TABLE IF NOT EXISTS sessions(
 digest TEXT PRIMARY KEY, owner TEXT NOT NULL, expires INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS chats(
 owner TEXT NOT NULL, id TEXT NOT NULL, body TEXT NOT NULL CHECK(json_valid(body)),
 updated REAL NOT NULL, PRIMARY KEY(owner,id)
) STRICT;
CREATE INDEX IF NOT EXISTS history ON chats(owner,updated DESC);
CREATE TABLE IF NOT EXISTS files(
 owner TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, mime TEXT NOT NULL,
 data BLOB NOT NULL, created INTEGER NOT NULL DEFAULT(unixepoch()), PRIMARY KEY(owner,id)
) STRICT;

-- Each address has one permanent Google subject after first sign-in. Revoking
-- access never frees an address for a different Google account.
CREATE TABLE IF NOT EXISTS accounts(
 id TEXT PRIMARY KEY, email TEXT NOT NULL UNIQUE, google_sub TEXT UNIQUE,
 allowed INTEGER NOT NULL DEFAULT 1 CHECK(allowed IN (0,1)),
 profile TEXT UNIQUE,
 CHECK ((id = 'owner') = (profile IS 'owner')),
 CHECK (id != 'owner' OR allowed = 1)
) STRICT;
CREATE INDEX IF NOT EXISTS sessions_by_owner ON sessions(owner);

CREATE TABLE IF NOT EXISTS login_attempts(
 state TEXT PRIMARY KEY, browser TEXT NOT NULL, nonce TEXT NOT NULL,
 verifier TEXT NOT NULL, expires INTEGER NOT NULL
) STRICT;
