use std::io::{self, Read};
use std::process::exit;
use std::sync::mpsc::{Receiver, channel};

/// Stdin, read by a thread of its own that ends the process when the pipe
/// closes. Without it a worker busy with a request would outlive its parent.
///
/// `rw-project`'s stand-in worker has the same one: `rw-part`, all the two
/// share, may not use threads.
pub struct WatchedStdin {
    chunks: Receiver<Vec<u8>>,
    current: io::Cursor<Vec<u8>>,
}

impl WatchedStdin {
    pub fn new() -> Self {
        let (send, chunks) = channel();
        std::thread::spawn(move || {
            let mut stdin = io::stdin();
            let mut buf = vec![0; 1 << 16];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => exit(0),
                    Ok(n) if send.send(buf[..n].to_vec()).is_ok() => {}
                    _ => exit(1),
                }
            }
        });
        Self {
            chunks,
            current: io::Cursor::default(),
        }
    }
}

impl Read for WatchedStdin {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.current.read(buf)? {
                0 if !buf.is_empty() => match self.chunks.recv() {
                    Ok(next) => self.current = io::Cursor::new(next),
                    Err(_) => return Ok(0),
                },
                n => return Ok(n),
            }
        }
    }
}
