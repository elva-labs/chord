//! The runs' tables as the first Chord with numbered migrations finds or
//! makes them.
//!
//! A store made before migrations were numbered has any mix of these
//! tables, some with fewer columns and some with columns added one at a
//! time, so each table that is not as a new store has it is made again
//! with its rows.

use rusqlite::Connection;

use super::remake;

/// A table's name, the statement that makes it, and what its rows take for a
/// column they were kept without.
type Table = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// The tables as a new store has them.
///
/// A waiver kept without the run and the gate it was given in names run 0,
/// which no run began at, so it passes no gate.
const TABLES: &[Table] = &[
    (
        "runs",
        "CREATE TABLE runs (
            lead TEXT PRIMARY KEY,
            team TEXT NOT NULL,
            folder TEXT NOT NULL,
            base TEXT,
            at INTEGER NOT NULL
        )",
        &[],
    ),
    (
        "members",
        "CREATE TABLE members (
            token TEXT PRIMARY KEY,
            lead TEXT NOT NULL,
            agent TEXT NOT NULL,
            session TEXT,
            reads_only INTEGER NOT NULL,
            brief TEXT NOT NULL,
            folder TEXT NOT NULL,
            base TEXT
        )",
        &[],
    ),
    (
        "earlier_sessions",
        "CREATE TABLE earlier_sessions (
            lead TEXT NOT NULL,
            token TEXT NOT NULL,
            session TEXT NOT NULL,
            PRIMARY KEY (token, session)
        )",
        &[],
    ),
    (
        "gates",
        "CREATE TABLE gates (
            lead TEXT NOT NULL,
            id INTEGER NOT NULL,
            who TEXT NOT NULL,
            time TEXT NOT NULL,
            touches TEXT,
            rounds INTEGER NOT NULL,
            added INTEGER NOT NULL,
            PRIMARY KEY (lead, id)
        )",
        &[],
    ),
    (
        "plans",
        "CREATE TABLE plans (
            lead TEXT NOT NULL,
            version INTEGER NOT NULL,
            text TEXT NOT NULL,
            paths TEXT NOT NULL,
            hash TEXT NOT NULL,
            at INTEGER NOT NULL,
            PRIMARY KEY (lead, version)
        )",
        &[],
    ),
    (
        "verdicts",
        "CREATE TABLE verdicts (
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
        )",
        &[],
    ),
    (
        "waivers",
        "CREATE TABLE waivers (
            lead TEXT NOT NULL,
            gate INTEGER NOT NULL,
            reason TEXT NOT NULL,
            at INTEGER NOT NULL,
            PRIMARY KEY (lead, gate)
        )",
        &[],
    ),
    (
        "waived",
        "CREATE TABLE waived (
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
        )",
        &[("run_at", "0"), ("who", "''"), ("time", "''")],
    ),
    (
        "allowed_rounds",
        "CREATE TABLE allowed_rounds (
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
        )",
        &[("grant_of", "0")],
    ),
    (
        "passes",
        "CREATE TABLE passes (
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
        )",
        &[],
    ),
    (
        "keeps",
        "CREATE TABLE keeps (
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
        )",
        &[],
    ),
    (
        "handed_over",
        "CREATE TABLE handed_over (
            lead TEXT PRIMARY KEY,
            line TEXT NOT NULL,
            covers TEXT NOT NULL,
            run_at INTEGER NOT NULL,
            at INTEGER NOT NULL
        )",
        &[],
    ),
    (
        "ended",
        "CREATE TABLE ended (
            lead TEXT PRIMARY KEY,
            at INTEGER NOT NULL
        )",
        &[],
    ),
];

const INDEXES: &str = "
    CREATE INDEX IF NOT EXISTS members_by_lead ON members (lead);
    CREATE INDEX IF NOT EXISTS earlier_sessions_by_lead ON earlier_sessions (lead);
    CREATE INDEX IF NOT EXISTS verdicts_by_gate ON verdicts (lead, gate, id);
    CREATE INDEX IF NOT EXISTS allowed_rounds_by_gate ON allowed_rounds (lead, gate, id);
    CREATE INDEX IF NOT EXISTS passes_by_gate ON passes (lead, gate, id);
    CREATE INDEX IF NOT EXISTS keeps_by_gate ON keeps (lead, gate, id);
";

/// Names the grant of each allowance that names none, as 0. The allowances
/// of one click were given on one gate at one time, and the first of them
/// by id names their grant, counted on from the highest grant the store
/// holds, `?1`. So each click counts once, no two count as one, and none is
/// taken for a grant given since: a build that names grants numbers a new
/// one from the highest, so in a store whose column was added by hand with
/// 0 for its rows, the clicks after it were numbered from 1.
const NAME_GRANTS: &str = "
    UPDATE allowed_rounds SET grant_of = ?1 +
        (SELECT MIN(a.id) FROM allowed_rounds a
         WHERE a.lead = allowed_rounds.lead AND a.gate = allowed_rounds.gate
             AND a.run_at = allowed_rounds.run_at AND a.at = allowed_rounds.at)
    WHERE grant_of = 0
";

pub fn run(conn: &Connection) -> rusqlite::Result<()> {
    for (table, made, fill) in TABLES {
        conn.execute_batch(&made.replacen("CREATE TABLE", "CREATE TABLE IF NOT EXISTS", 1))?;
        remake(conn, table, made, fill)?;
    }
    conn.execute_batch(INDEXES)?;
    let highest: i64 = conn.query_row(
        "SELECT COALESCE(MAX(grant_of), 0) FROM allowed_rounds",
        [],
        |row| row.get(0),
    )?;
    conn.execute(NAME_GRANTS, [highest]).map(|_| ())
}
