-- The runs as v1.0.0-beta.9 keeps them.
BEGIN TRANSACTION;
CREATE TABLE runs (
    lead TEXT PRIMARY KEY,
    team TEXT NOT NULL,
    folder TEXT NOT NULL,
    base TEXT,
    at INTEGER NOT NULL
);
INSERT INTO "runs" VALUES('lead','{"name": "Quick fix", "members": [{"agent": "Reviewer"}], "gates": [{"who": "Reviewer", "when": "plan"}, {"who": "Reviewer", "when": "change"}]}','/work/app','b0',1000);
INSERT INTO "runs" VALUES('old','{"name": "Quick fix", "members": [{"agent": "Reviewer"}], "gates": [{"who": "Reviewer", "when": "plan"}, {"who": "Reviewer", "when": "change"}]}','/work/app',NULL,500);
CREATE TABLE members (
    token TEXT PRIMARY KEY,
    lead TEXT NOT NULL,
    agent TEXT NOT NULL,
    session TEXT,
    reads_only INTEGER NOT NULL,
    brief TEXT NOT NULL,
    folder TEXT NOT NULL,
    base TEXT
);
INSERT INTO "members" VALUES('rev','lead','Reviewer','session-now',1,'Review it.','/work/app','b0');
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
    folder TEXT
);
INSERT INTO "verdicts" VALUES(1,'lead',1,'rev','Reviewer','v','h2',2,'Review it.',1,'',1003,NULL);
INSERT INTO "verdicts" VALUES(2,'lead',2,'rev','Reviewer',NULL,'c1',NULL,'Review it.',0,'Not yet.',1004,'/work/app');
CREATE TABLE waivers (
    lead TEXT NOT NULL,
    gate INTEGER NOT NULL,
    reason TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (lead, gate)
);
INSERT INTO "waivers" VALUES('lead',1,'Kept the older way.',1005);
CREATE TABLE ended (
    lead TEXT PRIMARY KEY,
    at INTEGER NOT NULL
);
INSERT INTO "ended" VALUES('old',900);
DELETE FROM "sqlite_sequence";
INSERT INTO "sqlite_sequence" VALUES('verdicts',7);
CREATE INDEX members_by_lead ON members (lead);
CREATE INDEX verdicts_by_gate ON verdicts (lead, gate, id);
COMMIT;
PRAGMA user_version = 1;
