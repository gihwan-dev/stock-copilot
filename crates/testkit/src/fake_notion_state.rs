use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeNotionRequest {
    pub verb: String,
    pub path: String,
    pub authorization: Option<String>,
    pub notion_version: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeNotionFault {
    Status(u16),
    RateLimited(Option<u64>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeNotionRow {
    pub id: String,
    pub key: String,
    pub properties: Value,
    pub trashed: FakeTrash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeTrash {
    Active,
    Trashed,
}

#[derive(Debug, Clone)]
pub(crate) struct FakeDatabase {
    pub(crate) id: String,
    pub(crate) parent: String,
    pub(crate) title: String,
    pub(crate) source: String,
    pub(crate) schema: Value,
}

#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) body: Value,
    pub(crate) retry_after: Option<u64>,
}

impl Reply {
    fn ok(body: Value) -> Self {
        Self {
            status: 200,
            body,
            retry_after: None,
        }
    }

    fn error(status: u16, code: &str) -> Self {
        Self {
            status,
            body: json!({ "object": "error", "status": status, "code": code, "message": code }),
            retry_after: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeCreateReply {
    Full,
    Partial,
}

#[derive(Debug)]
pub(crate) struct FakeState {
    pub(crate) token: String,
    pub(crate) parents: Vec<String>,
    pub(crate) databases: Vec<FakeDatabase>,
    pub(crate) rows: Vec<(String, FakeNotionRow)>,
    pub(crate) requests: Vec<FakeNotionRequest>,
    pub(crate) faults: BTreeMap<usize, FakeNotionFault>,
    pub(crate) page_size: usize,
    pub(crate) create_reply: FakeCreateReply,
    pub(crate) counter: u64,
}

fn query_value(path: &str, name: &str) -> Option<String> {
    let (_route, query) = path.split_once('?')?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _value)| *key == name)
        .map(|(_key, value)| String::from(value))
}

fn cursor_index(cursor: Option<&str>) -> usize {
    cursor
        .and_then(|text| text.strip_prefix('c'))
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(0)
}

fn page_of(items: Vec<Value>, start: usize, size: usize) -> Value {
    let end = start.saturating_add(size);
    let more = items.len() > end;
    let results: Vec<Value> = items.into_iter().skip(start).take(size).collect();
    json!({
        "object": "list",
        "results": results,
        "has_more": more,
        "next_cursor": if more { Value::String(format!("c{end}")) } else { Value::Null },
    })
}

fn add_plain_text(item: &mut Value) {
    let text = item
        .pointer("/text/content")
        .cloned()
        .unwrap_or(Value::Null);
    if let Some(entry) = item.as_object_mut() {
        entry.insert(String::from("plain_text"), text);
    }
}

fn with_plain_text(properties: &Value) -> Value {
    let Some(object) = properties.as_object() else {
        return properties.clone();
    };
    let mut normalized = Map::new();
    for (name, value) in object {
        let mut copy = value.clone();
        for field in ["title", "rich_text"] {
            if let Some(items) = copy.get_mut(field).and_then(Value::as_array_mut) {
                items.iter_mut().for_each(add_plain_text);
            }
        }
        normalized.insert(name.clone(), copy);
    }
    Value::Object(normalized)
}

fn row_key(properties: &Value) -> String {
    properties
        .as_object()
        .into_iter()
        .flat_map(|object| object.values())
        .filter_map(|value| value.get("title").and_then(Value::as_array))
        .flatten()
        .filter_map(|item| item.pointer("/text/content").and_then(Value::as_str))
        .collect()
}

impl FakeState {
    fn next_id(&mut self) -> String {
        self.counter = self.counter.saturating_add(1);
        format!("{:08x}-0000-4000-8000-{:012x}", self.counter, self.counter)
    }

    pub(crate) fn database_json(database: &FakeDatabase) -> Value {
        json!({
            "object": "database",
            "id": database.id,
            "title": [{ "type": "text", "text": { "content": database.title }, "plain_text": database.title }],
            "parent": { "type": "page_id", "page_id": database.parent },
            "in_trash": false,
            "data_sources": [{ "id": database.source, "name": database.title }],
        })
    }

    pub(crate) fn add_database(
        &mut self,
        parent: &str,
        title: &str,
        schema: Value,
    ) -> FakeDatabase {
        let database = FakeDatabase {
            id: self.next_id(),
            parent: String::from(parent),
            title: String::from(title),
            source: self.next_id(),
            schema,
        };
        self.databases.push(database.clone());
        database
    }

    fn children(&self, page: &str, path: &str) -> Reply {
        if !self.parents.iter().any(|parent| parent == page) {
            return Reply::error(404, "object_not_found");
        }
        let blocks: Vec<Value> = self
            .databases
            .iter()
            .filter(|database| database.parent == page)
            .map(|database| {
                json!({
                    "object": "block",
                    "id": database.id,
                    "type": "child_database",
                    "child_database": { "title": database.title },
                })
            })
            .collect();
        let start = cursor_index(query_value(path, "start_cursor").as_deref());
        Reply::ok(page_of(blocks, start, self.page_size))
    }

    fn database(&self, id: &str) -> Reply {
        self.databases
            .iter()
            .find(|database| database.id == id)
            .map_or_else(
                || Reply::error(404, "object_not_found"),
                |database| Reply::ok(Self::database_json(database)),
            )
    }

    fn create_database(&mut self, body: &Value) -> Reply {
        let Some(parent) = body.pointer("/parent/page_id").and_then(Value::as_str) else {
            return Reply::error(400, "validation_error");
        };
        if !self.parents.iter().any(|known| known == parent) {
            return Reply::error(404, "object_not_found");
        }
        let title: String = body
            .pointer("/title/0/text/content")
            .and_then(Value::as_str)
            .map_or_else(String::new, String::from);
        let schema = body
            .pointer("/initial_data_source/properties")
            .cloned()
            .unwrap_or(Value::Null);
        let database = self.add_database(parent, &title, schema);
        match self.create_reply {
            FakeCreateReply::Full => Reply::ok(Self::database_json(&database)),
            FakeCreateReply::Partial => {
                Reply::ok(json!({ "object": "database", "id": database.id }))
            }
        }
    }

    fn page_json(row: &FakeNotionRow) -> Value {
        json!({
            "object": "page",
            "id": row.id,
            "in_trash": row.trashed == FakeTrash::Trashed,
            "properties": row.properties,
        })
    }

    fn query(&self, source: &str, body: &Value) -> Reply {
        if !self
            .databases
            .iter()
            .any(|database| database.source == source)
        {
            return Reply::error(404, "object_not_found");
        }
        let pages: Vec<Value> = self
            .rows
            .iter()
            .filter(|(owner, row)| owner == source && row.trashed == FakeTrash::Active)
            .map(|(_owner, row)| Self::page_json(row))
            .collect();
        let start = cursor_index(body.get("start_cursor").and_then(Value::as_str));
        Reply::ok(page_of(pages, start, self.page_size))
    }

    fn create_page(&mut self, body: &Value) -> Reply {
        let Some(source) = body
            .pointer("/parent/data_source_id")
            .and_then(Value::as_str)
            .map(String::from)
        else {
            return Reply::error(400, "validation_error");
        };
        if !self
            .databases
            .iter()
            .any(|database| database.source == source)
        {
            return Reply::error(404, "object_not_found");
        }
        let properties = with_plain_text(body.get("properties").unwrap_or(&Value::Null));
        let row = FakeNotionRow {
            id: self.next_id(),
            key: row_key(&properties),
            properties,
            trashed: FakeTrash::Active,
        };
        let reply = Self::page_json(&row);
        self.rows.push((source, row));
        Reply::ok(reply)
    }

    fn patch_page(&mut self, id: &str, body: &Value) -> Reply {
        let Some((_owner, row)) = self.rows.iter_mut().find(|(_owner, row)| row.id == id) else {
            return Reply::error(404, "object_not_found");
        };
        if body.get("in_trash").and_then(Value::as_bool) == Some(true) {
            row.trashed = FakeTrash::Trashed;
        }
        if let (Some(target), Some(changes)) = (
            row.properties.as_object_mut(),
            body.get("properties")
                .map(with_plain_text)
                .as_ref()
                .and_then(Value::as_object),
        ) {
            for (name, value) in changes {
                target.insert(name.clone(), value.clone());
            }
        }
        Reply::ok(Self::page_json(row))
    }

    fn fault_reply(&self) -> Option<Reply> {
        match self.faults.get(&self.requests.len())? {
            FakeNotionFault::Status(status) => Some(Reply::error(*status, "injected")),
            FakeNotionFault::RateLimited(seconds) => Some(Reply {
                status: 429,
                body: json!({ "object": "error", "status": 429, "code": "rate_limited" }),
                retry_after: *seconds,
            }),
        }
    }

    pub(crate) fn handle(&mut self, request: FakeNotionRequest) -> Reply {
        let expected = format!("Bearer {}", self.token);
        let authorized = request.authorization.as_deref() == Some(expected.as_str());
        let versioned = request.notion_version.is_some();
        let method = request.verb.clone();
        let path = request.path.clone();
        let body: Value = match serde_json::from_str(&request.body) {
            Ok(value) => value,
            Err(_error) => Value::Null,
        };
        self.requests.push(request);
        if let Some(reply) = self.fault_reply() {
            return reply;
        }
        if !authorized {
            return Reply::error(401, "unauthorized");
        }
        if !versioned {
            return Reply::error(400, "missing_version");
        }
        let route = path
            .split_once('?')
            .map_or(path.as_str(), |(route, _query)| route);
        let parts: Vec<&str> = route.trim_start_matches('/').split('/').collect();
        match (method.as_str(), parts.as_slice()) {
            ("GET", ["v1", "blocks", page, "children"]) => self.children(page, &path),
            ("GET", ["v1", "databases", id]) => self.database(id),
            ("POST", ["v1", "databases"]) => self.create_database(&body),
            ("POST", ["v1", "data_sources", source, "query"]) => self.query(source, &body),
            ("POST", ["v1", "pages"]) => self.create_page(&body),
            ("PATCH", ["v1", "pages", id]) => self.patch_page(id, &body),
            _ => Reply::error(400, "invalid_request_url"),
        }
    }
}
