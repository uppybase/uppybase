//! An uppybase that says what a test wants, and uppy itself to talk to it.
#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const KEY: &str = "uppy_test-key-that-stays-hidden";

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn is(&self, method: &str, path: &str) -> bool {
        self.method == method && self.path == path
    }
}

pub struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    delay: Duration,
    is_lost: bool,
}

pub fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        headers: Vec::new(),
        body: body.to_string(),
        delay: Duration::ZERO,
        is_lost: false,
    }
}

/// The request arrives and the connection breaks.
pub fn lost() -> Reply {
    Reply {
        is_lost: true,
        ..reply(200, json!({}))
    }
}

impl Reply {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn text(mut self, body: &str) -> Self {
        self.body = body.into();
        self
    }

    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

type Handler = dyn Fn(&Request) -> Reply + Send + Sync;

pub struct Server {
    pub port: u16,
    requests: Arc<Mutex<Vec<Request>>>,
    is_there: Arc<AtomicBool>,
    is_over: Arc<AtomicBool>,
}

impl Server {
    pub fn new(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            port: listener.local_addr().unwrap().port(),
            requests: Arc::default(),
            is_there: Arc::new(AtomicBool::new(true)),
            is_over: Arc::default(),
        };
        server.serve(listener, Arc::new(handler));

        server
    }

    fn serve(&self, listener: TcpListener, handler: Arc<Handler>) {
        let (port, requests) = (self.port, Arc::clone(&self.requests));
        let (is_there, is_over) = (Arc::clone(&self.is_there), Arc::clone(&self.is_over));

        thread::spawn(move || {
            let mut listener = Some(listener);
            while !is_over.load(Ordering::SeqCst) {
                if !is_there.load(Ordering::SeqCst) {
                    listener = None;
                } else if listener.is_none() {
                    listener = TcpListener::bind(("127.0.0.1", port)).ok();
                }
                if let Some(listener) = &listener {
                    listener.set_nonblocking(true).unwrap();
                    if let Ok((stream, _)) = listener.accept() {
                        let (handler, requests) = (Arc::clone(&handler), Arc::clone(&requests));
                        thread::spawn(move || answer(stream, &*handler, &requests));
                        continue;
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
    }

    /// Nobody listens at the address any more.
    pub fn go_away(&self) {
        self.is_there.store(false, Ordering::SeqCst);
        wait_until("the server is away", || {
            TcpStream::connect(("127.0.0.1", self.port)).is_err()
        });
    }

    pub fn come_back(&self) {
        self.is_there.store(true, Ordering::SeqCst);
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self, method: &str, path_end: &str) -> usize {
        self.requests()
            .iter()
            .filter(|request| request.method == method && request.path.ends_with(path_end))
            .count()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
    }
}

fn answer(stream: TcpStream, handler: &Handler, requests: &Mutex<Vec<Request>>) {
    let _ = stream.set_nonblocking(false);
    let Some(request) = read(&stream) else { return };
    requests.lock().unwrap().push(request.clone());
    let reply = handler(&request);
    thread::sleep(reply.delay);
    if reply.is_lost {
        return;
    }

    let headers: String = reply
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let _ = write!(
        &stream,
        "HTTP/1.1 {} Test\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{}",
        reply.status,
        reply.body.len(),
        reply.body
    );
}

fn read(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let (method, path) = (words.next()?.to_owned(), words.next()?.to_owned());

    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        headers.push((name.to_owned(), value.to_owned()));
    }
    let mut request = Request {
        method,
        path,
        headers,
        body: Value::Null,
    };
    let length = request
        .header("content-length")
        .and_then(|length| length.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    request.body = serde_json::from_slice(&body).unwrap_or_default();

    Some(request)
}

/// A directory of its own for one test, removed afterwards.
pub struct Directory(PathBuf);

impl Directory {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "uppy-test-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();

        Self(path)
    }

    pub fn with(name: &str, text: &str) -> Self {
        let directory = Self::new();
        directory.write(name, text);

        directory
    }

    pub fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap_or_default()
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// uppy without anything from the environment of whoever runs the tests.
pub fn uppy(directory: &Directory, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_uppy"));
    command
        .args(arguments)
        .current_dir(directory.path())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::null());
    // Windows programs cannot open a socket without it.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    // Tests that run in the background of a script have Ctrl+C ignored, and uppy would keep it that way.
    #[cfg(unix)]
    // SAFETY: signal() may be called between fork and exec.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut command, || {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }

    command
}

pub fn uppy_at(server: &Server, directory: &Directory, arguments: &[&str]) -> Command {
    let mut command = uppy(directory, arguments);
    command.env("UPPYBASE_URL", server.url()).env("UPPYBASE_API_KEY", KEY);

    command
}

pub struct Ran {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    /// The key is in no output, whatever a test is about.
    pub fn of(output: &Output) -> Self {
        let ran = Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout.clone()).unwrap(),
            stderr: String::from_utf8(output.stderr.clone()).unwrap(),
        };
        ran.hides(KEY);

        ran
    }

    #[track_caller]
    pub fn hides(&self, secret: &str) {
        assert!(!self.stdout.contains(secret), "stdout holds a secret: {}", self.stdout);
        assert!(!self.stderr.contains(secret), "stderr holds a secret: {}", self.stderr);
    }

    #[track_caller]
    pub fn ends_with(&self, code: i32) -> &Self {
        assert_eq!(
            self.code,
            Some(code),
            "stdout: {}\nstderr: {}",
            self.stdout,
            self.stderr
        );
        self
    }

    #[track_caller]
    pub fn says(&self, text: &str) -> &Self {
        assert!(self.stderr.contains(text), "stderr lacks {text:?}: {}", self.stderr);
        self
    }

    #[track_caller]
    pub fn prints(&self, text: &str) -> &Self {
        assert!(self.stdout.contains(text), "stdout lacks {text:?}: {}", self.stdout);
        self
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap()
    }
}

pub fn run(command: &mut Command) -> Ran {
    Ran::of(&command.output().unwrap())
}

#[track_caller]
pub fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let began = Instant::now();

    while !is_so() {
        assert!(began.elapsed() < Duration::from_secs(20), "waited in vain until {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn planned(items: Value, changed: bool) -> Value {
    let count = |action: &str| {
        items
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["action"] == action)
            .count()
    };

    json!({
        "version": 1,
        "applied": false,
        "changed": changed,
        "fingerprint": "v1:abc",
        "summary": {
            "create": count("create"),
            "update": count("update"),
            "unchanged": 997,
            "prune": count("pause") + count("delete"),
            "orphaned": count("orphaned"),
        },
        "items": items,
        "warnings": [],
    })
}

pub const SHOP: &str = "\
version: 1
scope: production
monitors:
  - key: shop
    name: Shop
    probe:
      type: http
      url: https://shop.example.com
";
