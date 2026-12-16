use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;

pub use crate::fake_notion_state::{
    FakeCreateReply, FakeNotionFault, FakeNotionRequest, FakeNotionRow, FakeSelectSpacing,
    FakeTrash,
};
use crate::fake_notion_state::{FakeState, Reply};
use crate::fake_notion_views::FakeHolder;
pub use crate::fake_notion_views::FakeViewEcho;
use crate::fake_notion_views::FakeViewListing;
use crate::fake_notion_views::FakeWorkspace;
pub use crate::fake_notion_views::{FAKE_VIEWS_VERSION, FakeNotionView};

const RUNNING: u8 = 0;
const USER_CALLOUT_FIRST_TIME: &str = "2026-12-14T00:00:00.000Z";
const STOPPING: u8 = 1;

#[derive(Debug)]
pub struct FakeNotion {
    port: u16,
    state: Arc<RwLock<FakeState>>,
    stop: Arc<AtomicU8>,
    task: Option<JoinHandle<()>>,
}

fn locked(state: &RwLock<FakeState>) -> RwLockWriteGuard<'_, FakeState> {
    match state.write() {
        Ok(guard) => guard,
        Err(poisoned) => PoisonError::into_inner(poisoned),
    }
}

fn header_end(request: &[u8]) -> Option<usize> {
    String::from_utf8_lossy(request).find("\r\n\r\n")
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
        let length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
            .map_or(Ok(0), |(_, value)| {
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_error| io::Error::from(io::ErrorKind::InvalidData))
            })?;
        let start = index.saturating_add(4);
        if request.len() >= start.saturating_add(length) {
            let body = request
                .get(start..start.saturating_add(length))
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

fn parse_request(head: &str, body: &[u8]) -> io::Result<FakeNotionRequest> {
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (Some(method), Some(path)) = (first.next(), first.next()) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Ok(FakeNotionRequest {
        verb: String::from(method),
        path: String::from(path),
        authorization: header(head, "authorization"),
        notion_version: header(head, "notion-version"),
        body: String::from_utf8_lossy(body).into_owned(),
    })
}

fn write_reply(stream: &mut TcpStream, reply: &Reply) -> io::Result<()> {
    let body = reply.body.to_string();
    let retry = reply
        .retry_after
        .as_ref()
        .map_or_else(String::new, |seconds| format!("Retry-After: {seconds}\r\n"));
    let text = format!(
        "HTTP/1.1 {} Fake\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{retry}Connection: close\r\n\r\n{body}",
        reply.status,
        body.len()
    );
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

fn serve_one(mut stream: TcpStream, state: &RwLock<FakeState>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let (head, body) = read_raw(&mut stream)?;
    let request = parse_request(&head, &body)?;
    let reply = locked(state).handle(request);
    write_reply(&mut stream, &reply)
}

fn serve_until_stopped(listener: &TcpListener, state: &RwLock<FakeState>, stop: &AtomicU8) {
    for incoming in listener.incoming() {
        if stop.load(Ordering::SeqCst) == STOPPING {
            return;
        }
        match incoming.and_then(|stream| serve_one(stream, state)) {
            Ok(()) | Err(_) => {}
        }
    }
}

impl FakeNotion {
    pub fn start(token: &str, parents: &[&str]) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let state = Arc::new(RwLock::new(FakeState {
            token: String::from(token),
            parents: parents.iter().map(|parent| String::from(*parent)).collect(),
            databases: Vec::new(),
            rows: Vec::new(),
            requests: Vec::new(),
            faults: BTreeMap::new(),
            page_size: 2,
            create_reply: FakeCreateReply::Full,
            counter: 0,
            cursor_suffix: String::new(),
            query_lag: 0,
            hidden: BTreeMap::new(),
            select_spacing: FakeSelectSpacing::Exact,
            workspace: FakeWorkspace::default(),
        }));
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

    pub fn inject(&self, request_number: usize, fault: FakeNotionFault) {
        locked(&self.state).faults.insert(request_number, fault);
    }

    pub fn set_create_reply(&self, reply: FakeCreateReply) {
        locked(&self.state).create_reply = reply;
    }

    pub fn set_cursor_suffix(&self, suffix: &str) {
        locked(&self.state).cursor_suffix = String::from(suffix);
    }

    pub fn duplicate_row(&self, parent: &str, title: &str, key: &str) {
        let mut state = locked(&self.state);
        let source = state
            .databases
            .iter()
            .find(|database| database.parent == parent && database.title == title)
            .map(|database| database.source.clone());
        if let Some(found) = source {
            state.duplicate_row(&found, key);
        }
    }

    pub fn insert_row(&self, parent: &str, title: &str, properties: &Value) {
        let mut state = locked(&self.state);
        let source = state
            .databases
            .iter()
            .find(|database| database.parent == parent && database.title == title)
            .map(|database| database.source.clone());
        if let Some(found) = source {
            state.insert_row(&found, properties);
        }
    }

    #[must_use]
    pub fn databases(&self, parent: &str, title: &str) -> Vec<(String, FakeTrash)> {
        locked(&self.state)
            .databases
            .iter()
            .filter(|database| database.parent == parent && database.title == title)
            .map(|database| (database.id.clone(), database.trashed))
            .collect()
    }

    pub fn insert_database_row(&self, database_id: &str, properties: &Value) {
        let mut state = locked(&self.state);
        let source = state
            .databases
            .iter()
            .find(|database| database.id == database_id)
            .map(|database| database.source.clone());
        if let Some(found) = source {
            state.insert_row(&found, properties);
        }
    }

    pub fn set_query_lag(&self, queries: u32) {
        let mut state = locked(&self.state);
        state.query_lag = queries;
        for left in state.hidden.values_mut() {
            *left = (*left).min(queries);
        }
    }

    pub fn set_select_spacing(&self, spacing: FakeSelectSpacing) {
        locked(&self.state).select_spacing = spacing;
    }

    pub fn set_page_size(&self, size: usize) {
        locked(&self.state).page_size = size.max(1);
    }

    pub fn add_database_with_schema(&self, parent: &str, title: &str, schema: &Value) {
        locked(&self.state).add_database(parent, title, schema.clone());
    }

    pub fn add_database(&self, parent: &str, title: &str) {
        locked(&self.state).add_database(parent, title, Value::Null);
    }

    #[must_use]
    pub fn requests(&self) -> Vec<FakeNotionRequest> {
        locked(&self.state).requests.clone()
    }

    #[must_use]
    pub fn database_titles(&self, parent: &str) -> Vec<String> {
        locked(&self.state)
            .databases
            .iter()
            .filter(|database| database.parent == parent && database.trashed == FakeTrash::Active)
            .map(|database| database.title.clone())
            .collect()
    }

    #[must_use]
    pub fn database_schema(&self, parent: &str, title: &str) -> Option<Value> {
        locked(&self.state)
            .databases
            .iter()
            .find(|database| database.parent == parent && database.title == title)
            .map(|database| database.schema.clone())
    }

    #[must_use]
    pub fn rows(&self, parent: &str, title: &str) -> Vec<FakeNotionRow> {
        let state = locked(&self.state);
        let sources: Vec<String> = state
            .databases
            .iter()
            .filter(|database| database.parent == parent && database.title == title)
            .map(|database| database.source.clone())
            .collect();
        state
            .rows
            .iter()
            .filter(|(owner, _row)| sources.contains(owner))
            .map(|(_owner, row)| row.clone())
            .collect()
    }

    #[must_use]
    pub fn active_rows(&self, parent: &str, title: &str) -> Vec<FakeNotionRow> {
        self.rows(parent, title)
            .into_iter()
            .filter(|row| row.trashed == FakeTrash::Active)
            .collect()
    }

    #[must_use]
    pub fn pages(&self, parent: &str, title: &str) -> Vec<(String, FakeTrash)> {
        locked(&self.state)
            .workspace
            .pages
            .iter()
            .filter(|page| page.parent == parent && page.title == title)
            .map(|page| (page.id.clone(), page.trashed))
            .collect()
    }

    #[must_use]
    pub fn callouts(&self, page: &str) -> Vec<String> {
        self.callout_blocks(page)
            .into_iter()
            .map(|(_id, text)| text)
            .collect()
    }

    #[must_use]
    pub fn callout_blocks(&self, page: &str) -> Vec<(String, String)> {
        let state = locked(&self.state);
        let mut found: Vec<(String, String, String)> = state
            .workspace
            .blocks
            .iter()
            .filter(|block| block.page == page)
            .map(|block| {
                let text = block
                    .callout
                    .get("rich_text")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item.pointer("/text/content").and_then(Value::as_str))
                    .collect();
                (block.created_time.clone(), block.id.clone(), text)
            })
            .collect();
        found.sort_by(|left, right| left.0.cmp(&right.0));
        found
            .into_iter()
            .map(|(_time, id, text)| (id, text))
            .collect()
    }

    pub fn add_user_callout_first(&self, page: &str, text: &str) {
        self.add_user_callout(page, text, Some(USER_CALLOUT_FIRST_TIME));
    }

    pub fn add_user_callout_last(&self, page: &str, text: &str) {
        self.add_user_callout(page, text, None);
    }

    fn add_user_callout(&self, page: &str, text: &str, at: Option<&str>) {
        let mut state = locked(&self.state);
        let (id, now) = state.stamp_now();
        let callout =
            serde_json::json!({ "rich_text": [{ "type": "text", "text": { "content": text } }] });
        state.workspace.add_callout(
            page,
            &callout,
            crate::fake_notion_views::Stamp {
                id: &id,
                created_time: at.unwrap_or(now.as_str()),
            },
        );
    }

    pub fn delete_block(&self, block_id: &str) {
        locked(&self.state)
            .workspace
            .blocks
            .retain(|block| block.id != block_id);
    }

    #[must_use]
    pub fn add_child_page(&self, parent: &str, title: &str) -> String {
        let mut state = locked(&self.state);
        let (id, at) = state.stamp_now();
        let _reply = state.workspace.add_page(
            parent,
            title,
            crate::fake_notion_views::Stamp {
                id: &id,
                created_time: &at,
            },
        );
        id
    }

    pub fn nest_view_block(&self, view_id: &str, depth: usize) {
        let mut state = locked(&self.state);
        let Some(database) = state
            .workspace
            .view(view_id)
            .map(|view| view.database.clone())
        else {
            return;
        };
        let Some(page) = state
            .workspace
            .containers
            .iter()
            .find(|container| container.id == database)
            .map(|container| container.page.clone())
        else {
            return;
        };
        let mut above: Option<String> = None;
        for _level in 0..depth {
            let (id, created_time) = state.stamp_now();
            state.workspace.holders.push(FakeHolder {
                id: id.clone(),
                page: page.clone(),
                above: above.clone(),
                created_time,
            });
            above = Some(id);
        }
        if let Some(container) = state
            .workspace
            .containers
            .iter_mut()
            .find(|container| container.id == database)
        {
            container.holder = above;
        }
    }

    pub fn list_views_of_trashed_databases(&self) {
        locked(&self.state).workspace.listing = FakeViewListing::WithTrashed;
    }

    pub fn copy_view_in_place(&self, view_id: &str) {
        let mut state = locked(&self.state);
        let Some(original) = state.workspace.view(view_id).cloned() else {
            return;
        };
        let (id, created) = state.stamp_now();
        let _reply = state.workspace.add_view(FakeNotionView {
            id,
            created_time: created,
            ..original
        });
    }

    pub fn set_view_filter(&self, view_id: &str, filter: &Value) {
        self.change_view(view_id, |view| view.filter = filter.clone());
    }

    pub fn retype_view(&self, view_id: &str, kind: &str, configuration: &Value) {
        self.change_view(view_id, |view| {
            view.kind = String::from(kind);
            view.configuration = configuration.clone();
        });
    }

    fn change_view(&self, view_id: &str, change: impl FnOnce(&mut FakeNotionView)) {
        let mut state = locked(&self.state);
        if let Some(stored) = state
            .workspace
            .views
            .iter_mut()
            .find(|stored| stored.view.id == view_id)
        {
            change(&mut stored.view);
        }
    }

    pub fn add_nameless_view(&self, view_id: &str) {
        let mut state = locked(&self.state);
        let Some(original) = state.workspace.view(view_id).cloned() else {
            return;
        };
        let (id, created) = state.stamp_now();
        let _reply = state.workspace.add_view(FakeNotionView {
            id,
            name: String::new(),
            kind: String::from("table"),
            configuration: serde_json::json!({ "type": "table" }),
            filter: Value::Null,
            sorts: serde_json::json!([]),
            created_time: created,
            ..original
        });
    }

    #[must_use]
    pub fn page_views(&self, page: &str) -> Vec<FakeNotionView> {
        let state = locked(&self.state);
        let containers: Vec<String> = state
            .workspace
            .containers
            .iter()
            .filter(|container| container.page == page && container.trashed == FakeTrash::Active)
            .map(|container| container.id.clone())
            .collect();
        state
            .workspace
            .live_views(&std::collections::BTreeSet::new())
            .into_iter()
            .filter(|view| containers.contains(&view.database))
            .cloned()
            .collect()
    }

    pub fn trash_view_block(&self, view_id: &str) {
        let mut state = locked(&self.state);
        let container = state
            .workspace
            .view(view_id)
            .map(|view| view.database.clone());
        if let Some(found) = container {
            let _trashed = state.workspace.trash_container(&found);
        }
    }

    pub fn copy_view_block(&self, view_id: &str) {
        let page = {
            let state = locked(&self.state);
            state.workspace.view(view_id).and_then(|view| {
                state
                    .workspace
                    .containers
                    .iter()
                    .find(|container| container.id == view.database)
                    .map(|container| container.page.clone())
            })
        };
        if let Some(found) = page {
            self.copy_view_block_onto(view_id, &found);
        }
    }

    pub fn copy_view_block_onto(&self, view_id: &str, page: &str) {
        let mut state = locked(&self.state);
        let Some(original) = state.workspace.view(view_id).cloned() else {
            return;
        };
        let Some(container) = state
            .workspace
            .containers
            .iter()
            .find(|container| container.id == original.database)
            .cloned()
        else {
            return;
        };
        let (container_id, at) = state.stamp_now();
        state.workspace.add_container(
            page,
            (&container.source, &container.title),
            crate::fake_notion_views::Stamp {
                id: &container_id,
                created_time: &at,
            },
        );
        let (id, created) = state.stamp_now();
        let _reply = state.workspace.add_view(FakeNotionView {
            id,
            database: container_id,
            created_time: created,
            ..original
        });
    }

    pub fn set_view_configuration(&self, view_id: &str, configuration: &Value) {
        let mut state = locked(&self.state);
        if let Some(stored) = state
            .workspace
            .views
            .iter_mut()
            .find(|stored| stored.view.id == view_id)
        {
            stored.view.configuration = configuration.clone();
        }
    }

    pub fn refuse_views(&self, status: Option<u16>) {
        locked(&self.state).workspace.refusal = status;
    }

    pub fn echo_views(&self, echo: FakeViewEcho) {
        locked(&self.state).workspace.echo = echo;
    }

    #[must_use]
    pub fn view_json(&self, view_id: &str) -> Option<Value> {
        locked(&self.state).echoed(view_id)
    }
}

impl Drop for FakeNotion {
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
