CREATE TABLE IF NOT EXISTS files(
 owner TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, mime TEXT NOT NULL,
 size INTEGER NOT NULL, checksum BLOB NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('staging','ready','deleting')),
 created INTEGER NOT NULL DEFAULT(unixepoch()), PRIMARY KEY(owner,id)
) STRICT;
