//! A real HTTP server used by the browser state tests.
//!
//! It is a plain `TcpListener` on the loopback interface, so the download engine
//! is exercised against real sockets, real `Content-Length`, real byte ranges and
//! real mid-body disconnects. Nothing here is a mock of the transport: the tests
//! read back what the server actually received, which is how a resumed offset is
//! proven rather than assumed.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// One request the fixture really received.
///
/// The row is published the moment the request headers are read, so a test that
/// watched the engine finish still finds the request that produced it. `status`
/// and `sent_bytes` are filled in while the response is written, so a body the
/// client aborted shows the partial `sent_bytes` it really sent instead of the
/// request missing from the log.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub range: Option<String>,
    pub if_range: Option<String>,
    /// Status of the response head, or 0 while no head was written yet.
    pub status: u16,
    /// Body bytes the fixture really wrote.
    pub sent_bytes: u64,
}

/// One request row that is filled in while its response is served.
type LiveRecord = Arc<Mutex<Recorded>>;

/// One row as it stands now.
fn live_snapshot(record: &LiveRecord) -> Recorded {
    record
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// A running fixture server.
pub struct Fixture {
    pub addr: SocketAddr,
    log: Arc<Mutex<Vec<LiveRecord>>>,
    stopped: Arc<AtomicBool>,
}

impl Fixture {
    /// Starts the server on a free loopback port.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the fixture binds a loopback port");
        let addr = listener.local_addr().expect("the fixture has an address");
        let log: Arc<Mutex<Vec<LiveRecord>>> = Arc::new(Mutex::new(Vec::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let attempts = Arc::new(AtomicUsize::new(0));
        {
            let log = Arc::clone(&log);
            let stopped = Arc::clone(&stopped);
            thread::spawn(move || {
                for incoming in listener.incoming() {
                    if stopped.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = incoming else { continue };
                    let log = Arc::clone(&log);
                    let attempts = Arc::clone(&attempts);
                    thread::spawn(move || {
                        let _ = serve(stream, &log, &attempts);
                    });
                }
            });
        }
        Self { addr, log, stopped }
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Every request the fixture received, oldest first.
    pub fn requests(&self) -> Vec<Recorded> {
        self.log
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .map(live_snapshot)
            .collect()
    }

    /// Requests received for one path, oldest first.
    pub fn requests_for(&self, path: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|record| record.path == path)
            .collect()
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A zip archive with one stored entry.
///
/// Built byte by byte so the test can assert that the published download is a
/// real zip rather than a payload that merely has the right length.
pub fn sample_zip() -> Vec<u8> {
    let mut content = b"hello from gamelauncher\n".to_vec();
    // The payload is large enough that a byte range, a pause and a slow transfer
    // are all meaningful, and its bytes are deterministic.
    content.extend((0..200_000u32).map(|index| (index % 251) as u8));
    stored_zip("game/payload.bin", &content)
}

pub const SHRUNK_BODY: &[u8] = b"replacement file\n";

/// A zip archive with one stored entry.
fn stored_zip(name: &str, content: &[u8]) -> Vec<u8> {
    let crc = crc32(content);
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(content);

    let central_offset = out.len() as u32;
    out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    let central_size = out.len() as u32 - central_offset;

    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn serve(
    stream: TcpStream,
    log: &Arc<Mutex<Vec<LiveRecord>>>,
    attempts: &Arc<AtomicUsize>,
) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (target.clone(), String::new()),
    };
    let params: HashMap<String, String> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let range = headers.get("range").cloned();
    let if_range = headers.get("if-range").cloned();

    let record: LiveRecord = Arc::new(Mutex::new(Recorded {
        method,
        path: path.clone(),
        range: range.clone(),
        if_range,
        status: 0,
        sent_bytes: 0,
    }));
    // The row is in the log before the response is written, so a request the
    // engine aborted mid-body is visible to the test as the request it really was.
    log.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(Arc::clone(&record));
    let payload = sample_zip();

    match path.as_str() {
        "/shrinking" => {
            if range.is_some() {
                set_status(&record, 416);
                let error_body = b"range outside changed file";
                write!(stream.try_clone()?,
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    SHRUNK_BODY.len(), error_body.len())?;
                stream.try_clone()?.write_all(error_body)?;
            } else if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                send_body(
                    &stream,
                    &record,
                    &payload,
                    None,
                    true,
                    None,
                    Some((40, 100)),
                )?;
            } else {
                send_body(&stream, &record, SHRUNK_BODY, None, true, None, None)?;
            }
        }
        "/zip" => {
            send_body(
                &stream,
                &record,
                &payload,
                range.as_deref(),
                true,
                None,
                None,
            )?;
        }
        "/named" => {
            send_body(
                &stream,
                &record,
                &payload,
                range.as_deref(),
                true,
                Some("attachment; filename*=UTF-8''%E6%B8%B8%E6%88%8F.zip"),
                None,
            )?;
        }
        "/slow" | "/norange" => {
            let chunks = params
                .get("chunks")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(10);
            let delay = params
                .get("delayMs")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(60);
            send_body(
                &stream,
                &record,
                &payload,
                range.as_deref(),
                path == "/slow",
                None,
                Some((chunks.max(1), delay)),
            )?;
        }
        "/truncate" => {
            // The response claims more bytes than it sends, so the engine must
            // never call this a success.
            let claimed = payload.len() as u64 + 4096;
            write!(
                stream.try_clone()?,
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
                 Content-Length: {claimed}\r\nAccept-Ranges: bytes\r\n\
                 Connection: close\r\n\r\n"
            )?;
            let mut sink = stream.try_clone()?;
            sink.write_all(&payload[..payload.len() / 2])?;
            set_status(&record, 200);
            set_sent(&record, (payload.len() / 2) as u64);
        }
        "/flaky" => {
            let seen = attempts.fetch_add(1, Ordering::SeqCst);
            let fail_first = params
                .get("failFirst")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1);
            if seen < fail_first {
                set_status(&record, 503);
                write!(
                    stream.try_clone()?,
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\
                     Connection: close\r\n\r\n"
                )?;
            } else {
                send_body(
                    &stream,
                    &record,
                    &payload,
                    range.as_deref(),
                    true,
                    None,
                    None,
                )?;
            }
        }
        _ => {
            set_status(&record, 404);
            write!(
                stream.try_clone()?,
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
        }
    }
    Ok(())
}

/// Records the status of the response head.
fn set_status(record: &LiveRecord, status: u16) {
    record
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .status = status;
}

/// Records the body bytes written so far.
fn set_sent(record: &LiveRecord, sent: u64) {
    record
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .sent_bytes = sent;
}

#[allow(clippy::too_many_arguments)]
fn send_body(
    stream: &TcpStream,
    record: &LiveRecord,
    payload: &[u8],
    range: Option<&str>,
    supports_ranges: bool,
    content_disposition: Option<&str>,
    slow: Option<(usize, u64)>,
) -> std::io::Result<()> {
    let total = payload.len() as u64;
    let requested = range.and_then(parse_requested_start);
    let mut offset = 0u64;
    let mut status = 200u16;
    if supports_ranges {
        if let Some(start) = requested {
            if start >= total {
                set_status(record, 416);
                write!(
                    stream.try_clone()?,
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\n\
                     Content-Length: 0\r\nConnection: close\r\n\r\n"
                )?;
                return Ok(());
            }
            offset = start;
            status = 206;
        }
    }
    set_status(record, status);

    let length = total - offset;
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/octet-stream\r\n\
         Content-Length: {length}\r\nETag: \"fixture-v1\"\r\n",
        if status == 206 {
            "Partial Content"
        } else {
            "OK"
        }
    );
    if supports_ranges {
        head.push_str("Accept-Ranges: bytes\r\n");
    }
    if let Some(disposition) = content_disposition {
        head.push_str(&format!("Content-Disposition: {disposition}\r\n"));
    }
    if status == 206 {
        head.push_str(&format!(
            "Content-Range: bytes {offset}-{}/{total}\r\n",
            total - 1
        ));
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut sink = stream.try_clone()?;
    sink.write_all(head.as_bytes())?;
    sink.flush()?;

    let body = &payload[offset as usize..];
    match slow {
        Some((chunks, delay_ms)) => {
            let chunk = body.len().div_ceil(chunks.max(1)).max(1);
            let mut written = 0usize;
            let slices: Vec<&[u8]> = body.chunks(chunk).collect();
            for (index, slice) in slices.iter().enumerate() {
                if sink.write_all(slice).is_err() {
                    break;
                }
                let _ = sink.flush();
                written += slice.len();
                set_sent(record, written as u64);
                // Pacing, and no sleep after the last chunk: the response is
                // complete as soon as its final byte is written.
                if index + 1 < slices.len() {
                    thread::sleep(Duration::from_millis(delay_ms));
                }
            }
        }
        None => {
            sink.write_all(body)?;
            set_sent(record, body.len() as u64);
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    Ok(())
}

fn parse_requested_start(range: &str) -> Option<u64> {
    let value = range.trim();
    let value = value
        .strip_prefix("bytes=")
        .or_else(|| value.strip_prefix("Bytes="))?;
    let value = value.split(',').next()?;
    let (start, _end) = value.split_once('-')?;
    start.trim().parse::<u64>().ok()
}
