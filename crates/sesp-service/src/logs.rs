//! What the app did: a log file with a size limit, the latest entries for developer
//! mode, and how long work took. Logging never fails for its caller.
use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write as _,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError, TryLockError},
    time::{Duration, Instant, SystemTime},
};

/// A file is put aside when it gets larger than this.
const MAX_FILE: u64 = 2 * 1024 * 1024;
/// Files that are kept beside the current one.
const KEPT: usize = 3;
/// Entries that are kept in memory.
const RECENT: usize = 500;
/// Longer texts are cut. Crash details may take more.
const MAX_TEXT: usize = 2_000;
const MAX_CRASH: usize = 32_000;
/// Work that takes this long is logged without developer mode as well.
const SLOW: Duration = Duration::from_millis(500);
const FILE: &str = "sespstudio.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warning,
    Info,
    /// Only written with detailed logging.
    Detail,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warning => "WARN",
            Self::Info => "INFO",
            Self::Detail => "DETAIL",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// When it happened, as the file shows it.
    pub time: String,
    pub level: Level,
    pub text: String,
}

impl Entry {
    pub fn line(&self) -> String {
        format!("{} {:<6} {}", self.time, self.level.name(), self.text)
    }
}

/// How long one kind of work took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    pub times: u64,
    pub last: Duration,
    pub longest: Duration,
    pub total: Duration,
}

impl Timing {
    pub fn average(&self) -> Duration {
        let times = u32::try_from(self.times).unwrap_or(u32::MAX);
        self.total.checked_div(times).unwrap_or_default()
    }
}

struct Target {
    directory: PathBuf,
    file: fs::File,
    size: u64,
}

struct State {
    target: Option<Target>,
    detailed: bool,
    home: Option<String>,
    clock: fn(SystemTime) -> String,
    recent: VecDeque<Entry>,
    /// Entries so far, to notice new ones.
    count: u64,
    timings: BTreeMap<&'static str, Timing>,
}

pub struct Log {
    state: Mutex<State>,
}

/// Seconds since 1970, until the app says how to show the time.
fn plain_clock(time: SystemTime) -> String {
    let since = time.duration_since(SystemTime::UNIX_EPOCH);
    format!("{:.3}", since.unwrap_or_default().as_secs_f64())
}

impl Default for Log {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                target: None,
                detailed: false,
                home: None,
                clock: plain_clock,
                recent: VecDeque::new(),
                count: 0,
                timings: BTreeMap::new(),
            }),
        }
    }
}

/// The folder of the log files in `base`, the user's local app data.
pub fn folder(base: &Path) -> PathBuf {
    base.join("SESPstudio").join("logs")
}

fn numbered(directory: &Path, number: usize) -> PathBuf {
    match number {
        0 => directory.join(FILE),
        _ => directory.join(format!("sespstudio.{number}.log")),
    }
}

fn wrong(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Continue the log file, or start one. Links are not followed.
fn open(directory: &Path) -> io::Result<(fs::File, u64)> {
    let path = numbered(directory, 0);
    match fs::symlink_metadata(&path) {
        Ok(about) if !about.file_type().is_file() => {
            return Err(wrong("the log is not a regular file"));
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

impl Target {
    fn new(base: &Path) -> io::Result<Self> {
        if !base.is_absolute() {
            return Err(wrong("the log folder must have an absolute path"));
        }
        let directory = folder(base);
        fs::create_dir_all(&directory)?;
        if !fs::symlink_metadata(&directory)?.file_type().is_dir() {
            return Err(wrong("the log folder is not a regular folder"));
        }
        let (file, size) = open(&directory)?;
        Ok(Self {
            directory,
            file,
            size,
        })
    }

    /// Put the full file aside and drop the oldest one.
    fn turn_over(&mut self) -> io::Result<()> {
        for number in (0..KEPT).rev() {
            let from = numbered(&self.directory, number);
            match fs::rename(from, numbered(&self.directory, number + 1)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        (self.file, self.size) = open(&self.directory)?;
        Ok(())
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        let length = line.len() as u64;
        if self.size > 0 && self.size + length > MAX_FILE {
            self.turn_over()?;
        }
        self.file.write_all(line.as_bytes())?;
        self.size += length;
        Ok(())
    }
}

/// Logs are shared in bug reports, so the user's folder, which has the user's name, is
/// written as `~`.
fn hide_home(text: &str, home: &str) -> String {
    let (bytes, wanted) = (text.as_bytes(), home.as_bytes());
    let mut shown = String::with_capacity(text.len());
    let mut from = 0;
    let mut at = 0;
    while wanted.len() > 3 && at + wanted.len() <= bytes.len() {
        let end = at + wanted.len();
        let same = bytes[at..end].eq_ignore_ascii_case(wanted);
        // `C:\Users\me` is not the start of `C:\Users\metoo`.
        let whole = bytes
            .get(end)
            .is_none_or(|next| next.is_ascii() && !next.is_ascii_alphanumeric());
        if same && whole && text.is_char_boundary(at) && text.is_char_boundary(end) {
            shown.push_str(&text[from..at]);
            shown.push('~');
            (from, at) = (end, end);
        } else {
            at += 1;
        }
    }
    shown.push_str(&text[from..]);
    shown
}

/// One entry stays one line, except for the indented lines of crash details.
fn clean(text: &str, home: Option<&str>, limit: usize, lines: bool) -> String {
    let text = home.map_or_else(|| text.to_owned(), |home| hide_home(text, home));
    let mut shown = String::new();
    for (count, c) in text.chars().enumerate() {
        if count == limit {
            shown.push_str("… (cut)");
            break;
        }
        match c {
            '\n' if lines => shown.push_str("\n    "),
            c if c.is_control() => shown.push(' '),
            c => shown.push(c),
        }
    }
    shown
}

impl State {
    fn add(&mut self, level: Level, text: String) {
        let entry = Entry {
            time: (self.clock)(SystemTime::now()),
            level,
            text,
        };
        let failed = self.target.as_mut().and_then(|target| {
            let mut line = entry.line();
            line.push('\n');
            target.write(&line).err()
        });
        self.remember(entry);
        // A full disk must not make every action slow, so writing ends here.
        if let Some(error) = failed {
            self.target = None;
            self.remember(Entry {
                time: (self.clock)(SystemTime::now()),
                level: Level::Error,
                text: format!("The log file cannot be written any more: {error}"),
            });
        }
    }

    fn remember(&mut self, entry: Entry) {
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(entry);
        self.count += 1;
    }
}

impl Log {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Write to a file from now on. `home` is hidden, and `clock` shows the time.
    pub fn start(
        &self,
        base: &Path,
        home: Option<String>,
        clock: fn(SystemTime) -> String,
    ) -> io::Result<()> {
        let mut state = self.lock();
        state.home = home;
        state.clock = clock;
        state.target = Some(Target::new(base)?);
        Ok(())
    }

    pub fn set_detailed(&self, detailed: bool) {
        self.lock().detailed = detailed;
    }

    pub fn write(&self, level: Level, text: &str) {
        let mut state = self.lock();
        if level < Level::Detail || state.detailed {
            let text = clean(text, state.home.as_deref(), MAX_TEXT, false);
            state.add(level, text);
        }
    }

    /// Details of a crash. The crash can be in the middle of logging, so this does not
    /// wait for another entry.
    pub fn crash(&self, text: &str) {
        let mut state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        let text = clean(text, state.home.as_deref(), MAX_CRASH, true);
        state.add(Level::Error, text);
    }

    /// How many entries there were, and the newest ones first.
    pub fn recent(&self, limit: usize) -> (u64, Vec<Entry>) {
        let state = self.lock();
        let recent = state.recent.iter().rev().take(limit);
        (state.count, recent.cloned().collect())
    }

    pub fn count(&self) -> u64 {
        self.lock().count
    }

    pub fn measured(&self, what: &'static str, took: Duration) {
        let mut state = self.lock();
        let timing = state.timings.entry(what).or_default();
        timing.times += 1;
        timing.last = took;
        timing.longest = timing.longest.max(took);
        timing.total += took;
    }

    /// Kinds of work and how long they took, by name.
    pub fn timings(&self) -> Vec<(&'static str, Timing)> {
        let state = self.lock();
        let timings = state.timings.iter();
        timings.map(|(what, timing)| (*what, *timing)).collect()
    }

    /// Measures until it is dropped.
    pub fn timer(&self, what: &'static str, of: &str) -> Timer<'_> {
        Timer {
            log: self,
            what,
            of: of.to_owned(),
            start: Instant::now(),
        }
    }

    fn finished(&self, what: &'static str, of: &str, took: Duration) {
        self.measured(what, took);
        let mut text = what.to_owned();
        if !of.is_empty() {
            let _ = write!(text, " ({of})");
        }
        let _ = write!(text, ": {}", shown(took));
        self.write(
            if took < SLOW {
                Level::Detail
            } else {
                Level::Info
            },
            &text,
        );
    }
}

pub struct Timer<'a> {
    log: &'a Log,
    what: &'static str,
    of: String,
    start: Instant,
}

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        self.log.finished(self.what, &self.of, self.start.elapsed());
    }
}

/// A duration in the unit that suits it.
pub fn shown(took: Duration) -> String {
    let millis = took.as_secs_f64() * 1000.;
    match millis {
        ..10. => format!("{millis:.2} ms"),
        ..1000. => format!("{millis:.0} ms"),
        _ => format!("{:.2} s", millis / 1000.),
    }
}

static APP: LazyLock<Log> = LazyLock::new(Log::default);

/// The log of this program.
pub fn app() -> &'static Log {
    &APP
}

pub fn error(text: &str) {
    APP.write(Level::Error, text);
}

pub fn warning(text: &str) {
    APP.write(Level::Warning, text);
}

pub fn info(text: &str) {
    APP.write(Level::Info, text);
}

/// Measure work until the result is dropped.
pub fn timer(what: &'static str, of: &str) -> Timer<'static> {
    APP.timer(what, of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_noon(_: SystemTime) -> String {
        "12:00".into()
    }

    fn texts(log: &Log) -> Vec<String> {
        let (_, entries) = log.recent(usize::MAX);
        entries.iter().rev().map(Entry::line).collect()
    }

    #[test]
    fn entries_go_to_the_file_and_stay_in_memory() {
        let base = tempfile::tempdir().unwrap();
        let log = Log::default();
        log.write(Level::Info, "before the file");
        log.start(base.path(), None, at_noon).unwrap();
        log.write(Level::Error, "two\nlines\tand\u{7}");
        log.write(Level::Detail, "not wanted");
        log.set_detailed(true);
        log.write(Level::Detail, "wanted");
        log.write(Level::Warning, &"x".repeat(MAX_TEXT + 1));
        let path = folder(base.path()).join(FILE);
        let file = fs::read_to_string(&path).unwrap();
        let lines: Vec<_> = file.lines().collect();
        assert_eq!(lines[0], "12:00 ERROR  two lines and ");
        assert_eq!(lines[1], "12:00 DETAIL wanted");
        assert!(lines[2].starts_with("12:00 WARN   xxx") && lines[2].ends_with("x… (cut)"));
        assert_eq!(lines.len(), 3);
        let recent = texts(&log);
        assert!(recent[0].ends_with("INFO   before the file"));
        assert_eq!(recent[1..], lines);
        assert_eq!((log.count(), log.recent(1).1.len()), (4, 1));

        // The next start of the app continues the file.
        let next = Log::default();
        next.start(base.path(), None, at_noon).unwrap();
        next.write(Level::Info, "again");
        let file = fs::read_to_string(&path).unwrap();
        assert!(file.starts_with("12:00 ERROR") && file.ends_with("INFO   again\n"));
    }

    #[test]
    fn full_files_are_put_aside_and_the_oldest_is_dropped() {
        let base = tempfile::tempdir().unwrap();
        let directory = folder(base.path());
        fs::create_dir_all(&directory).unwrap();
        let full = vec![b'o'; MAX_FILE as usize];
        let log = Log::default();
        for round in 0..KEPT + 2 {
            fs::write(directory.join(FILE), &full).unwrap();
            log.start(base.path(), None, at_noon).unwrap();
            log.write(Level::Info, &format!("round {round}"));
        }
        let files = fs::read_dir(&directory).unwrap().count();
        assert_eq!(files, KEPT + 1);
        let now = fs::read_to_string(directory.join(FILE)).unwrap();
        assert_eq!(now, format!("12:00 INFO   round {}\n", KEPT + 1));
        assert_eq!(fs::read(numbered(&directory, KEPT)).unwrap(), full);
        for _ in 0..RECENT {
            log.write(Level::Info, "many");
        }
        assert_eq!(texts(&log).len(), RECENT);
    }

    #[test]
    fn a_log_that_cannot_be_written_does_not_stop_the_app() {
        let base = tempfile::tempdir().unwrap();
        let log = Log::default();
        assert!(log.start(Path::new("relative"), None, at_noon).is_err());
        // Something else is where the log, or its folder, should be.
        let directory = folder(base.path());
        fs::create_dir_all(directory.join(FILE)).unwrap();
        assert!(log.start(base.path(), None, at_noon).is_err());
        let taken = tempfile::tempdir().unwrap();
        fs::write(taken.path().join("SESPstudio"), b"").unwrap();
        assert!(log.start(taken.path(), None, at_noon).is_err());
        log.write(Level::Info, "still here");

        // The file cannot be put aside.
        let blocked = tempfile::tempdir().unwrap();
        let directory = folder(blocked.path());
        fs::create_dir_all(numbered(&directory, 1).join("inside")).unwrap();
        fs::create_dir_all(numbered(&directory, 2).join("inside")).unwrap();
        fs::create_dir_all(numbered(&directory, 3).join("inside")).unwrap();
        fs::write(directory.join(FILE), vec![b'o'; MAX_FILE as usize]).unwrap();
        log.start(blocked.path(), None, at_noon).unwrap();
        log.write(Level::Info, "one");
        log.write(Level::Info, "two");
        let recent = texts(&log);
        assert!(
            recent[2].contains("cannot be written any more"),
            "{recent:?}"
        );
        assert!(recent[3].ends_with("two"));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let base = tempfile::tempdir().unwrap();
        let directory = folder(base.path());
        fs::create_dir_all(&directory).unwrap();
        let other = base.path().join("other");
        fs::write(&other, b"mine").unwrap();
        std::os::unix::fs::symlink(&other, directory.join(FILE)).unwrap();
        let log = Log::default();
        assert!(log.start(base.path(), None, at_noon).is_err());
        assert_eq!(fs::read(&other).unwrap(), b"mine");
        fs::remove_dir_all(&directory).unwrap();
        let place = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(place.path(), &directory).unwrap();
        assert!(log.start(base.path(), None, at_noon).is_err());
    }

    #[test]
    fn the_name_of_the_user_is_hidden() {
        let home = r"C:\Users\Jo";
        let hide = |text| hide_home(text, home);
        assert_eq!(hide(r"C:\Users\Jo\Data and c:\users\jo"), r"~\Data and ~");
        assert_eq!(hide(r"C:\Users\Jola\Data"), r"C:\Users\Jola\Data");
        assert_eq!(hide(r"C:\Users\Jo한"), r"C:\Users\Jo한");
        assert_eq!(hide("한글 C:\\Users\\Jo\\한글"), "한글 ~\\한글");
        assert_eq!(hide_home("/ and /", "/"), "/ and /");
        let base = tempfile::tempdir().unwrap();
        let log = Log::default();
        log.start(base.path(), Some(home.into()), at_noon).unwrap();
        log.write(Level::Info, r"C:\Users\Jo\a.esp");
        log.crash("crash in C:\\Users\\Jo\\x\nsecond line");
        let file = fs::read_to_string(folder(base.path()).join(FILE)).unwrap();
        assert!(!file.contains("Jo"), "{file}");
        assert!(file.ends_with("crash in ~\\x\n    second line\n"));
    }

    #[test]
    fn a_crash_while_logging_does_not_wait() {
        let log = Log::default();
        let held = log.lock();
        log.crash("in the middle");
        drop(held);
        assert_eq!(log.count(), 0);
        let broken = std::thread::scope(|scope| {
            let crash = scope.spawn(|| {
                let _held = log.lock();
                panic!("while the log is held");
            });
            crash.join()
        });
        assert!(broken.is_err());
        log.crash("after it");
        log.write(Level::Info, "and on");
        assert_eq!(log.count(), 2);
    }

    #[test]
    fn work_is_measured() {
        let log = Log::default();
        drop(log.timer("read plugin", "a.esp"));
        assert_eq!(log.count(), 0);
        log.set_detailed(true);
        drop(log.timer("read plugin", "b.esp"));
        drop(log.timer("draw", ""));
        log.set_detailed(false);
        log.finished("read plugin", "slow.esm", SLOW);
        let recent = texts(&log);
        assert!(recent[0].contains("DETAIL read plugin (b.esp): 0."));
        assert!(recent[1].contains("DETAIL draw: "));
        assert!(recent[2].ends_with("INFO   read plugin (slow.esm): 500 ms"));
        log.measured("draw", Duration::from_secs(3));
        let timings = log.timings();
        assert_eq!((timings[0].0, timings[0].1.times), ("draw", 2));
        assert_eq!(timings[0].1.longest, Duration::from_secs(3));
        assert!(timings[0].1.average() >= Duration::from_millis(1500));
        assert_eq!(timings[1].1.times, 3);
        assert_eq!(Timing::default().average(), Duration::ZERO);
        assert_eq!(shown(Duration::from_micros(1234)), "1.23 ms");
        assert_eq!(shown(Duration::from_millis(1234)), "1.23 s");
    }

    #[test]
    fn the_app_has_one_log() {
        info("info");
        warning("warning");
        error("error");
        drop(timer("a test", ""));
        let (_, entries) = app().recent(usize::MAX);
        let levels = [Level::Info, Level::Warning, Level::Error];
        assert!(
            levels
                .iter()
                .all(|it| entries.iter().any(|e| e.level == *it))
        );
        assert!(app().timings().iter().any(|it| it.0 == "a test"));
        assert!(plain_clock(SystemTime::UNIX_EPOCH).starts_with("0.000"));
    }
}
