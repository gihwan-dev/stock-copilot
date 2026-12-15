use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const RUNNING: u8 = 0;
const STOPPING: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeTossReply {
    pub status: u16,
    pub body: String,
    pub retry_after: Option<u32>,
}

impl FakeTossReply {
    #[must_use]
    pub fn ok(body: &serde_json::Value) -> Self {
        Self {
            status: 200,
            body: body.to_string(),
            retry_after: None,
        }
    }

    #[must_use]
    pub fn status(status: u16, body: &serde_json::Value) -> Self {
        Self {
            status,
            body: body.to_string(),
            retry_after: None,
        }
    }

    #[must_use]
    pub fn limited(seconds: u32) -> Self {
        Self {
            status: 429,
            body: serde_json::json!({"error": {"code": "rate-limit-exceeded"}}).to_string(),
            retry_after: Some(seconds),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeTossRequest {
    pub verb: String,
    pub target: String,
    pub authorization: Option<String>,
    pub account: Option<String>,
    pub body: String,
}

impl FakeTossRequest {
    #[must_use]
    pub fn path(&self) -> &str {
        self.target
            .split_once('?')
            .map_or(self.target.as_str(), |(path, _query)| path)
    }
}

#[derive(Debug)]
struct Route {
    verb: String,
    path: String,
    query: Option<String>,
    replies: Vec<FakeTossReply>,
    served: usize,
}

#[derive(Debug, Default)]
struct State {
    routes: Vec<Route>,
    requests: Vec<FakeTossRequest>,
}

impl State {
    fn handle(&mut self, request: FakeTossRequest) -> FakeTossReply {
        let path = String::from(request.path());
        let query = request
            .target
            .split_once('?')
            .map_or("", |(_path, query)| query)
            .to_owned();
        let verb = request.verb.clone();
        self.requests.push(request);
        let fits = |route: &Route| route.verb == verb && route.path == path;
        let chosen = self
            .routes
            .iter()
            .position(|route| {
                fits(route)
                    && route
                        .query
                        .as_ref()
                        .is_some_and(|part| query.contains(part.as_str()))
            })
            .or_else(|| {
                self.routes
                    .iter()
                    .position(|route| fits(route) && route.query.is_none())
            });
        chosen
            .and_then(|index| self.routes.get_mut(index))
            .and_then(|route| {
                let reply = route
                    .replies
                    .get(route.served)
                    .or_else(|| route.replies.last())
                    .cloned();
                route.served = route.served.saturating_add(1);
                reply
            })
            .unwrap_or_else(|| {
                FakeTossReply::status(404, &serde_json::json!({"error": {"code": "not-found"}}))
            })
    }
}

#[derive(Debug)]
pub struct FakeToss {
    port: u16,
    state: Arc<RwLock<State>>,
    stop: Arc<AtomicU8>,
    task: Option<JoinHandle<()>>,
}

fn locked(state: &RwLock<State>) -> RwLockWriteGuard<'_, State> {
    match state.write() {
        Ok(guard) => guard,
        Err(poisoned) => PoisonError::into_inner(poisoned),
    }
}

fn header_end(request: &[u8]) -> Option<usize> {
    String::from_utf8_lossy(request).find("\r\n\r\n")
}

fn content_length(head: &str) -> io::Result<usize> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("content-length"))
        .map_or(Ok(0), |(_, value)| {
            value
                .trim()
                .parse::<usize>()
                .map_err(|_error| io::Error::from(io::ErrorKind::InvalidData))
        })
}

fn read_raw(stream: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let mut request = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        request.extend_from_slice(buffer.get(..count).ok_or(io::ErrorKind::InvalidData)?);
        let Some(index) = header_end(&request) else {
            continue;
        };
        let head = String::from_utf8_lossy(request.get(..index).ok_or(io::ErrorKind::InvalidData)?)
            .into_owned();
        let length = content_length(&head)?;
        let start = index.saturating_add(4);
        let end = start.saturating_add(length);
        if request.len() >= end {
            let body = request
                .get(start..end)
                .ok_or(io::ErrorKind::InvalidData)?
                .to_vec();
            return Ok((head, body));
        }
    }
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| String::from(value.trim()))
}

fn parse(head: &str, body: &[u8]) -> io::Result<FakeTossRequest> {
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (Some(verb), Some(target)) = (first.next(), first.next()) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Ok(FakeTossRequest {
        verb: String::from(verb),
        target: String::from(target),
        authorization: header(head, "authorization"),
        account: header(head, "x-tossinvest-account"),
        body: String::from_utf8_lossy(body).into_owned(),
    })
}

fn write_reply(stream: &mut TcpStream, reply: &FakeTossReply) -> io::Result<()> {
    let retry = reply
        .retry_after
        .map_or_else(String::new, |seconds| format!("Retry-After: {seconds}\r\n"));
    let text = format!(
        "HTTP/1.1 {} Fake\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{retry}Connection: close\r\n\r\n{}",
        reply.status,
        reply.body.len(),
        reply.body
    );
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

fn serve_one(mut stream: TcpStream, state: &RwLock<State>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let (head, body) = read_raw(&mut stream)?;
    let request = parse(&head, &body)?;
    let reply = locked(state).handle(request);
    write_reply(&mut stream, &reply)
}

fn serve_until_stopped(listener: &TcpListener, state: &RwLock<State>, stop: &AtomicU8) {
    for incoming in listener.incoming() {
        if stop.load(Ordering::SeqCst) == STOPPING {
            return;
        }
        match incoming.and_then(|stream| serve_one(stream, state)) {
            Ok(()) | Err(_) => {}
        }
    }
}

impl FakeToss {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let state = Arc::new(RwLock::new(State::default()));
        let stop = Arc::new(AtomicU8::new(RUNNING));
        let shared = Arc::clone(&state);
        let flag = Arc::clone(&stop);
        let task = thread::spawn(move || serve_until_stopped(&listener, &shared, &flag));
        Ok(Self {
            port,
            state,
            stop,
            task: Some(task),
        })
    }

    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }

    pub fn route(&self, verb: &str, path: &str, query: Option<&str>, replies: Vec<FakeTossReply>) {
        let mut state = locked(&self.state);
        state.routes.retain(|route| {
            !(route.verb == verb && route.path == path && route.query.as_deref() == query)
        });
        state.routes.push(Route {
            verb: String::from(verb),
            path: String::from(path),
            query: query.map(String::from),
            replies,
            served: 0,
        });
    }

    #[must_use]
    pub fn requests(&self) -> Vec<FakeTossRequest> {
        locked(&self.state).requests.clone()
    }

    pub fn clear_requests(&self) {
        locked(&self.state).requests.clear();
    }
}

impl Drop for FakeToss {
    fn drop(&mut self) {
        self.stop.store(STOPPING, Ordering::SeqCst);
        match TcpStream::connect(("127.0.0.1", self.port)) {
            Ok(_) | Err(_) => {}
        }
        if let Some(task) = self.task.take() {
            match task.join() {
                Ok(()) | Err(_) => {}
            }
        }
    }
}
