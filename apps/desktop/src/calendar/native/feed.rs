use mail_core::Uuid;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub(super) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing calendar directory"))?;
    fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary.write_all(bytes)?;
    temporary.persist(path)?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    key: Uuid,
}

pub(super) struct Feed {
    pub address: String,
    socket: SocketAddr,
    stopped: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pub published: Arc<AtomicU64>,
}

impl Feed {
    pub fn start(dir: &Path, scope: Arc<AtomicU64>) -> io::Result<Self> {
        let config = dir.join("subscription.json");
        let saved: Option<Endpoint> = match fs::read(&config) {
            Ok(bytes) => Some(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, saved.as_ref().map_or(0, |e| e.port)))?;
        let socket = listener.local_addr()?;
        let key = saved.as_ref().map_or_else(Uuid::new_v4, |e| e.key);
        if saved.is_none() {
            write_private(
                &config,
                &serde_json::to_vec(&Endpoint {
                    port: socket.port(),
                    key,
                })?,
            )?;
        }
        let route = format!("/{key}/better-mail.ics");
        let host = socket.to_string();
        let address = format!("http://{host}{route}");
        let published = Arc::new(AtomicU64::new(u64::MAX));
        let current = published.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let path = dir.join(super::FILE);
        let worker = std::thread::Builder::new()
            .name("calendar-subscription".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(mut stream) = incoming else { break };
                    let _ = respond(&mut stream, &host, &route, &path, &scope, &current);
                }
            })?;
        Ok(Self {
            address,
            socket,
            stopped,
            worker: Some(worker),
            published,
        })
    }
}

/// One bounded request per connection. No polling and no per-reader threads.
fn respond(
    stream: &mut TcpStream,
    host: &str,
    route: &str,
    path: &Path,
    scope: &AtomicU64,
    published: &AtomicU64,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut buffer = [0; 8192];
    let mut used = 0;
    let (status, head) = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || used == buffer.len() {
            break ("400 Bad Request", true);
        }
        stream.set_read_timeout(Some(remaining))?;
        let size = stream.read(&mut buffer[used..])?;
        if size == 0 {
            return Ok(());
        }
        used += size;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&buffer[..used]) {
            Ok(httparse::Status::Partial) => continue,
            Err(_) => break ("400 Bad Request", true),
            _ => {}
        }
        let matched = request
            .headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("host") && h.value == host.as_bytes());
        let status = if request.path != Some(route) || !matched {
            "404 Not Found"
        } else if !matches!(request.method, Some("GET" | "HEAD")) {
            "405 Method Not Allowed"
        } else if scope.load(Ordering::Acquire) != published.load(Ordering::Acquire) {
            "503 Service Unavailable"
        } else {
            "200 OK"
        };
        break (status, request.method == Some("HEAD"));
    };
    if status != "200 OK" {
        return write!(
            stream,
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        );
    }
    let mut file = File::open(path)?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/calendar; charset=utf-8\r\nCache-Control: private, no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        file.metadata()?.len()
    )?;
    if !head {
        io::copy(&mut file, stream)?;
    }
    Ok(())
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.socket, Duration::from_millis(100));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
