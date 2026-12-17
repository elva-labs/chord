-- The runs as v1.0.0-beta.26 keeps them.
BEGIN TRANSACTION;
CREATE TABLE allowed_rounds (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    folder TEXT,
    covers TEXT NOT NULL,
    at INTEGER NOT NULL,
    grant_of INTEGER NOT NULL,
    run_at INTEGER NOT NULL,
    who TEXT NOT NULL,
    time TEXT NOT NULL,
    touches TEXT
);
INSERT INTO "allowed_rounds" VALUES(1,'lead',2,'/work/app','{"folder": "/work/app", "on": "c1", "base": "b0"}',2000,1,1000,'Reviewer','change',NULL);
INSERT INTO "allowed_rounds" VALUES(2,'lead',2,'/work/other','{"folder": "/work/other", "on": "c2", "base": "b0"}',2000,1,1000,'Reviewer','change',NULL);
INSERT INTO "allowed_rounds" VALUES(3,'lead',2,'/work/app','{"folder": "/work/app", "on": "c1", "base": "b0"}',3000,2,1000,'Reviewer','change',NULL);
CREATE TABLE earlier_sessions (
    lead TEXT NOT NULL,
    token TEXT NOT NULL,
    session TEXT NOT NULL,
    PRIMARY KEY (token, session)
);
INSERT INTO "earlier_sessions" VALUES('lead','rev','session-before');
CREATE TABLE ended (
    lead TEXT PRIMARY KEY,
    at INTEGER NOT NULL
);
INSERT INTO "ended" VALUES('old',900);
CREATE TABLE gates (
    lead TEXT NOT NULL,
    id INTEGER NOT NULL,
    who TEXT NOT NULL,
    time TEXT NOT NULL,
    touches TEXT,
    rounds INTEGER NOT NULL,
    added INTEGER NOT NULL,
    PRIMARY KEY (lead, id)
);
INSERT INTO "gates" VALUES('lead',1,'Reviewer','plan',NULL,3,0);
INSERT INTO "gates" VALUES('lead',2,'Reviewer','change',NULL,3,0);
CREATE TABLE handed_over (
    lead TEXT PRIMARY KEY,
    line TEXT NOT NULL,
    covers TEXT NOT NULL,
    run_at INTEGER NOT NULL,
    at INTEGER NOT NULL
);
INSERT INTO "handed_over" VALUES('lead','PR #1 opened','[]',1000,1008);
CREATE TABLE keeps (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    verdict INTEGER NOT NULL,
    token TEXT NOT NULL,
    folder TEXT NOT NULL,
    seen TEXT NOT NULL,
    base TEXT,
    reason TEXT NOT NULL,
    at INTEGER NOT NULL
);
INSERT INTO "keeps" VALUES(1,'lead',2,2,'rev','/work/app','c1','b0','A comment only.',1007);
CREATE TABLE members (
    token TEXT PRIMARY KEY,
    lead TEXT NOT NULL,
    agent TEXT NOT NULL,
    session TEXT,
    reads_only INTEGER NOT NULL,
    brief TEXT NOT NULL,
    folder TEXT NOT NULL,
    base TEXT
, shallow TEXT);
INSERT INTO "members" VALUES('rev','lead','Reviewer','session-now',1,'Review it.','/work/app','b0','u1');
CREATE TABLE migrations (
    number INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    at INTEGER NOT NULL
);
INSERT INTO "migrations" VALUES(1,'as released',1001);
INSERT INTO "migrations" VALUES(2,'followed branch',1002);
CREATE TABLE passes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    folder TEXT,
    approval INTEGER,
    waived_at INTEGER,
    verdict INTEGER NOT NULL,
    allowance INTEGER NOT NULL,
    carried TEXT NOT NULL,
    run_at INTEGER NOT NULL,
    who TEXT NOT NULL,
    time TEXT NOT NULL,
    touches TEXT
);
INSERT INTO "passes" VALUES(1,'lead',1,NULL,1,NULL,1,0,'[]',1000,'Reviewer','plan',NULL);
CREATE TABLE plans (
    lead TEXT NOT NULL,
    version INTEGER NOT NULL,
    text TEXT NOT NULL,
    paths TEXT NOT NULL,
    hash TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (lead, version)
);
INSERT INTO "plans" VALUES('lead',1,'Fix it.','[]','h1',1001);
INSERT INTO "plans" VALUES('lead',2,'Fix it well.','["src/main.rs"]','h2',1002);
CREATE TABLE runs (
    lead TEXT PRIMARY KEY,
    team TEXT NOT NULL,
    folder TEXT NOT NULL,
    base TEXT,
    at INTEGER NOT NULL
, followed TEXT, landed TEXT, pushed TEXT);
INSERT INTO "runs" VALUES('lead','{"name": "Quick fix", "members": [{"agent": "Reviewer"}], "gates": [{"who": "Reviewer", "when": "plan"}, {"who": "Reviewer", "when": "change"}]}','/work/app','b0',1000,'{"remote":"origin","url":"/work/origin.git","branch":"main","settings":"s1","tip":"b0","shallow":"u1"}','b1','c1');
INSERT INTO "runs" VALUES('old','{"name": "Quick fix", "members": [{"agent": "Reviewer"}], "gates": [{"who": "Reviewer", "when": "plan"}, {"who": "Reviewer", "when": "change"}]}','/work/app',NULL,500,NULL,NULL,NULL);
CREATE TABLE verdicts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    token TEXT NOT NULL,
    agent TEXT NOT NULL,
    agent_version TEXT,
    seen TEXT NOT NULL,
    plan INTEGER,
    brief TEXT NOT NULL,
    approved INTEGER NOT NULL,
    findings TEXT NOT NULL,
    at INTEGER NOT NULL,
    folder TEXT,
    base TEXT,
    follow_ups TEXT,
    tree TEXT,
    tree_base TEXT
);
INSERT INTO "verdicts" VALUES(1,'lead',1,'rev','Reviewer','v','h2',2,'Review it.',1,'',1003,NULL,NULL,'Rename it.',NULL,NULL);
INSERT INTO "verdicts" VALUES(2,'lead',2,'rev','Reviewer',NULL,'c1',NULL,'Review it.',0,'Not yet.',1004,'/work/app','b0',NULL,'t1','b0');
CREATE TABLE waived (
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    reason TEXT NOT NULL,
    at INTEGER NOT NULL,
    covers TEXT NOT NULL,
    run_at INTEGER NOT NULL,
    who TEXT NOT NULL,
    time TEXT NOT NULL,
    touches TEXT,
    PRIMARY KEY (lead, gate)
);
INSERT INTO "waived" VALUES('lead',2,'Looked at it myself.',1006,'[{"folder": "/work/app", "on": "c1", "base": "b0"}]',1000,'Reviewer','change',NULL);
CREATE TABLE waivers (
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    reason TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (lead, gate)
);
INSERT INTO "waivers" VALUES('lead',1,'Kept the older way.',1005);
CREATE INDEX members_by_lead ON members (lead);
CREATE INDEX earlier_sessions_by_lead ON earlier_sessions (lead);
CREATE INDEX verdicts_by_gate ON verdicts (lead, gate, id);
CREATE INDEX allowed_rounds_by_gate ON allowed_rounds (lead, gate, id);
CREATE INDEX passes_by_gate ON passes (lead, gate, id);
CREATE INDEX keeps_by_gate ON keeps (lead, gate, id);
DELETE FROM "sqlite_sequence";
INSERT INTO "sqlite_sequence" VALUES('allowed_rounds',3);
INSERT INTO "sqlite_sequence" VALUES('keeps',1);
INSERT INTO "sqlite_sequence" VALUES('passes',1);
INSERT INTO "sqlite_sequence" VALUES('verdicts',7);
COMMIT;
PRAGMA user_version = 1;
