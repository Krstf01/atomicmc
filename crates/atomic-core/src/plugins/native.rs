//! Runs a plugin that is a program of its own instead of a WebAssembly module, such as a Bukkit plugin that was compiled
//! ahead of time. **An experiment**: Unix only, and the program is not confined. It can do what the server can.
//!
//! It gets the same messages as a module, over a socket that is its standard input and output. A frame is a length (four
//! bytes, the highest first), one byte that says what it is, and JSON:
//!
//! - `!` from the server: a [`Call`](atomic_plugin_api::Call).
//! - `?` from the program while it handles one: a [`Request`].
//! - `=` the answer to either, `{"Ok": value}` or `{"Err": error}`.
//!
//! The server only listens while it waits for an answer, so everything happens at a fixed moment of a tick, as with
//! modules.

use super::engine::{Crash, Desk, answer};
use atomic_plugin_api::Error;
use serde_json::Value;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// More than this in one frame is a mistake.
const MAX_FRAME: usize = 64 << 20;
/// What a program may take to end after its last message.
const GOODBYE: Duration = Duration::from_millis(500);

/// Whether a file is a program of this system rather than a module.
pub fn is_program(file: &[u8]) -> bool {
    file.starts_with(b"\x7fELF")
}

/// A running program.
pub struct Program {
    /// Only gone while it is dropped.
    child: Option<Child>,
    link: UnixStream,
}

impl Program {
    /// `folder` is where it may keep files. It is the working directory of the program.
    pub fn start(file: &Path, folder: &Path) -> Result<Self, String> {
        let start = || {
            std::fs::create_dir_all(folder)?;
            let file = file.canonicalize()?;
            let (link, theirs) = UnixStream::pair()?;
            let output = theirs.try_clone()?;
            let child = Command::new(file)
                .current_dir(folder)
                .env_clear()
                .stdin(Stdio::from(OwnedFd::from(theirs)))
                .stdout(Stdio::from(OwnedFd::from(output)))
                .spawn()?;
            Ok(Self { child: Some(child), link })
        };
        start().map_err(|e: io::Error| format!("the program cannot start: {e}"))
    }

    /// Give it a message, serve what it asks for meanwhile, and get its answer.
    pub fn call(&mut self, desk: &mut dyn Desk, message: &[u8], limit: Duration) -> Result<Result<Value, Error>, Crash> {
        let until = Instant::now() + limit;
        self.exchange(desk, message, until).map_err(|e| {
            // It may be in the middle of anything, so it gets no time to end by itself.
            let _ = self.child.as_mut().map(Child::kill);
            Crash(match e.kind() {
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => format!("it took longer than {} ms and was stopped", limit.as_millis()),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset => "the program ended".into(),
                _ => e.to_string(),
            })
        })
    }

    fn exchange(&mut self, desk: &mut dyn Desk, message: &[u8], until: Instant) -> io::Result<Result<Value, Error>> {
        self.write(b'!', message, until)?;
        loop {
            match self.read(until)? {
                (b'?', request) => {
                    let answer = serde_json::to_vec(&answer(&request, |r| desk.serve(r)))?;
                    self.write(b'=', &answer, until)?;
                }
                (b'=', answer) => return Ok(serde_json::from_slice(&answer)?),
                (other, _) => return Err(io::Error::other(format!("it sent a frame of the unknown kind {other}"))),
            }
        }
    }

    fn write(&mut self, kind: u8, body: &[u8], until: Instant) -> io::Result<()> {
        let mut frame = Vec::with_capacity(body.len() + 5);
        frame.extend((body.len() as u32 + 1).to_be_bytes());
        frame.push(kind);
        frame.extend(body);
        let mut rest = &frame[..];
        while !rest.is_empty() {
            self.link.set_write_timeout(Some(left(until)?))?;
            match self.link.write(rest) {
                Ok(0) => return Err(io::ErrorKind::BrokenPipe.into()),
                Ok(n) => rest = &rest[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn read(&mut self, until: Instant) -> io::Result<(u8, Vec<u8>)> {
        let mut head = [0; 5];
        self.fill(&mut head, until)?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if len == 0 || len > MAX_FRAME {
            return Err(io::Error::other(format!("it sent a frame of {len} bytes")));
        }
        let mut body = vec![0; len - 1];
        self.fill(&mut body, until)?;
        Ok((head[4], body))
    }

    /// A timeout of the socket counts from every read, so what is left is set again each time.
    fn fill(&mut self, mut into: &mut [u8], until: Instant) -> io::Result<()> {
        while !into.is_empty() {
            self.link.set_read_timeout(Some(left(until)?))?;
            match self.link.read(into) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => into = &mut into[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Bytes of memory in use, those it shares with other copies included.
    pub fn memory(&self) -> usize {
        let pages = self.child.as_ref().and_then(|c| std::fs::read_to_string(format!("/proc/{}/statm", c.id())).ok());
        pages.and_then(|p| p.split(' ').nth(1)?.parse::<usize>().ok()).unwrap_or(0) * 4096
    }
}

fn left(until: Instant) -> io::Result<Duration> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
}

impl Drop for Program {
    /// It ends by itself once the link is closed. The game does not wait for that.
    fn drop(&mut self) {
        let _ = self.link.shutdown(std::net::Shutdown::Both);
        let Some(mut child) = self.child.take() else { return };
        let end = move || {
            let until = Instant::now() + GOODBYE;
            while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = child.kill();
            let _ = child.wait();
        };
        let _ = std::thread::Builder::new().name("atomic-plugin-end".into()).spawn(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atomic_plugin_api::{ErrorCode, Request};
    use std::os::unix::fs::PermissionsExt;

    struct Clerk(Vec<Request>);

    impl Desk for Clerk {
        fn serve(&mut self, request: Request) -> Result<Value, Error> {
            self.0.push(request);
            Ok(7.into())
        }
    }

    /// A program in the shell, since the format does not depend on the language.
    fn script(body: &str) -> Program {
        let folder = std::env::temp_dir().join(format!("atomic-native-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("plugin");
        std::fs::write(&file, format!("#!/bin/sh\nPATH=/usr/bin:/bin\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o700)).unwrap();
        Program::start(&file, &folder).unwrap()
    }

    #[test]
    fn it_asks_and_answers() {
        // Reads the message "hi", asks for the time, reads {"Ok":7} and answers with null.
        let mut p = script(r#"head -c 7 >/dev/null; printf '\000\000\000\015?{"op":"now"}'; head -c 13 >/dev/null; printf '\000\000\000\014={"Ok":null}'; cat >/dev/null"#);
        let mut clerk = Clerk(Vec::new());
        assert_eq!(p.call(&mut clerk, b"hi", Duration::from_secs(5)).unwrap(), Ok(Value::Null));
        assert!(matches!(clerk.0[..], [Request::Now]), "{:?}", clerk.0);
        assert!(p.memory() > 0);
    }

    #[test]
    fn what_hangs_or_ends_is_a_crash() {
        let mut clerk = Clerk(Vec::new());
        let begun = Instant::now();
        let hangs = script("exec sleep 60").call(&mut clerk, b"hi", Duration::from_millis(100)).unwrap_err();
        assert!(hangs.0.contains("longer than 100 ms"), "{}", hangs.0);
        assert!(begun.elapsed() < Duration::from_secs(2));
        let ends = script("exit 3").call(&mut clerk, b"hi", Duration::from_secs(5)).unwrap_err();
        assert!(ends.0.contains("ended"), "{}", ends.0);
    }

    #[test]
    fn a_wrong_request_is_answered() {
        let unknown = answer(br#"{"op":"fly_to_the_moon"}"#, |_| Ok(Value::Null)).unwrap_err();
        assert_eq!(unknown.code, ErrorCode::Unsupported);
    }
}
