-- The notes as v1.0.0-beta.6 keeps them.
BEGIN TRANSACTION;
CREATE TABLE briefs (
    owner TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    at INTEGER NOT NULL
);
INSERT INTO "briefs" VALUES('token','A login.',1000);
CREATE TABLE notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    body TEXT NOT NULL,
    at INTEGER NOT NULL,
    replaces INTEGER,
    replaced_by INTEGER,
    reads INTEGER NOT NULL DEFAULT 0
);
INSERT INTO "notes" VALUES(1,'token','The seam','It is at the wire.','For tests.',1001,NULL,2,3);
INSERT INTO "notes" VALUES(2,'token','The seam moved','It is in the core.','',1002,1,NULL,0);
DELETE FROM "sqlite_sequence";
INSERT INTO "sqlite_sequence" VALUES('notes',9);
CREATE INDEX notes_by_owner ON notes (owner, id);
COMMIT;
PRAGMA user_version = 0;
