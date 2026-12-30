use super::*;
use crate::run::Runs;
use crate::scratch::Scratch;
use sha2::{Digest, Sha256};

/// Each released store, as its Chord keeps it, with a row in every table.
/// One is added when a release changes the tables.
const RELEASED: &[(&Store, &str, &str)] = &[
    (
        &RUNS,
        "v1.0.0-beta.9",
        include_str!("fixtures/runs-v1.0.0-beta.9.sql"),
    ),
    (
        &RUNS,
        "v1.0.0-beta.13",
        include_str!("fixtures/runs-v1.0.0-beta.13.sql"),
    ),
    (
        &RUNS,
        "v1.0.0-beta.16",
        include_str!("fixtures/runs-v1.0.0-beta.16.sql"),
    ),
    (
        &RUNS,
        "v1.0.0-beta.20",
        include_str!("fixtures/runs-v1.0.0-beta.20.sql"),
    ),
    (
        &RUNS,
        "v1.0.0-beta.21",
        include_str!("fixtures/runs-v1.0.0-beta.21.sql"),
    ),
    (
        &RUNS,
        "v1.0.0-beta.22",
        include_str!("fixtures/runs-v1.0.0-beta.22.sql"),
    ),
    (
        &RUNS,
        "v1.0.0-beta.26",
        include_str!("fixtures/runs-v1.0.0-beta.26.sql"),
    ),
    (
        &NOTES,
        "v1.0.0-beta.6",
        include_str!("fixtures/notes-v1.0.0-beta.6.sql"),
    ),
    (
        &NOTES,
        "v1.0.0-beta.20",
        include_str!("fixtures/notes-v1.0.0-beta.20.sql"),
    ),
    (
        &NOTES,
        "v1.0.0-beta.21",
        include_str!("fixtures/notes-v1.0.0-beta.21.sql"),
    ),
    (
        &NOTES,
        "v1.0.0-beta.22",
        include_str!("fixtures/notes-v1.0.0-beta.22.sql"),
    ),
];

/// Every migration as it was written, and the tables there are once it has
/// run: its store, number and name, then the two digests, which
/// [`digests`] gives.
const WRITTEN: &[(&str, i64, &str, &str, &str)] = &[
    (
        "window",
        1,
        "records",
        "4c6bffedd2457818",
        "797f03e0ce4a4dc3",
    ),
    (
        "notes",
        2,
        "brief history",
        "f81aaf9e3888fbee",
        "61379c8ebba7bd13",
    ),
    (
        "runs",
        8,
        "taken messages",
        "2f55912a14f5cda8",
        "46a16decc2978a76",
    ),
    (
        "runs",
        9,
        "mailed messages",
        "4d620b12009d1620",
        "eb0c7a658b072eb9",
    ),
    (
        "runs",
        10,
        "messages that moved",
        "fef5a42a145fe097",
        "517d8cec2cb7b03e",
    ),
    (
        "runs",
        11,
        "taken answers",
        "a33d1d4517b082e9",
        "53e513e55be0752b",
    ),
    (
        "runs",
        12,
        "taken parts",
        "fdb950ff7f8c6002",
        "54c045df332f5f15",
    ),
    (
        "runs",
        14,
        "approval rounds",
        "5523b3e3eeba94b4",
        "c3cb08af5c035444",
    ),
    (
        "runs",
        13,
        "untold messages",
        "c4a8a56286f0bb5a",
        "2ffacc196be52934",
    ),
    (
        "notifications",
        4,
        "question identity",
        "08dc8f2a37046267",
        "88c67dd3d3b3a94a",
    ),
    (
        "notifications",
        3,
        "turn question",
        "5e77df7ad3dae816",
        "ba6191ece847d55f",
    ),
    (
        "notifications",
        2,
        "chat tokens",
        "ff697c48165bc5e8",
        "4874dac94ba66448",
    ),
    (
        "notifications",
        1,
        "waits",
        "c1619a5d4a6d0865",
        "3cb172cf48473215",
    ),
    (
        "runs",
        7,
        "push evidence",
        "0f9716b4750ba9f5",
        "d0cbc1df6d9dd634",
    ),
    (
        "runs",
        6,
        "starting checkouts",
        "3f6a3b8318cb0b2e",
        "14cad4dc95b6f8ba",
    ),
    (
        "runs",
        5,
        "review attempts",
        "3b549ca24f3dde3c",
        "0d2f482d89b8ffac",
    ),
    (
        "runs",
        1,
        "as released",
        "ba0a0d82b7b95d79",
        "2a735e37e3d55a3f",
    ),
    (
        "runs",
        2,
        "followed branch",
        "538aa766615a8fc8",
        "d913c86041374e40",
    ),
    (
        "runs",
        3,
        "turn starts",
        "43001b1ce01ee692",
        "ff05901f6f95c75e",
    ),
    (
        "runs",
        4,
        "other repositories",
        "8c4f9490dd6c1d62",
        "d880c91a7044cf1c",
    ),
    (
        "notes",
        1,
        "as released",
        "6528547312296267",
        "8ddac369cc57f3e7",
    ),
];

/// The runs as the last release before numbered migrations keeps them.
fn beta_22() -> &'static str {
    RELEASED
        .iter()
        .find(|(store, release, _)| store.name == RUNS.name && *release == "v1.0.0-beta.22")
        .unwrap()
        .2
}

const ALL: [(&str, &Store); 4] = [
    ("window", &WINDOW),
    ("notifications", &NOTIFICATIONS),
    ("runs", &RUNS),
    ("notes", &NOTES),
];

/// Allowances kept with no grant, as a build from before grants were named
/// made the table.
const WITHOUT_GRANTS: &str = "ALTER TABLE allowed_rounds DROP COLUMN grant_of;";

/// The same with the column added by hand, which leaves every grant 0.
const GRANTS_BY_HAND: &str = "ALTER TABLE allowed_rounds DROP COLUMN grant_of;
    ALTER TABLE allowed_rounds ADD COLUMN grant_of INTEGER NOT NULL DEFAULT 0;";

fn digest(text: &str) -> String {
    let sum = Sha256::digest(text.replace("\r\n", "\n").as_bytes());
    hex::encode(sum)[..16].to_string()
}

/// A store's file in a folder of its own, holding what `made` makes.
fn kept(label: &str, made: &str) -> (Scratch, PathBuf) {
    let dir = Scratch::new(label);
    let file = dir.join("store.db");
    Connection::open(&file)
        .unwrap()
        .execute_batch(made)
        .unwrap();
    (dir, file)
}

/// Every row of every table there, read as text, without the record of the
/// migrations, which says when each ran.
fn rows(conn: &Connection) -> BTreeMap<String, Vec<String>> {
    rows_as(conn, &layout(conn).0)
}

/// Every row of each of `tables`, read as text in the columns it names.
fn rows_as(
    conn: &Connection,
    tables: &BTreeMap<String, Vec<Column>>,
) -> BTreeMap<String, Vec<String>> {
    tables
        .iter()
        .map(|(table, columns)| {
            // By name, so a table whose columns stand in another order
            // reads the same.
            let mut names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
            names.sort_unstable();
            let each = names
                .iter()
                .map(|name| format!("'{name}=' || quote({name})"))
                .collect::<Vec<_>>()
                .join(" || ' ' || ");
            let mut statement = conn
                .prepare(&format!("SELECT {each} FROM {table} ORDER BY rowid"))
                .unwrap();
            let read = statement
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            (table.clone(), read)
        })
        .collect()
}

/// The columns of each table and the names of the indexes, which is what
/// two stores have in common when they are the same.
fn layout(conn: &Connection) -> (BTreeMap<String, Vec<Column>>, Vec<String>) {
    let shape = Shape::of(conn).unwrap();
    (
        shape
            .tables
            .into_iter()
            .map(|(table, (_, columns))| (table, columns))
            .collect(),
        shape.indexes.into_keys().collect(),
    )
}

fn new_store(store: &Store) -> (Scratch, Connection) {
    let dir = Scratch::new("store-new");
    let conn = store.open(&dir.join("store.db")).unwrap();
    (dir, conn)
}

/// Writes a row to every table, every column of it given, reads it back and
/// takes it away.
fn write_and_read_every_table(conn: &Connection) {
    for (table, (_, columns)) in Shape::of(conn).unwrap().tables {
        let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
        let values: Vec<&str> = columns
            .iter()
            .map(|c| {
                if c.kind == "INTEGER" {
                    "987654"
                } else {
                    "'written'"
                }
            })
            .collect();
        let write = Transaction::new_unchecked(conn, TransactionBehavior::Immediate).unwrap();
        write
            .execute(
                &format!(
                    "INSERT INTO {table} ({}) VALUES ({})",
                    names.join(", "),
                    values.join(", ")
                ),
                [],
            )
            .unwrap_or_else(|e| panic!("{table} takes no row: {e}"));
        let same: Vec<String> = names
            .iter()
            .zip(&values)
            .map(|(name, value)| format!("{name} = {value}"))
            .collect();
        let found: i64 = write
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE {}", same.join(" AND ")),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(found, 1, "{table}");
        write.rollback().unwrap();
    }
}

#[test]
fn every_released_store_becomes_the_current_one_and_keeps_its_rows() {
    for (store, release, made) in RELEASED {
        let (_dir, file) = kept("store-released", made);
        let (had, before) = {
            let old = Connection::open(&file).unwrap();
            (layout(&old).0, rows(&old))
        };
        let conn = store.open(&file).unwrap();
        let (_new, new) = new_store(store);
        assert_eq!(layout(&conn), layout(&new), "{} of {release}", store.name);
        let after = rows_as(&conn, &had);
        for (table, held) in &before {
            assert!(!held.is_empty(), "{table} of {release} has a row to keep");
            assert_eq!(&after[table], held, "{table} of {release}");
        }
        let whole = rows(&conn);
        write_and_read_every_table(&conn);
        assert_eq!(rows(&conn), whole);
        assert!(backup_of(&file).is_file(), "{release}");
    }
}

#[test]
fn a_run_released_before_is_read_and_goes_on() {
    for (_, release, made) in RELEASED.iter().filter(|(s, ..)| s.name == RUNS.name) {
        let home = Scratch::new("store-run-home");
        let folder = crate::run::folder(home.path());
        std::fs::create_dir_all(&folder).unwrap();
        let old = Connection::open(folder.join(crate::run::FILE)).unwrap();
        old.execute_batch(made).unwrap();
        drop(old);
        let runs = Runs::open(home.path()).unwrap();
        assert_eq!(
            runs.run("lead").unwrap().unwrap().team.name,
            "Quick fix",
            "{release}"
        );
        assert_eq!(runs.run("old").unwrap(), None, "{release}");
        assert_eq!(runs.members("lead").unwrap().len(), 1);
        assert_eq!(runs.gates("lead").unwrap().len(), 2);
        assert_eq!(runs.latest_plan("lead").unwrap().unwrap().version, 2);
        assert_eq!(runs.verdicts("lead").unwrap().len(), 2);
        let grants: Vec<i64> = runs
            .allowances("lead")
            .unwrap()
            .iter()
            .map(|given| given.grant)
            .collect();
        let had: &[i64] = if made.contains("CREATE TABLE allowed_rounds") {
            &[1, 1, 2]
        } else {
            &[]
        };
        assert_eq!(grants, had, "{release}");
        assert!(
            crate::run::state(home.path(), "lead").unwrap().is_some(),
            "{release}"
        );
        let plan = crate::run::plan(home.path(), "lead", "Fix it better.", &[]).unwrap();
        assert_eq!(plan.version, 3, "{release}");
    }
}

#[test]
fn a_store_whose_allowances_name_no_grant_gets_one_for_each_click() {
    let released = beta_22();
    // The third click given after the column was added by hand, by a build
    // that numbers a grant from the highest, which was 0.
    let click_since =
        format!("{GRANTS_BY_HAND}UPDATE allowed_rounds SET grant_of = 1 WHERE id = 3;");
    for (change, version, named) in [
        (WITHOUT_GRANTS, 1, [1, 1, 3]),
        (GRANTS_BY_HAND, 1, [1, 1, 3]),
        (WITHOUT_GRANTS, 0, [1, 1, 3]),
        (click_since.as_str(), 1, [2, 2, 1]),
    ] {
        let made = format!("{released}{change}PRAGMA user_version = {version};");
        let (_dir, file) = kept("store-grants", &made);
        let conn = RUNS.open(&file).unwrap();
        let (_new, new) = new_store(&RUNS);
        assert_eq!(layout(&conn), layout(&new), "{change}");
        let grants: Vec<i64> = conn
            .prepare("SELECT grant_of FROM allowed_rounds ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(grants, named, "{change}");
        assert_eq!(user_version(&conn).unwrap(), 1);
        write_and_read_every_table(&conn);
    }
}

#[test]
fn a_store_with_any_one_of_its_tables_or_later_columns_missing_becomes_the_current_one() {
    let released = beta_22();
    let (_new, new) = new_store(&RUNS);
    let mut changes: Vec<String> = Shape::of(&new)
        .unwrap()
        .tables
        .keys()
        .map(|table| format!("DROP TABLE IF EXISTS {table};"))
        .collect();
    for (table, columns) in [
        ("verdicts", &["base", "follow_ups", "tree", "tree_base"][..]),
        ("waived", &["run_at", "who", "time", "touches"]),
        ("allowed_rounds", &["grant_of"]),
    ] {
        for from in 0..columns.len() {
            let dropped: String = columns[from..]
                .iter()
                .map(|column| format!("ALTER TABLE {table} DROP COLUMN {column};"))
                .collect();
            changes.push(dropped);
        }
    }
    for change in changes {
        let (_dir, file) = kept("store-mix", &format!("{released}{change}"));
        let conn = RUNS.open(&file).unwrap();
        assert_eq!(layout(&conn), layout(&new), "{change}");
        write_and_read_every_table(&conn);
    }
}

#[test]
fn an_id_once_given_is_not_given_again_after_a_table_is_made_again() {
    let made = format!("{}ALTER TABLE verdicts DROP COLUMN base;", beta_22());
    let (_dir, file) = kept("store-ids", &made);
    let conn = RUNS.open(&file).unwrap();
    let next: i64 = conn
        .query_row(
            "INSERT INTO verdicts (lead, gate, token, agent, seen, brief, approved, findings, at)
             VALUES ('lead', 1, 'rev', 'Reviewer', 'h2', '', 1, '', 0) RETURNING id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(next, 8, "the release had given ids up to 7");
}

#[test]
fn a_column_a_store_has_beyond_what_is_known_keeps_what_it_holds() {
    let made = format!(
        "{}ALTER TABLE verdicts DROP COLUMN base;
         ALTER TABLE verdicts ADD COLUMN mood TEXT;
         UPDATE verdicts SET mood = 'calm';",
        beta_22()
    );
    let (_dir, file) = kept("store-extra", &made);
    let conn = RUNS.open(&file).unwrap();
    let calm: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM verdicts WHERE mood = 'calm'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(calm, 2);
}

/// A store with changes after its first: `later` is what a next Chord
/// knows, `now` what this one does.
fn first(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS things (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
    )
}

fn colours(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(conn, "things", &[("colour", "TEXT NOT NULL DEFAULT 'red'")])?;
    conn.execute_batch("UPDATE things SET colour = 'blue' WHERE name = 'sky'")
}

fn fails_midway(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("DELETE FROM things; DROP TABLE things; SELECT no_such_thing()")
}

const FIRST: Migration = Migration {
    number: 1,
    name: "first",
    breaking: false,
    run: first,
};

const COLOURS: Migration = Migration {
    number: 2,
    name: "colours",
    breaking: false,
    run: colours,
};

static NOW: Store = Store::new("the things", "the things could not be read", &[FIRST]);
static LATER: Store = Store::new(
    "the things",
    "the things could not be read",
    &[FIRST, COLOURS],
);
static BREAKING: Store = Store::new(
    "the things",
    "the things could not be read",
    &[
        FIRST,
        Migration {
            breaking: true,
            ..COLOURS
        },
    ],
);

fn with_things(label: &str) -> (Scratch, PathBuf) {
    let dir = Scratch::new(label);
    let file = dir.join("store.db");
    NOW.open(&file)
        .unwrap()
        .execute_batch("INSERT INTO things (name) VALUES ('sky'), ('rose')")
        .unwrap();
    (dir, file)
}

fn things(conn: &Connection) -> Vec<String> {
    rows(conn).remove("things").unwrap()
}

#[test]
fn the_version_before_reads_and_writes_a_store_after_a_change_that_only_adds() {
    let (_dir, file) = with_things("store-before");
    drop(LATER.open(&file).unwrap());
    let older = NOW.open(&file).unwrap();
    assert_eq!(user_version(&older).unwrap(), 1);
    older
        .execute("INSERT INTO things (name) VALUES ('grass')", [])
        .unwrap();
    let names: Vec<String> = older
        .prepare("SELECT name FROM things ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(names, ["sky", "rose", "grass"]);
    drop(older);
    // Back on the later one, the change is not run again, and the row the
    // older one wrote has the column's default.
    let later = LATER.open(&file).unwrap();
    assert_eq!(
        things(&later),
        [
            "colour='blue' id=1 name='sky'",
            "colour='red' id=2 name='rose'",
            "colour='red' id=3 name='grass'"
        ]
    );
}

#[test]
fn the_stores_are_still_read_by_the_releases_that_refuse_a_higher_version() {
    // Up to v1.0.0-beta.22 a run store above 1 is refused. Raising this
    // shuts those releases out of every run, so it takes a breaking change
    // that cannot be made by adding.
    assert_eq!(RUNS.level(), 1);
    for (store, release, made) in RELEASED {
        let (_dir, file) = kept("store-level", made);
        let conn = store.open(&file).unwrap();
        assert_eq!(user_version(&conn).unwrap(), 1, "{release}");
    }
}

#[test]
fn the_version_before_refuses_a_store_after_a_change_it_cannot_read_past() {
    let (_dir, file) = with_things("store-breaking");
    let later = BREAKING.open(&file).unwrap();
    assert_eq!(user_version(&later).unwrap(), 2);
    let refused = NOW.open(&file).unwrap_err();
    assert!(
        refused.contains("the things in ") && refused.contains("kept by a later Chord"),
        "{refused}"
    );
    assert_eq!(things(&later).len(), 2);
}

#[test]
fn a_migration_that_fails_leaves_the_store_as_it_was_and_says_so() {
    static FAILING: Store = Store::new(
        "the things",
        "the things could not be read",
        &[
            FIRST,
            COLOURS,
            Migration {
                number: 3,
                name: "never works",
                breaking: true,
                run: fails_midway,
            },
        ],
    );
    let (dir, file) = with_things("store-fails");
    let before = {
        let conn = Connection::open(&file).unwrap();
        (rows(&conn), layout(&conn), user_version(&conn).unwrap())
    };
    for _ in 0..2 {
        let said = FAILING.open(&file).unwrap_err();
        assert!(
            said.starts_with("the things in ")
                && said.contains("left as they were and nothing was lost")
                && said.contains("change 3, never works"),
            "{said}"
        );
        assert!(said.contains(&dir.path().display().to_string()), "{said}");
    }
    let conn = NOW.open(&file).unwrap();
    assert_eq!(
        (rows(&conn), layout(&conn), user_version(&conn).unwrap()),
        before
    );
}

/// Copies what is on disk as it stands, which is what a build killed there
/// would leave.
fn killed_here(conn: &Connection) -> rusqlite::Result<()> {
    colours(conn)?;
    let file = PathBuf::from(conn.path().unwrap_or_default());
    // The shape is made of these too, in memory.
    if file.as_os_str().is_empty() {
        return Ok(());
    }
    for end in ["", "-wal"] {
        let name = format!("{}{end}", file.display());
        let _ = std::fs::copy(&name, name.replace("store.db", "killed.db"));
    }
    Ok(())
}

#[test]
fn a_build_killed_midway_leaves_the_store_as_it_was() {
    static KILLED: Store = Store::new(
        "the things",
        "the things could not be read",
        &[
            FIRST,
            Migration {
                run: killed_here,
                ..COLOURS
            },
        ],
    );
    let (dir, file) = with_things("store-killed");
    let before = things(&Connection::open(&file).unwrap());
    let moved = KILLED.open(&file).unwrap();
    assert_ne!(things(&moved), before);
    let killed = dir.join("killed.db");
    assert_eq!(things(&NOW.open(&killed).unwrap()), before);
    assert_eq!(things(&LATER.open(&killed).unwrap()), things(&moved));
}

#[test]
fn the_backup_is_what_the_store_held_before_its_last_change_and_the_only_one() {
    let (dir, file) = with_things("store-backup");
    assert!(
        !backup_of(&file).exists(),
        "a new store has nothing to keep"
    );
    let before = things(&Connection::open(&file).unwrap());
    std::fs::write(backup_of(&file), "an older backup").unwrap();
    // What a backup cut off left, and a journal of the backup before.
    let part = dir.join("store.db.backup.0123abcd");
    let journal = dir.join("store.db.backup-journal");
    std::fs::write(&part, "half a backup").unwrap();
    std::fs::write(&journal, "a journal of the backup before").unwrap();
    let conn = LATER.open(&file).unwrap();
    assert_ne!(things(&conn), before);
    assert!(!part.exists() && !journal.exists());
    let backup = Connection::open(backup_of(&file)).unwrap();
    assert_eq!(things(&backup), before);
    drop(backup);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(backup_of(&file))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the user's alone");
    }
    // Opened with nothing to change, it is left.
    let kept = std::fs::read(backup_of(&file)).unwrap();
    drop(LATER.open(&file).unwrap());
    assert_eq!(std::fs::read(backup_of(&file)).unwrap(), kept);
    let backups = std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().contains("backup")
        })
        .count();
    assert_eq!(backups, 1);
}

#[test]
fn a_store_that_cannot_be_backed_up_is_not_changed() {
    let (_dir, file) = with_things("store-no-backup");
    // A folder with something in it stands where the backup goes.
    std::fs::create_dir_all(backup_of(&file).join("taken")).unwrap();
    let said = LATER.open(&file).unwrap_err();
    assert!(
        said.contains("could not be backed up first") && said.contains("nothing was lost"),
        "{said}"
    );
    let conn = NOW.open(&file).unwrap();
    assert_eq!(things(&conn), ["id=1 name='sky'", "id=2 name='rose'"]);
}

#[test]
fn many_opening_a_store_at_once_change_it_once() {
    let (_dir, file) = with_things("store-at-once");
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                assert_eq!(things(&MORE.open(&file).unwrap()).len(), 3);
            });
        }
    });
    // And one made by all of them at once.
    let dir = Scratch::new("store-made-at-once");
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start.wait();
                let conn = RUNS.open(&dir.join("new.db")).unwrap();
                write_and_read_every_table(&conn);
            });
        }
    });
}

#[test]
fn a_store_an_unfinished_build_recorded_is_given_what_it_lacks() {
    let (_dir, file) = kept("store-heals", beta_22());
    let conn = RUNS.open(&file).unwrap();
    let mut whole = layout(&conn);
    // SQLite appends a repaired column after the ones still present.
    let runs = whole.0.get_mut("runs").unwrap();
    let tips = runs.iter().position(|c| c.name == "branch_tips").unwrap();
    let repaired = runs.remove(tips);
    runs.push(repaired);
    conn.execute_batch(
        "ALTER TABLE verdicts DROP COLUMN tree_base;
         ALTER TABLE verdicts DROP COLUMN repository;
         ALTER TABLE runs DROP COLUMN branch_tips;
         DROP TABLE passes; DROP INDEX keeps_by_gate",
    )
    .unwrap();
    std::fs::remove_file(backup_of(&file)).unwrap();
    let conn = RUNS.open(&file).unwrap();
    assert_eq!(layout(&conn), whole);
    assert!(backup_of(&file).is_file(), "backed up before it is mended");

    // What cannot be added without knowing what a row should hold is said.
    conn.execute_batch("ALTER TABLE keeps DROP COLUMN reason")
        .unwrap();
    let said = RUNS.open(&file).unwrap_err();
    assert!(
        said.contains("the table keeps has no column reason") && said.contains("nothing was lost"),
        "{said}"
    );
}

#[test]
fn a_number_an_unfinished_build_gave_to_another_change_is_run_as_it_is_now() {
    let (_dir, file) = with_things("store-renumbered");
    let conn = Connection::open(&file).unwrap();
    conn.execute_batch(
        "INSERT INTO migrations (number, name, at) VALUES (2, 'tried something', 0);
         ALTER TABLE things ADD COLUMN tried TEXT",
    )
    .unwrap();
    let conn = LATER.open(&file).unwrap();
    assert!(things(&conn)[0].contains("colour='blue'"));
    assert!(LATER.settled(&conn).unwrap());
}

/// What a migration's file says and the tables there are once it and those
/// before it have run on an empty database.
fn digests(store: &str, migrations: &[Migration]) -> (String, String) {
    let last = migrations.last().unwrap();
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/stores")
        .join(format!(
            "{store}_{:04}_{}.rs",
            last.number,
            last.name.replace(' ', "_")
        ));
    let written = std::fs::read_to_string(&file).unwrap_or_else(|e| {
        panic!(
            "{} holds the migration, in a file named for its store, number and name: {e}",
            file.display()
        )
    });
    let empty = Connection::open_in_memory().unwrap();
    for migration in migrations {
        (migration.run)(&empty).unwrap();
    }
    (digest(&written), digest(&format!("{:?}", layout(&empty))))
}

#[test]
fn no_migration_is_changed_and_each_new_one_is_written_down() {
    for (store, known) in ALL {
        for (at, migration) in known.migrations.iter().enumerate() {
            assert_eq!(migration.number, at as i64 + 1, "numbered in order");
            let (file, tables) = digests(store, &known.migrations[..=at]);
            let line = format!(
                "(\"{store}\", {}, \"{}\", \"{file}\", \"{tables}\")",
                migration.number, migration.name
            );
            let Some(written) = WRITTEN
                .iter()
                .find(|(s, number, ..)| *s == store && *number == migration.number)
            else {
                panic!("a new migration: write it down in WRITTEN as {line}");
            };
            assert_eq!(
                (migration.name, file.as_str(), tables.as_str()),
                (written.2, written.3, written.4),
                "Migration {} of the {store} is not as it was written. A store that \
                 had it never has it again, so a change to the tables goes in a new \
                 migration and this one is put back. Only one that no release has \
                 yet is written down anew, as {line}",
                migration.number
            );
        }
        let written = WRITTEN.iter().filter(|(s, ..)| *s == store).count();
        assert_eq!(written, known.migrations.len(), "none is taken away");
    }
}

/// The store a test in another process opens, and how, when that process is
/// started by [`in_another_process`].
const CHILD_FILE: &str = "CHORD_TEST_STORE_FILE";
const CHILD_STORE: &str = "CHORD_TEST_STORE_KIND";

fn one_more(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("INSERT INTO things (name) VALUES ('one more')")
}

static MORE: Store = Store::new(
    "the things",
    "the things could not be read",
    &[
        FIRST,
        Migration {
            number: 2,
            name: "one more",
            breaking: false,
            run: one_more,
        },
    ],
);

/// Says it has begun, beside the store, then waits to be killed.
fn hangs(conn: &Connection) -> rusqlite::Result<()> {
    one_more(conn)?;
    if let Some(file) = conn.path().filter(|path| !path.is_empty()) {
        std::fs::write(format!("{file}.begun"), "").unwrap();
        std::thread::sleep(Duration::from_secs(600));
    }
    Ok(())
}

static HANGS: Store = Store::new(
    "the things",
    "the things could not be read",
    &[
        FIRST,
        Migration {
            number: 2,
            name: "one more",
            breaking: false,
            run: hangs,
        },
    ],
);

/// Starts this test binary again to run only `child_opens_the_store`, which
/// opens `file` as `store` names it.
fn in_another_process(file: &Path, store: &str) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "stores::tests::child_opens_the_store",
            "--test-threads=1",
        ])
        .env(CHILD_FILE, file)
        .env(CHILD_STORE, store)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// Runs only in a process [`in_another_process`] started.
#[test]
fn child_opens_the_store() {
    let Some(file) = std::env::var_os(CHILD_FILE) else {
        return;
    };
    let store = match std::env::var(CHILD_STORE).unwrap().as_str() {
        "now" => &NOW,
        "more" => &MORE,
        "hangs" => &HANGS,
        _ => &RUNS,
    };
    store.open(Path::new(&file)).unwrap();
}

/// Waits for `file` to be there, as long as a loaded machine may take.
fn wait_for(file: &Path) {
    let until = std::time::Instant::now() + Duration::from_secs(120);
    while !file.exists() {
        assert!(
            std::time::Instant::now() < until,
            "{} never came",
            file.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn processes_opening_a_store_at_once_change_it_once() {
    let (dir, file) = with_things("store-processes");
    let before = things(&Connection::open(&file).unwrap());
    let children: Vec<_> = (0..6)
        .map(|at| in_another_process(&file, if at % 2 == 0 { "more" } else { "now" }))
        .collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(things(&MORE.open(&file).unwrap()).len(), 3);
    assert_eq!(things(&Connection::open(backup_of(&file)).unwrap()), before);
    // And a store none of them found there.
    let made = dir.join("made.db");
    let children: Vec<_> = (0..6).map(|_| in_another_process(&made, "runs")).collect();
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let conn = RUNS.open(&made).unwrap();
    assert!(RUNS.settled(&conn).unwrap());
    assert!(
        !backup_of(&made).exists(),
        "a new store has nothing to keep"
    );
}

#[test]
fn a_process_killed_in_a_migration_leaves_the_store_as_it_was_and_readable() {
    let (_dir, file) = with_things("store-process-killed");
    let before = things(&Connection::open(&file).unwrap());
    let mut child = in_another_process(&file, "hangs");
    wait_for(Path::new(&format!("{}.begun", file.display())));
    // Read while the change is under way, by the version before and by a
    // plain reader: both see the store as it was, and neither waits on it.
    let at = std::time::Instant::now();
    assert_eq!(things(&NOW.open(&file).unwrap()), before);
    assert!(at.elapsed() < BUSY, "{:?}", at.elapsed());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(things(&Connection::open(&file).unwrap()), before);
    assert!(!backup_of(&file).exists(), "nothing was backed up");
    let conn = MORE.open(&file).unwrap();
    assert_eq!(things(&conn).len(), 3);
    assert_eq!(things(&Connection::open(backup_of(&file)).unwrap()), before);
}
