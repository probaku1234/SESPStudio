//! Local connection between SESPstudio and its AI helper `sespstudio-mcp`.
//!
//! The app listens only on this PC, and only while the user has allowed AI access. Each
//! time it makes a new key and leaves it with the port in the user's local app data,
//! where the helper finds it. Both sides prove that they know the key; it is never sent.
//! Any program that runs as the same Windows user can read that file.

mod protocol;
mod server;
mod session;
pub use protocol::{
    Action, LinkedRecord, OpenPlugin, PluginList, Reply, Request, ShownRecord, SuggestedChange,
    SuggestedCopy,
};
pub use server::{AskError, Server, ask};
pub use session::{Running, announce, claude_desktop_entry, claude_desktop_settings};

use ring::hmac;
use std::{
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    time::Duration,
};
use zeroize::Zeroize;

const MAGIC: &[u8; 4] = b"SSP1";
const TIMEOUT: Duration = Duration::from_secs(2);

/// Maximum size of one message, excluding its length prefix.
pub const MAX_FRAME_SIZE: usize = 1024 * 1024;

/// A successfully authenticated local connection.
#[derive(Debug)]
pub struct AuthenticatedStream(TcpStream);

impl AuthenticatedStream {
    /// How long to wait for the other side from now on.
    pub fn wait_up_to(&self, time: Duration) -> io::Result<()> {
        self.0.set_read_timeout(Some(time))
    }

    /// Receives a length-prefixed message without allocating beyond the limit.
    pub fn read_frame(&mut self) -> io::Result<Vec<u8>> {
        let result = (|| {
            let mut length = [0; 4];
            self.0.read_exact(&mut length)?;
            let size = u32::from_le_bytes(length) as usize;
            if size > MAX_FRAME_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "message exceeds limit",
                ));
            }
            let mut message = vec![0; size];
            self.0.read_exact(&mut message)?;
            Ok(message)
        })();
        if result.is_err() {
            let _ = self.0.shutdown(Shutdown::Both);
        }
        result
    }

    /// Sends one bounded message. Oversized input writes nothing.
    pub fn write_frame(&mut self, message: &[u8]) -> io::Result<()> {
        if message.len() > MAX_FRAME_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "message exceeds limit",
            ));
        }
        let result = self
            .0
            .write_all(&(message.len() as u32).to_le_bytes())
            .and_then(|()| self.0.write_all(message));
        if result.is_err() {
            let _ = self.0.shutdown(Shutdown::Both);
        }
        result
    }
}

fn proof(
    secret: &SessionSecret,
    role: &[u8],
    server_nonce: &[u8; 32],
    client_nonce: &[u8; 32],
) -> hmac::Tag {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret.0);
    let mut context = hmac::Context::with_key(&key);
    context.update(role);
    context.update(server_nonce);
    context.update(client_nonce);
    context.sign()
}

/// An in-memory session secret. Never include its contents in logs or arguments.
#[derive(Clone)]
pub struct SessionSecret([u8; 32]);

impl SessionSecret {
    pub fn generate() -> io::Result<Self> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        Ok(Self(bytes))
    }
}

impl Drop for SessionSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// A listener bound only to IPv4 loopback on an operating-system-selected port.
pub struct LocalListener {
    listener: TcpListener,
    secret: SessionSecret,
}

impl LocalListener {
    pub fn bind(secret: SessionSecret) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        Ok(Self { listener, secret })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accepts and authenticates a single connection, with bounded handshake time.
    pub fn accept(&self) -> io::Result<AuthenticatedStream> {
        let (mut stream, peer) = self.listener.accept()?;
        stream.set_nonblocking(false)?;
        if !peer.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "non-local peer",
            ));
        }
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut server_nonce = [0; 32];
        getrandom::fill(&mut server_nonce).map_err(io::Error::other)?;
        stream.write_all(&server_nonce)?;
        let mut handshake = [0; 68];
        stream.read_exact(&mut handshake)?;
        let client_nonce: [u8; 32] = handshake[4..36].try_into().expect("fixed slice");
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.secret.0);
        let mut message = Vec::with_capacity(70);
        message.extend_from_slice(b"client");
        message.extend_from_slice(&server_nonce);
        message.extend_from_slice(&client_nonce);
        if &handshake[..4] != MAGIC || hmac::verify(&key, &message, &handshake[36..]).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "authentication failed",
            ));
        }
        stream.write_all(proof(&self.secret, b"server", &server_nonce, &client_nonce).as_ref())?;
        Ok(AuthenticatedStream(stream))
    }
}

/// Connects to an explicitly supplied loopback address and authenticates.
pub fn connect(address: SocketAddr, secret: &SessionSecret) -> io::Result<AuthenticatedStream> {
    if address.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected IPv4 loopback",
        ));
    }
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut server_nonce = [0; 32];
    stream.read_exact(&mut server_nonce)?;
    let mut client_nonce = [0; 32];
    getrandom::fill(&mut client_nonce).map_err(io::Error::other)?;
    stream.write_all(MAGIC)?;
    stream.write_all(&client_nonce)?;
    stream.write_all(proof(secret, b"client", &server_nonce, &client_nonce).as_ref())?;
    let mut ack = [0; 32];
    stream.read_exact(&mut ack)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret.0);
    let mut message = Vec::with_capacity(70);
    message.extend_from_slice(b"server");
    message.extend_from_slice(&server_nonce);
    message.extend_from_slice(&client_nonce);
    if hmac::verify(&key, &message, &ack).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid handshake response",
        ));
    }
    Ok(AuthenticatedStream(stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Command, Stdio},
        thread,
    };

    #[test]
    fn child_process_handshake() {
        let Some(address) = std::env::var_os("SESP_IPC_TEST_ADDR") else {
            return;
        };
        let mut bytes = [0; 32];
        io::stdin().read_exact(&mut bytes).unwrap();
        let secret = SessionSecret(bytes);
        let address: SocketAddr = address.to_str().unwrap().parse().unwrap();
        connect(address, &secret).unwrap();
    }

    #[test]
    fn authenticates_another_process_using_an_inherited_test_pipe() {
        let secret = SessionSecret::generate().unwrap();
        let listener = LocalListener::bind(secret.clone()).unwrap();
        let address = listener.local_addr().unwrap();
        listener.listener.set_nonblocking(true).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::child_process_handshake", "--nocapture"])
            .env("SESP_IPC_TEST_ADDR", address.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(&secret.0).unwrap();
        drop(stdin);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match listener.accept() {
                Ok(_) => break,
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("child authentication failed: {error}");
                }
            }
        }
        assert!(child.wait().unwrap().success());
    }

    #[test]
    fn authenticates_local_peer() {
        let secret = SessionSecret::generate().unwrap();
        let listener = LocalListener::bind(secret.clone()).unwrap();
        let address = listener.local_addr().unwrap();
        assert!(address.ip().is_loopback());
        thread::scope(|scope| {
            let worker = scope.spawn(|| listener.accept());
            let _client = connect(address, &secret).unwrap();
            assert!(worker.join().unwrap().is_ok());
        });
    }

    #[test]
    fn exchanges_bounded_frames_and_rejects_oversized_messages() {
        let secret = SessionSecret([4; 32]);
        let listener = LocalListener::bind(secret.clone()).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let mut server = listener.accept().unwrap();
                assert_eq!(server.read_frame().unwrap(), b"hello");
                assert_eq!(server.read_frame().unwrap(), b"");
                server.write_frame(b"world").unwrap();
                assert_eq!(
                    server.read_frame().unwrap_err().kind(),
                    io::ErrorKind::InvalidData
                );
            });
            let mut client = connect(address, &secret).unwrap();
            assert_eq!(
                client
                    .write_frame(&vec![0; MAX_FRAME_SIZE + 1])
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            client.write_frame(b"hello").unwrap();
            client.write_frame(b"").unwrap();
            assert_eq!(client.read_frame().unwrap(), b"world");
            client
                .0
                .write_all(&((MAX_FRAME_SIZE as u32) + 1).to_le_bytes())
                .unwrap();
            worker.join().unwrap();
        });
    }

    #[test]
    fn accepts_maximum_frame_and_closes_on_truncated_payload() {
        let secret = SessionSecret([5; 32]);
        let listener = LocalListener::bind(secret.clone()).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let mut server = listener.accept().unwrap();
                assert_eq!(server.read_frame().unwrap().len(), MAX_FRAME_SIZE);
                assert_eq!(
                    server.read_frame().unwrap_err().kind(),
                    io::ErrorKind::UnexpectedEof
                );
            });
            let mut client = connect(address, &secret).unwrap();
            client.write_frame(&vec![42; MAX_FRAME_SIZE]).unwrap();
            client.0.write_all(&4_u32.to_le_bytes()).unwrap();
            client.0.write_all(b"x").unwrap();
            client.0.shutdown(Shutdown::Write).unwrap();
            worker.join().unwrap();
        });
    }

    #[test]
    fn rejects_wrong_secret_and_remote_address() {
        let secret = SessionSecret([1; 32]);
        let wrong = SessionSecret([2; 32]);
        let listener = LocalListener::bind(secret).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| listener.accept());
            assert!(connect(address, &wrong).is_err());
            assert_eq!(
                worker.join().unwrap().unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        });
        assert_eq!(
            connect("192.0.2.1:1234".parse().unwrap(), &wrong)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn rejects_truncated_handshake() {
        let listener = LocalListener::bind(SessionSecret([3; 32])).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| listener.accept());
            let mut client = TcpStream::connect(address).unwrap();
            let mut challenge = [0; 32];
            client.read_exact(&mut challenge).unwrap();
            client.write_all(b"SS").unwrap();
            drop(client);
            assert_eq!(
                worker.join().unwrap().unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        });
    }

    #[test]
    fn rejects_wrong_protocol_marker_even_with_valid_secret() {
        let secret = SessionSecret([9; 32]);
        let listener = LocalListener::bind(secret.clone()).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| listener.accept());
            let mut client = TcpStream::connect(address).unwrap();
            let mut challenge = [0; 32];
            client.read_exact(&mut challenge).unwrap();
            client.write_all(b"NOPE").unwrap();
            let nonce = [3; 32];
            client.write_all(&nonce).unwrap();
            client
                .write_all(proof(&secret, b"client", &challenge, &nonce).as_ref())
                .unwrap();
            assert_eq!(
                worker.join().unwrap().unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        });
    }

    #[test]
    fn rejects_replaying_a_previous_client_proof() {
        let secret = SessionSecret([11; 32]);
        let listener = LocalListener::bind(secret.clone()).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                assert!(listener.accept().is_ok());
                assert_eq!(
                    listener.accept().unwrap_err().kind(),
                    io::ErrorKind::PermissionDenied
                );
            });
            let mut first = TcpStream::connect(address).unwrap();
            let mut first_challenge = [0; 32];
            first.read_exact(&mut first_challenge).unwrap();
            let client_nonce = [12; 32];
            let mut transcript = Vec::new();
            transcript.extend_from_slice(MAGIC);
            transcript.extend_from_slice(&client_nonce);
            transcript.extend_from_slice(
                proof(&secret, b"client", &first_challenge, &client_nonce).as_ref(),
            );
            first.write_all(&transcript).unwrap();
            let mut response = [0; 32];
            first.read_exact(&mut response).unwrap();
            let mut second = TcpStream::connect(address).unwrap();
            let mut second_challenge = [0; 32];
            second.read_exact(&mut second_challenge).unwrap();
            second.write_all(&transcript).unwrap();
            worker.join().unwrap();
        });
    }

    #[test]
    fn rejects_invalid_server_acknowledgement() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = server.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let (mut stream, _) = server.accept().unwrap();
                stream.write_all(&[5; 32]).unwrap();
                let mut input = [0; 68];
                stream.read_exact(&mut input).unwrap();
                input.zeroize();
                stream.write_all(&[0; 32]).unwrap();
            });
            assert_eq!(
                connect(address, &SessionSecret([7; 32]))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            worker.join().unwrap();
        });
    }

    #[test]
    fn stalled_handshake_times_out() {
        let listener = LocalListener::bind(SessionSecret([3; 32])).unwrap();
        let address = listener.local_addr().unwrap();
        thread::scope(|scope| {
            let worker = scope.spawn(|| listener.accept());
            let _client = TcpStream::connect(address).unwrap();
            let error = worker.join().unwrap().unwrap_err();
            assert!(matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ));
        });
    }
}
