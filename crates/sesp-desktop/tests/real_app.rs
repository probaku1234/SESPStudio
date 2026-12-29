//! Starts the real program in a real window. Run it on purpose, since a window opens:
//! `cargo test -p sesp-desktop --test real_app -- --ignored`. Linux needs a display,
//! such as one from Xvfb.
use sesp_ipc::{AskError, Request, ask};
use std::{
    path::Path,
    process::{Child, Command},
    thread::sleep,
    time::{Duration, Instant},
};

struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Wait until the helper's question gets the wanted answer.
fn wait_for(local: &Path, wanted: fn(&AskError) -> bool) {
    let start = Instant::now();
    loop {
        let answer = ask(local, Request::ListPlugins).expect_err("AI access is off");
        if wanted(&answer) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "{answer}");
        sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "opens a window"]
fn the_program_starts_runs_and_is_noticed_when_it_is_gone() {
    let (data, local) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut plugin = b"TES4".to_vec();
    plugin.extend([0; 16]);
    plugin.extend([44, 0, 0, 0]);
    std::fs::write(data.path().join("Test.esp"), &plugin).unwrap();
    wait_for(local.path(), |answer| {
        matches!(answer, AskError::NotRunning)
    });
    let program = Command::new(env!("CARGO_BIN_EXE_sesp-desktop"))
        .arg(data.path())
        .env("LOCALAPPDATA", local.path())
        .spawn()
        .unwrap();
    let mut app = App(program);
    wait_for(local.path(), |answer| matches!(answer, AskError::Off));
    // It opens its window and reads the plugins without ending.
    sleep(Duration::from_secs(5));
    assert!(app.0.try_wait().unwrap().is_none(), "the program ended");
    let log = local.path().join("SESPstudio/logs/sespstudio.log");
    let log = std::fs::read_to_string(log).unwrap();
    assert!(
        log.contains("INFO   SESPstudio") && log.contains("started on"),
        "{log}"
    );
    drop(app);
    // Killed, as in a crash: nothing keeps saying that it runs.
    wait_for(local.path(), |answer| {
        matches!(answer, AskError::NotRunning)
    });
    assert_eq!(std::fs::read(data.path().join("Test.esp")).unwrap(), plugin);
}
