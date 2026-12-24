//! A loopback HTTP server, for the probes that stand in for the model or try a
//! hook or permission tool of their own: it accepts `POST` from a caller holding
//! the bearer token, and nothing else.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

const MAX_HEADER_BYTES: u64 = 64 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 32;
/// An unauthenticated caller may not hold a connection slot for longer.
const UNAUTHENTICATED_READ: Duration = Duration::from_secs(10);

/// Takes a request body. An empty reply is `202 Accepted`, and `None` refuses
/// with `400`.
pub type Handler = Arc<dyn Fn(Vec<u8>) -> Option<Vec<u8>> + Send + Sync>;

pub struct Server {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Server {
    pub fn start(token: String, handler: Handler) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let open = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            for stream in listener.incoming() {
                if stopping.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    open.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let (token, handler, open) = (token.clone(), handler.clone(), open.clone());
                thread::spawn(move || {
                    // A broken connection only affects its own request.
                    let _ = serve(stream, &token, &handler);
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(Self { address, stop })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Unblocks `accept`.
        let _ = TcpStream::connect(self.address);
    }
}

fn serve(stream: TcpStream, token: &str, handler: &Handler) -> io::Result<()> {
    let mut writer = stream.try_clone()?;
    stream.set_read_timeout(Some(UNAUTHENTICATED_READ))?;
    let mut reader = BufReader::new(stream);
    let expected = format!("Bearer {token}");
    loop {
        let mut head = (&mut reader).take(MAX_HEADER_BYTES);
        let mut request_line = String::new();
        if head.read_line(&mut request_line)? == 0 {
            return Ok(());
        }
        let (mut length, mut authorized) = (0usize, false);
        loop {
            let mut line = String::new();
            if head.read_line(&mut line)? == 0 {
                return Ok(());
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                match value.parse() {
                    Ok(n) if n <= MAX_BODY_BYTES => length = n,
                    _ => return respond(&mut writer, "413 Content Too Large", None),
                }
            } else if name.eq_ignore_ascii_case("authorization") {
                authorized = value == expected;
            }
        }
        // Refuse before reading a body from an unauthenticated caller.
        if !authorized {
            respond(&mut writer, "401 Unauthorized", None)?;
            // Closing with the body unread can reset the connection before the
            // caller sees the reply.
            io::copy(&mut reader.take(length as u64), &mut io::sink())?;
            return Ok(());
        }
        // The CLI may leave an authenticated connection idle for a long time.
        reader.get_ref().set_read_timeout(None)?;
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        if !request_line.starts_with("POST ") {
            respond(&mut writer, "405 Method Not Allowed", None)?;
            continue;
        }
        match handler(body) {
            Some(reply) if reply.is_empty() => respond(&mut writer, "202 Accepted", None)?,
            Some(reply) => respond(&mut writer, "200 OK", Some(&reply))?,
            None => respond(&mut writer, "400 Bad Request", None)?,
        }
    }
}

fn respond(writer: &mut TcpStream, status: &str, body: Option<&[u8]>) -> io::Result<()> {
    let body = body.unwrap_or_default();
    let kind = if body.starts_with(b"event: ") {
        "text/event-stream"
    } else {
        "application/json"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    writer.write_all(&[head.as_bytes(), body].concat())
}
