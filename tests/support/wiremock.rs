#![allow(
    dead_code,
    missing_docs,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[allow(clippy::expect_used)]
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build test runtime")
        .block_on(future)
}

#[derive(Clone, Debug)]
pub struct HeaderValue(String);

impl HeaderValue {
    #[allow(clippy::unnecessary_wraps)]
    pub fn to_str(&self) -> Result<&str, std::str::Utf8Error> {
        Ok(&self.0)
    }
}

#[derive(Clone, Debug)]
pub struct Url(String);

impl Url {
    pub fn query_pairs(&self) -> std::vec::IntoIter<(String, String)> {
        self.0
            .split_once('?')
            .map(|(_, query)| {
                query
                    .split('&')
                    .filter(|pair| !pair.is_empty())
                    .map(|pair| {
                        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                        (decode(key), decode(value))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .into_iter()
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub url: Url,
    pub headers: HashMap<String, HeaderValue>,
    pub body: Vec<u8>,
}

pub trait Respond: Send + Sync {
    fn respond(&self, request: &Request) -> ResponseTemplate;
}

impl Respond for ResponseTemplate {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        self.clone()
    }
}

impl<F> Respond for F
where
    F: Fn(&Request) -> ResponseTemplate + Send + Sync,
{
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self(request)
    }
}

#[derive(Clone, Debug)]
pub struct ResponseTemplate {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl ResponseTemplate {
    pub fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
    pub fn insert_header(mut self, key: impl AsRef<str>, value: impl AsRef<str>) -> Self {
        self.headers
            .push((key.as_ref().to_owned(), value.as_ref().to_owned()));
        self
    }
    pub fn set_body_string(mut self, body: impl AsRef<str>) -> Self {
        self.body = body.as_ref().as_bytes().to_vec();
        self
    }
    pub fn set_body_bytes(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }
    pub fn set_body_json(mut self, body: impl std::fmt::Display) -> Self {
        self.headers
            .push(("content-type".to_owned(), "application/json".to_owned()));
        self.body = body.to_string().into_bytes();
        self
    }
}

type Matcher = Arc<dyn Fn(&Request) -> bool + Send + Sync>;

struct MountedMock {
    matchers: Vec<Matcher>,
    responder: Arc<dyn Respond>,
    expected: Option<usize>,
    max_calls: Option<usize>,
    priority: i32,
    calls: AtomicUsize,
}

#[derive(Default)]
struct State {
    mocks: Mutex<Vec<Arc<MountedMock>>>,
    requests: Mutex<Vec<Request>>,
}

pub struct MockServer {
    addr: std::net::SocketAddr,
    state: Arc<State>,
    stop: Arc<AtomicBool>,
    listener_thread: Option<std::thread::JoinHandle<()>>,
}

impl MockServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        listener
            .set_nonblocking(true)
            .expect("set nonblocking listener");
        let addr = listener.local_addr().expect("mock server address");
        let state = Arc::new(State::default());
        let worker_state = Arc::clone(&state);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let listener_thread = std::thread::spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = Arc::clone(&worker_state);
                        std::thread::spawn(move || handle(stream, &state));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            state,
            stop,
            listener_thread: Some(listener_thread),
        }
    }

    pub fn uri(&self) -> String {
        format!("http://{}", self.addr)
    }

    #[allow(clippy::unnecessary_wraps)]
    pub fn received_requests(&self) -> Result<Vec<Request>, std::convert::Infallible> {
        Ok(self
            .state
            .requests
            .lock()
            .expect("request log lock")
            .clone())
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(thread) = self.listener_thread.take() {
            let _ = thread.join();
        }
        for mock in self.state.mocks.lock().expect("mock list lock").iter() {
            if let Some(expected) = mock.expected {
                assert_eq!(
                    mock.calls.load(Ordering::Acquire),
                    expected,
                    "mock call count"
                );
            }
        }
    }
}

pub struct Mock;
pub struct MockBuilder {
    matchers: Vec<Matcher>,
    responder: Option<Arc<dyn Respond>>,
    expected: Option<usize>,
    max_calls: Option<usize>,
    priority: i32,
}

impl Mock {
    pub fn given(matcher: matchers::Matcher) -> MockBuilder {
        MockBuilder {
            matchers: vec![matcher],
            responder: None,
            expected: None,
            max_calls: None,
            priority: 0,
        }
    }
}

impl MockBuilder {
    pub fn and(mut self, matcher: matchers::Matcher) -> Self {
        self.matchers.push(matcher);
        self
    }
    pub fn respond_with(mut self, responder: impl Respond + 'static) -> Self {
        self.responder = Some(Arc::new(responder));
        self
    }
    pub fn expect(mut self, count: usize) -> Self {
        self.expected = Some(count);
        self
    }
    pub fn up_to_n_times(mut self, count: usize) -> Self {
        self.max_calls = Some(count);
        self
    }
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }
    pub fn named(self, _: &str) -> Self {
        self
    }
    pub fn mount(self, server: &MockServer) {
        server
            .state
            .mocks
            .lock()
            .expect("mock list lock")
            .push(Arc::new(MountedMock {
                matchers: self.matchers,
                responder: self.responder.expect("mock responder"),
                expected: self.expected,
                max_calls: self.max_calls,
                priority: self.priority,
                calls: AtomicUsize::new(0),
            }));
    }
}

fn handle(mut stream: TcpStream, state: &State) {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 2048];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
        }
    }
    let header_end = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap()
        + 4;
    let head = String::from_utf8_lossy(&bytes[..header_end]);
    let mut lines = head.split("\r\n");
    let mut start = lines.next().unwrap_or_default().split_whitespace();
    let method = start.next().unwrap_or_default().to_owned();
    let target = start.next().unwrap_or_default().to_owned();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| {
            (
                key.trim().to_ascii_lowercase(),
                HeaderValue(value.trim().to_owned()),
            )
        })
        .collect::<HashMap<_, _>>();
    let length = headers
        .get("content-length")
        .and_then(|value| value.0.parse::<usize>().ok())
        .unwrap_or(0);
    while bytes.len() < header_end + length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
        }
    }
    let request = Request {
        method,
        url: Url(target),
        headers,
        body: bytes[header_end..bytes.len().min(header_end + length)].to_vec(),
    };
    state
        .requests
        .lock()
        .expect("request log lock")
        .push(request.clone());
    let selected = state
        .mocks
        .lock()
        .expect("mock list lock")
        .iter()
        .filter(|mock| {
            mock.max_calls
                .map_or(true, |limit| mock.calls.load(Ordering::Acquire) < limit)
                && mock.matchers.iter().all(|matcher| matcher(&request))
        })
        .min_by_key(|mock| mock.priority)
        .cloned();
    let response = selected.map_or_else(
        || ResponseTemplate::new(404),
        |mock| {
            mock.calls.fetch_add(1, Ordering::AcqRel);
            mock.responder.respond(&request)
        },
    );
    let mut out = format!(
        "HTTP/1.1 {} Test Response\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        response.body.len()
    );
    for (key, value) in &response.headers {
        let _ = write!(out, "{key}: {value}\r\n");
    }
    out.push_str("\r\n");
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                    if let Ok(value) = u8::from_str_radix(hex, 16) {
                        out.push(value);
                        i += 2;
                    } else {
                        out.push(bytes[i]);
                    }
                } else {
                    out.push(bytes[i]);
                }
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub mod matchers {
    use std::sync::Arc;
    pub type Matcher = super::Matcher;
    pub fn method(expected: impl AsRef<str>) -> Matcher {
        let expected = expected.as_ref().to_owned();
        Arc::new(move |r| r.method == expected)
    }
    pub fn path(expected: impl AsRef<str>) -> Matcher {
        let expected = expected.as_ref().to_owned();
        Arc::new(move |r| r.url.0.split('?').next().unwrap_or("") == expected)
    }
    pub fn header(name: impl AsRef<str>, expected: impl AsRef<str>) -> Matcher {
        let name = name.as_ref().to_ascii_lowercase();
        let expected = expected.as_ref().to_owned();
        Arc::new(move |r| r.headers.get(&name).is_some_and(|v| v.0 == expected))
    }
    pub fn header_regex(name: impl AsRef<str>, pattern: impl AsRef<str>) -> Matcher {
        let name = name.as_ref().to_ascii_lowercase();
        let pattern = pattern.as_ref().to_owned();
        Arc::new(move |r| {
            r.headers
                .get(&name)
                .is_some_and(|v| regex_match(&pattern, &v.0))
        })
    }
    pub fn query_param(name: impl AsRef<str>, expected: impl AsRef<str>) -> Matcher {
        let name = name.as_ref().to_owned();
        let expected = expected.as_ref().to_owned();
        Arc::new(move |r| r.url.query_pairs().any(|(k, v)| k == name && v == expected))
    }
    pub fn body_string_contains(expected: impl AsRef<str>) -> Matcher {
        let expected = expected.as_ref().as_bytes().to_vec();
        Arc::new(move |r| r.body.windows(expected.len()).any(|w| w == expected))
    }
    pub fn body_json(expected: impl std::fmt::Display + Send + Sync + 'static) -> Matcher {
        let expected = compact(&expected.to_string());
        Arc::new(move |r| compact(&String::from_utf8_lossy(&r.body)) == expected)
    }
    fn regex_match(pattern: &str, value: &str) -> bool {
        if let Some((prefix, suffix)) = pattern.split_once("[0-9.]+") {
            let prefix = prefix
                .trim_start_matches('^')
                .replace("\\.", ".")
                .replace("\\(", "(")
                .replace("\\)", ")");
            let suffix = suffix
                .trim_end_matches('$')
                .replace("\\.", ".")
                .replace("\\(", "(")
                .replace("\\)", ")");
            return value
                .strip_prefix(&prefix)
                .and_then(|tail| tail.strip_suffix(&suffix))
                .is_some_and(|middle| {
                    !middle.is_empty() && middle.chars().all(|c| c.is_ascii_digit() || c == '.')
                });
        }
        let clean = pattern
            .trim_start_matches('^')
            .trim_end_matches('$')
            .replace("\\.", ".")
            .replace("\\(", "(")
            .replace("\\)", ")");
        value.contains(&clean)
    }
    fn compact(value: &str) -> String {
        let mut out = String::new();
        let mut string = false;
        let mut escaped = false;
        for c in value.chars() {
            if string {
                out.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    string = false;
                }
            } else if c == '"' {
                string = true;
                out.push(c);
            } else if !c.is_whitespace() {
                out.push(c);
            }
        }
        out
    }
}
