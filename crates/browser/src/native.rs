//! Chrome native-messaging framing and the host loop.
//!
//! Each message is a 32-bit length in native byte order (little-endian on
//! Windows) followed by UTF-8 JSON. The host forwards each request to the
//! app as one JSON line and returns the app's one-line reply.

use std::io::{self, BufRead, BufReader, Read, Write};

use crate::protocol::{Reply, extension_origin};

/// Largest message accepted from the extension.
pub const MAX_MESSAGE_BYTES: u32 = 64 * 1024;

/// Read one message. `Ok(None)` at end of input (Chrome closed the port).
pub fn read_message<R: Read>(r: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0_u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len);
    if len > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too large",
        ));
    }
    let mut buf = vec![0_u8; len as usize];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

pub fn write_message<W: Write>(w: &mut W, json: &[u8]) -> io::Result<()> {
    let len = u32::try_from(json.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "reply too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(json)?;
    w.flush()
}

fn reply_bytes(reply: &Reply) -> Vec<u8> {
    serde_json::to_vec(reply).unwrap_or_else(|_| br#"{"ok":false,"error":"internal"}"#.to_vec())
}

/// A connection to the app (a named pipe in production).
pub trait AppLink: Read + Write {}
impl<T: Read + Write> AppLink for T {}

/// Forward one request line, return the reply line.
fn forward(link: &mut BufReader<Box<dyn AppLink>>, request: &str) -> io::Result<Vec<u8>> {
    let writer = link.get_mut();
    writer.write_all(request.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    let mut reply = String::new();
    let n = link
        .by_ref()
        .take(u64::from(MAX_MESSAGE_BYTES))
        .read_line(&mut reply)?;
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "app closed the connection",
        ));
    }
    Ok(reply.trim_end().as_bytes().to_vec())
}

/// Run the native-messaging host until Chrome closes stdin. Returns the
/// process exit code. `origin` is the first command-line argument Chrome
/// passes; `connect` opens a connection to the running app.
pub fn run_host<I, O, C>(origin: &str, mut input: I, mut output: O, mut connect: C) -> i32
where
    I: Read,
    O: Write,
    C: FnMut() -> io::Result<Box<dyn AppLink>>,
{
    if origin != extension_origin() {
        // Not our extension: answer nothing useful and exit.
        let _ = write_message(&mut output, &reply_bytes(&Reply::error("forbidden_origin")));
        return 2;
    }
    let mut link: Option<BufReader<Box<dyn AppLink>>> = None;
    loop {
        let message = match read_message(&mut input) {
            Ok(Some(m)) => m,
            Ok(None) => return 0,
            Err(_) => return 1,
        };
        // Structural check only; the app validates the content.
        let reply = match serde_json::from_slice::<serde_json::Value>(&message) {
            Ok(value) if value.is_object() => {
                let request = value.to_string();
                let mut result = Err(io::Error::other("not connected"));
                for _attempt in 0..2 {
                    if link.is_none() {
                        link = connect().ok().map(BufReader::new);
                    }
                    let Some(open) = link.as_mut() else { break };
                    result = forward(open, &request);
                    if result.is_ok() {
                        break;
                    }
                    link = None;
                }
                result.unwrap_or_else(|_| reply_bytes(&Reply::error("app_not_running")))
            }
            _ => reply_bytes(&Reply::error("invalid_message")),
        };
        if write_message(&mut output, &reply).is_err() {
            return 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    use super::*;

    fn framed(messages: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for m in messages {
            write_message(&mut out, m.as_bytes()).unwrap();
        }
        out
    }

    fn replies(mut bytes: &[u8]) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        while let Some(m) = read_message(&mut bytes).unwrap() {
            out.push(serde_json::from_slice(&m).unwrap());
        }
        out
    }

    /// Fake app: records request lines, answers `{"ok":true}`.
    struct FakeApp {
        seen: Arc<Mutex<Vec<String>>>,
        pending: Vec<u8>,
        out: Cursor<Vec<u8>>,
    }
    impl Read for FakeApp {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.out.read(buf)
        }
    }
    impl Write for FakeApp {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.pending.extend_from_slice(buf);
            while let Some(i) = self.pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=i).collect();
                self.seen
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&line).trim().to_owned());
                let pos = self.out.position();
                self.out.get_mut().extend_from_slice(b"{\"ok\":true}\n");
                self.out.set_position(pos);
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn framing_round_trips_and_limits_size() {
        let bytes = framed(&["{\"a\":1}"]);
        assert_eq!(
            read_message(&mut &bytes[..]).unwrap().unwrap(),
            b"{\"a\":1}"
        );
        let mut big = (MAX_MESSAGE_BYTES + 1).to_le_bytes().to_vec();
        big.extend(vec![b' '; 8]);
        assert!(read_message(&mut &big[..]).is_err());
        assert!(read_message(&mut &[][..]).unwrap().is_none());
    }

    #[test]
    fn host_refuses_other_origins() {
        let mut out = Vec::new();
        let code = run_host(
            "chrome-extension://someotherextensionid/",
            &framed(&["{}"])[..],
            &mut out,
            || Err(io::Error::other("must not connect")),
        );
        assert_eq!(code, 2);
        assert_eq!(replies(&out)[0]["error"], "forbidden_origin");
    }

    #[test]
    fn host_forwards_objects_and_rejects_garbage() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = Arc::clone(&seen);
        let mut out = Vec::new();
        let input = framed(&[r#"{"type":"status","v":1}"#, "[1,2]", "not json"]);
        let code = run_host(&extension_origin(), &input[..], &mut out, move || {
            Ok(Box::new(FakeApp {
                seen: Arc::clone(&s),
                pending: Vec::new(),
                out: Cursor::new(Vec::new()),
            }) as Box<dyn AppLink>)
        });
        assert_eq!(code, 0);
        let r = replies(&out);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0]["ok"], true);
        assert_eq!(r[1]["error"], "invalid_message");
        assert_eq!(r[2]["error"], "invalid_message");
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            [r#"{"type":"status","v":1}"#]
        );
    }

    #[test]
    fn host_reports_when_app_is_not_running() {
        let mut out = Vec::new();
        let input = framed(&[r#"{"type":"status","v":1}"#]);
        run_host(&extension_origin(), &input[..], &mut out, || {
            Err(io::Error::new(io::ErrorKind::NotFound, "no pipe"))
        });
        assert_eq!(replies(&out)[0]["error"], "app_not_running");
    }
}
