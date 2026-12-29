//! Answering the helper from the app, and asking the app from the helper.
use crate::{
    AuthenticatedStream, LocalListener, Reply, Request, SessionSecret, connect,
    protocol::{decode, encode},
    session::{find, is_running, publish, withdraw},
};
use std::{
    fmt, io,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

/// Questions answered at the same time. AI apps ask several at once.
const MAX_AT_ONCE: usize = 8;
/// Reading a large plugin for the first time takes a while.
const ANSWER_TIME: Duration = Duration::from_secs(120);

/// Listens for the helper until it is dropped.
pub struct Server {
    base: PathBuf,
    address: SocketAddr,
    secret: SessionSecret,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// Start listening and leave a new key in `base`, the user's local app data.
    /// `answer` runs on other threads, for a few requests at a time. Another app that
    /// answers already is not replaced.
    pub fn start(
        base: &Path,
        answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::start_noting(base, answer, |_| {})
    }

    /// The same, and tell `note` about callers that got no answer. Such a text never
    /// holds the key.
    pub fn start_noting(
        base: &Path,
        answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
        note: impl Fn(&str) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if find(base).is_ok_and(|(address, secret)| connect(address, &secret).is_ok()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "it is on in another SESPstudio window. Turn it off there, or close that window",
            ));
        }
        let secret = SessionSecret::generate()?;
        let listener = LocalListener::bind(secret.clone())?;
        let address = listener.local_addr()?;
        let server = Self {
            base: base.to_owned(),
            address,
            secret,
            stop: Arc::default(),
        };
        let stop = Arc::clone(&server.stop);
        let (answer, busy) = (Arc::new(answer), Arc::new(AtomicUsize::new(0)));
        let note = Arc::new(note);
        thread::Builder::new()
            .name("ai-access".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let mut stream = match listener.accept() {
                        Ok(stream) => stream,
                        // One caller that fails does not end the service for others.
                        Err(error) => {
                            // Dropping the server wakes this thread the same way.
                            if !stop.load(Ordering::Relaxed) {
                                note(&format!("A caller was turned away: {error}"));
                            }
                            thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                    };
                    let turn = Turn::take(&busy);
                    let (stop, answer) = (Arc::clone(&stop), Arc::clone(&answer));
                    let noted = Arc::clone(&note);
                    // Nobody is told when no thread can be started; the caller sees
                    // that the connection ends.
                    let _ = thread::Builder::new().spawn(move || {
                        if let Err(error) = serve(&mut stream, &stop, turn.is_some(), &*answer) {
                            noted(&format!("An answer could not be sent: {error}"));
                        }
                    });
                }
            })?;
        // Last, so that the file never names an app that does not listen.
        publish(&server.base, address.port(), &server.secret)?;
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        withdraw(&self.base, &self.secret);
        // Wakes the thread, which then sees that it has to stop.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(200));
    }
}

/// One of the places for questions, given back when it is dropped.
struct Turn(Arc<AtomicUsize>);

impl Turn {
    fn take(busy: &Arc<AtomicUsize>) -> Option<Self> {
        let turn = Self(Arc::clone(busy));
        (busy.fetch_add(1, Ordering::Relaxed) < MAX_AT_ONCE).then_some(turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn serve(
    stream: &mut AuthenticatedStream,
    stop: &AtomicBool,
    has_turn: bool,
    answer: &impl Fn(Request) -> Reply,
) -> io::Result<()> {
    let request = stream.read_frame()?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let reply = match decode(&request) {
        Ok(_) if !has_turn => Reply::Error("too many questions at once; ask again".into()),
        Ok(request) => answer(request),
        Err(error) => Reply::Error(error.to_string()),
    };
    let reply = encode(&reply)?;
    if reply.len() > crate::MAX_FRAME_SIZE {
        let error = "the answer is too long; ask for less at once";
        return stream.write_frame(&encode(&Reply::Error(error.into()))?);
    }
    stream.write_frame(&reply)
}

#[derive(Debug)]
pub enum AskError {
    NotRunning,
    /// The app is running, and AI access is off.
    Off,
    /// AI access should be on, but the app cannot be reached.
    NoConnection(io::Error),
    Failed(io::Error),
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NotRunning => f.write_str("SESPstudio is not running"),
            Self::Off => f.write_str("SESPstudio is running, but AI access is off in it"),
            Self::NoConnection(error) => {
                write!(f, "SESPstudio is running, but cannot be reached: {error}")
            }
            Self::Failed(error) => write!(f, "SESPstudio did not answer: {error}"),
        }
    }
}

impl std::error::Error for AskError {}

/// Ask the running app one question. `base` is the user's local app data.
pub fn ask(base: &Path, request: Request) -> Result<Reply, AskError> {
    let (address, secret) = find(base).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound if is_running(base) == Some(true) => AskError::Off,
        io::ErrorKind::NotFound => AskError::NotRunning,
        _ => AskError::Failed(error),
    })?;
    let mut stream = connect(address, &secret).map_err(|error| match is_running(base) {
        // A crashed app left the file behind: nobody, or somebody else, has its port.
        Some(false) => AskError::NotRunning,
        _ => AskError::NoConnection(error),
    })?;
    let ask = |request: Request| {
        stream.wait_up_to(ANSWER_TIME)?;
        stream.write_frame(&encode(&request)?)?;
        decode(&stream.read_frame()?)
    };
    let mut ask = ask;
    ask(request).map_err(AskError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PluginList;
    use std::{io::Read, sync::atomic::AtomicUsize};

    #[test]
    fn answers_until_it_is_dropped() {
        let base = tempfile::tempdir().unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        assert!(matches!(
            ask(base.path(), Request::ListPlugins),
            Err(AskError::NotRunning)
        ));
        let app = crate::announce(base.path()).unwrap();
        assert!(matches!(
            ask(base.path(), Request::ListPlugins),
            Err(AskError::Off)
        ));
        let server = Server::start(base.path(), move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            Reply::Plugins(PluginList::default())
        })
        .unwrap();
        // Strangers do not get an answer and do not stop the service.
        let mut stranger = TcpStream::connect(server.address).unwrap();
        stranger.read_exact(&mut [0; 32]).unwrap();
        drop(stranger);
        assert!(connect(server.address, &SessionSecret([0; 32])).is_err());
        for _ in 0..3 {
            let reply = ask(base.path(), Request::ListPlugins).unwrap();
            assert_eq!(reply, Reply::Plugins(PluginList::default()));
        }
        // A caller with the key that sends something unknown is told so.
        let mut stream = connect(server.address, &server.secret).unwrap();
        stream.write_frame(b"delete everything").unwrap();
        let reply = decode::<Reply>(&stream.read_frame().unwrap()).unwrap();
        assert!(matches!(reply, Reply::Error(_)));
        assert_eq!(asked.load(Ordering::Relaxed), 3);

        // A second window does not take over, and the first one stays reachable.
        let second = Server::start(base.path(), |_| Reply::Error("second".into()));
        let error = second.err().unwrap().to_string();
        assert!(error.contains("another SESPstudio window"), "{error}");
        assert!(ask(base.path(), Request::ListPlugins).is_ok());

        let (address, secret) = (server.address, server.secret.clone());
        drop(server);
        let error = ask(base.path(), Request::ListPlugins).unwrap_err();
        assert!(error.to_string().contains("AI access is off"));
        // As after a crash: the file is there, and nobody listens.
        publish(base.path(), address.port(), &secret).unwrap();
        let mut open = true;
        for _ in 0..100 {
            open = TcpStream::connect(address).is_ok();
            if !open {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!open, "the service still listens");
        let error = ask(base.path(), Request::ListPlugins).unwrap_err();
        assert!(error.to_string().contains("cannot be reached"), "{error}");
        drop(app);
        let error = ask(base.path(), Request::ListPlugins).unwrap_err();
        assert!(error.to_string().contains("not running"), "{error}");
        // What a crashed app left behind does not keep a new one from starting.
        let _new = Server::start(base.path(), |_| Reply::Error("new".into())).unwrap();
        assert!(ask(base.path(), Request::ListPlugins).is_ok());
    }

    #[test]
    fn callers_without_an_answer_are_noted() {
        let base = tempfile::tempdir().unwrap();
        let notes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let written = Arc::clone(&notes);
        let server = Server::start_noting(
            base.path(),
            |_| Reply::Error("no".into()),
            move |note| written.lock().unwrap().push(note.to_owned()),
        )
        .unwrap();
        let wait_for = |count| {
            for _ in 0..500 {
                if notes.lock().unwrap().len() >= count {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("{:?}", notes.lock().unwrap());
        };
        assert!(connect(server.address, &SessionSecret([0; 32])).is_err());
        wait_for(1);
        // The right key, and then nothing.
        drop(connect(server.address, &server.secret).unwrap());
        wait_for(2);
        drop(server);
        thread::sleep(Duration::from_millis(50));
        let notes = notes.lock().unwrap();
        assert!(notes[0].contains("turned away: authentication failed"));
        assert!(notes[1].contains("could not be sent"));
        assert_eq!(notes.len(), 2, "{notes:?}");
    }

    #[test]
    fn several_questions_are_answered_at_once_up_to_a_limit() {
        let base = tempfile::tempdir().unwrap();
        // The first ones wait until the last one was turned away.
        let full = Arc::new(AtomicBool::new(false));
        let (wait, started) = (Arc::clone(&full), Arc::new(AtomicUsize::new(0)));
        let count = Arc::clone(&started);
        let _server = Server::start(base.path(), move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            while !wait.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(2));
            }
            Reply::Error("answered".into())
        })
        .unwrap();
        let said = |reply: Reply| match reply {
            Reply::Error(text) => text,
            other => panic!("{other:?}"),
        };
        thread::scope(|scope| {
            let first: Vec<_> = (0..MAX_AT_ONCE)
                .map(|_| scope.spawn(|| ask(base.path(), Request::ListPlugins).unwrap()))
                .collect();
            while started.load(Ordering::Relaxed) < MAX_AT_ONCE {
                thread::sleep(Duration::from_millis(2));
            }
            let extra = said(ask(base.path(), Request::ListPlugins).unwrap());
            full.store(true, Ordering::Relaxed);
            assert!(extra.contains("too many"), "{extra}");
            for asked in first {
                assert_eq!(said(asked.join().unwrap()), "answered");
            }
        });
        // The places are free again.
        let mut again = String::new();
        for _ in 0..100 {
            again = said(ask(base.path(), Request::ListPlugins).unwrap());
            if again == "answered" {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(again, "answered");
    }

    #[test]
    fn too_long_answers_and_missing_folders_are_errors() {
        let base = tempfile::tempdir().unwrap();
        let long = || Reply::Error("x".repeat(crate::MAX_FRAME_SIZE));
        let server = Server::start(base.path(), move |_| long()).unwrap();
        let reply = ask(base.path(), Request::ListPlugins).unwrap();
        assert_eq!(
            reply,
            Reply::Error("the answer is too long; ask for less at once".into())
        );
        drop(server);
        let nowhere = Path::new("relative");
        assert!(Server::start(nowhere, move |_| long()).is_err());
        let error = ask(nowhere, Request::ListPlugins).unwrap_err();
        assert!(error.to_string().contains("did not answer"));
    }
}
