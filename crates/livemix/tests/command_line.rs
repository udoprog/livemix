//! What asking the binary a question about itself is allowed to touch.
//!
//! Linux only: these steer the data directory with `XDG_DATA_HOME`, which is
//! the variable `directories_next` reads there and nowhere else.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// Put a real, migrated desk where the mixer would have put one, so that a test
/// about dumping from a desk is not silently a test about making one. The first
/// migration seeds the default session, id 0, and it is the only one such a desk
/// has.
fn seed_desk(path: &Path) {
    livemix::Db::open(path).expect("a desk to ask about");
}

/// Add a session that is there and holds nothing, by writing the row and no
/// settings beside it.
///
/// The mixer never leaves a session in this state -- every one it creates is
/// written with a name and its two colours in the same batch as the row -- so
/// the row goes in directly. It is worth reaching for because it is the state
/// that tells the two silences apart: an id nobody ever used and an id that is
/// real and has had nothing stored for it both come back as no settings, and
/// only one of them is a session.
fn seed_empty_session(path: &Path, session_id: u64) {
    let db = sqll::OpenOptions::new()
        .read_write()
        .open(path)
        .expect("a desk to add a session to");

    db.execute(&format!("INSERT INTO sessions (id) VALUES ({session_id})"))
        .expect("adding a session that holds nothing");
}

/// Run the mixer with every directory it could derive pointed somewhere nothing
/// else writes, so that no test here can reach the real desk's.
fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_livemix"))
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env_remove("LIVEMIX_RESTART_WAIT")
        .env_remove("RUST_LOG")
        .output()
        .expect("running the mixer")
}

/// **A question about the build must not rotate the logs.** Starting the log
/// before parsing did more than print a stray line: opening this run's file
/// pushes every kept run down one and drops the oldest, so six `--version`
/// calls erased the history somebody asked the version in order to go and read.
#[test]
fn asking_about_the_build_leaves_the_data_directory_alone() {
    for args in [["--version"], ["--help"]] {
        let home = tempfile::tempdir().expect("a temporary directory");
        let output = run(home.path(), &args);

        assert!(output.status.success(), "{args:?} must answer and exit 0");

        assert!(
            !home.path().join("livemix").exists(),
            "{args:?} must not write to the data directory, found {:?}",
            std::fs::read_dir(home.path().join("livemix")).map(|dir| dir.count()),
        );
    }
}

/// **An argument that makes no sense is still reported in full.** This is what
/// parsing before logging costs, and the answer is nothing: clap writes its own
/// usage errors straight to stderr and never reaches a subscriber.
#[test]
fn a_bad_argument_is_reported_without_a_log_being_opened() {
    let home = tempfile::tempdir().expect("a temporary directory");
    let output = run(home.path(), &["--audio-backend", "nonsense"]);

    assert_eq!(output.status.code(), Some(2));

    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        stderr.contains("invalid value 'nonsense'") && stderr.contains("pipewire"),
        "the value and the backends livemix knows must both survive, got {stderr:?}"
    );

    assert!(!home.path().join("livemix").exists());
}

/// **Dumping a session is a question too, and it is asked from further in.**
/// `--dump-session` returns from `run()` instead of exiting inside clap's parse,
/// so parsing before the log is started never reaches it and it has to be named
/// a query in its own right. Until it was, one dump pushed every kept run down a
/// slot, dropped the oldest and truncated the file the running desk was writing
/// to -- the record somebody dumps a session in order to go and read.
///
/// It asks for the default session because this is a test about the logs: a
/// dump that failed would leave them alone for the wrong reason, and the id a
/// freshly seeded desk answers for is 0.
#[test]
fn dumping_a_session_leaves_the_kept_logs_alone() {
    let home = tempfile::tempdir().expect("a temporary directory");
    let logs = home.path().join("livemix").join("logs");
    fs::create_dir_all(&logs).expect("a log directory");

    let mut seeded = Vec::new();

    for name in [
        "livemix.log",
        "livemix.1.log",
        "livemix.2.log",
        "livemix.3.log",
        "livemix.4.log",
        "livemix.5.log",
    ] {
        let path = logs.join(name);
        let body = format!("{name} as it was");
        fs::write(&path, &body).expect("seeding a kept run");
        seeded.push((path, body));
    }

    let db = home.path().join("desk.db");
    seed_desk(&db);
    let db = db.to_str().expect("a database path that is UTF-8");

    let output = run(home.path(), &["--db", db, "--dump-session", "0"]);

    assert!(
        output.status.success(),
        "--dump-session must answer and exit 0, got {:?}",
        output.status
    );

    for (path, body) in &seeded {
        assert_eq!(
            fs::read_to_string(path).ok().as_deref(),
            Some(body.as_str()),
            "{} must come through a dump untouched",
            path.display()
        );
    }

    assert_eq!(
        fs::read_dir(&logs)
            .expect("reading the log directory")
            .count(),
        seeded.len(),
        "a dump must not add a log either"
    );
}

/// **A dump must not create the database it was asked to read.** Opening the
/// configuration database makes the directory, the file and every migration, so
/// a dump of a desk nobody has configured used to invent a whole default one and
/// then answer about it -- in the real configuration directory when no `--db`
/// says otherwise, and after the logs were spared it did so in complete silence.
/// A question about a thing that does not exist has an answer, and it is not an
/// empty one at exit 0.
#[test]
fn dumping_a_session_without_a_database_makes_none_and_says_so() {
    let home = tempfile::tempdir().expect("a temporary directory");
    let db = home.path().join("nested").join("desk.db");
    let path = db.to_str().expect("a database path that is UTF-8");

    let output = run(home.path(), &["--db", path, "--dump-session", "1"]);

    assert!(
        !output.status.success(),
        "a dump with no database to dump from must fail, got {:?}",
        output.status
    );

    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        stderr.contains(path) && stderr.contains("session 1"),
        "the answer must name the database and the session asked for, got {stderr:?}"
    );

    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "nothing was read, so nothing may be printed as if it had been"
    );

    assert!(
        !db.exists() && !db.parent().expect("a parent directory").exists(),
        "neither the database nor its directory may be brought into being by a question"
    );
}

/// **A session that holds nothing still answers, and still succeeds.** This is
/// the other half of the rule and the easier half to break while fixing the
/// first: once a missing database fails, a desk that is there and simply has
/// nothing stored for this session must keep answering emptily at exit 0,
/// because that is the truth about it.
///
/// The session has to be made rather than merely named. This test asked for
/// session 1 on a freshly seeded desk, which holds only session 0 -- so it was
/// the missing-session case wearing the empty-session case's name, and it passed
/// for the same reason the defect existed. Seeding the row is also what keeps it
/// honest against the tempting shortcut: a dump that decided a session was
/// missing by finding no settings would answer this one wrongly and every other
/// test on this file would still pass.
#[test]
fn dumping_a_session_that_holds_nothing_is_an_empty_answer() {
    let home = tempfile::tempdir().expect("a temporary directory");
    let db = home.path().join("desk.db");
    seed_desk(&db);
    seed_empty_session(&db, 1);

    let path = db.to_str().expect("a database path that is UTF-8");
    let output = run(home.path(), &["--db", path, "--dump-session", "1"]);

    assert!(
        output.status.success(),
        "a desk that is there must answer at 0, got {:?} with {:?}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "a session with nothing stored prints nothing"
    );
}

/// **A session that does not exist is said out loud too.** The last silence in
/// this family: a desk that is there answered for any id at all, so asking about
/// session 99 on a desk whose sessions are numbered 0 came back exactly as a
/// real session holding nothing does -- no output, exit 0. A question about a
/// thing that does not exist has an answer and it is not silence, which is the
/// rule a missing database already follows one level up.
#[test]
fn dumping_a_session_that_is_not_there_says_so() {
    let home = tempfile::tempdir().expect("a temporary directory");
    let db = home.path().join("desk.db");
    seed_desk(&db);

    let path = db.to_str().expect("a database path that is UTF-8");
    let output = run(home.path(), &["--db", path, "--dump-session", "99"]);

    assert!(
        !output.status.success(),
        "a dump of a session the desk does not have must fail, got {:?}",
        output.status
    );

    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        stderr.contains(path) && stderr.contains("session 99"),
        "the answer must name the desk and the session asked for, got {stderr:?}"
    );

    assert!(
        String::from_utf8_lossy(&output.stdout).is_empty(),
        "nothing was read, so nothing may be printed as if it had been"
    );
}
