use sesp_ipc::{LocalListener, SessionSecret, connect};
use std::{thread, time::Instant};

fn main() {
    let secret = SessionSecret::generate().unwrap();
    let listener = LocalListener::bind(secret.clone()).unwrap();
    let address = listener.local_addr().unwrap();
    let start = Instant::now();
    thread::scope(|scope| {
        let server = scope.spawn(|| {
            for _ in 0..100 {
                listener.accept().unwrap();
            }
        });
        for _ in 0..100 {
            connect(address, &secret).unwrap();
        }
        server.join().unwrap();
    });
    println!("100 local authenticated handshakes: {:?}", start.elapsed());
}
