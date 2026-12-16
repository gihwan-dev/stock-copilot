use std::collections::BTreeMap;

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::fake_notion_views::echoed_view;
use crate::fake_notion_views::{
    Answer, FAKE_VIEWS_VERSION, FakeNotionView, FakeWorkspace, Stamp, unknown_ids,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeNotionRequest {
    pub verb: String,
    pub path: String,
    pub authorization: Option<String>,
    pub notion_version: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeNotionFault {
    Status(u16),
    RateLimited(Option<u64>),
    RetryAfterText(&'static str),
    AfterApply(u16),
    Body(Value),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeNotionRow {
    pub id: String,
    pub key: String,
    pub created_time: String,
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
    pub(crate) created_time: String,
    pub(crate) trashed: FakeTrash,
}

#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) body: Value,
    pub(crate) retry_after: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeSelectSpacing {
    Exact,
    Squashed,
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
    pub(crate) cursor_suffix: String,
    pub(crate) query_lag: u32,
    pub(crate) hidden: BTreeMap<String, u32>,
    pub(crate) select_spacing: FakeSelectSpacing,
    pub(crate) workspace: FakeWorkspace,
}

fn hex_value(byte: u8) -> Option<u8> {
    let digit = char::from(byte).to_digit(16)?;
    u8::try_from(digit).ok()
}

fn form_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::new();
    let mut index = 0;
    while let Some(byte) = bytes.get(index).copied() {
        let escaped = (byte == b'%')
            .then(|| {
                let high = hex_value(*bytes.get(index.saturating_add(1))?)?;
                let low = hex_value(*bytes.get(index.saturating_add(2))?)?;
                Some(high.saturating_mul(16).saturating_add(low))
            })
            .flatten();
        match (byte, escaped) {
            (_, Some(value)) => {
                decoded.push(value);
                index = index.saturating_add(3);
            }
            (b'+', None) => {
                decoded.push(b' ');
                index = index.saturating_add(1);
            }
            (other, None) => {
                decoded.push(other);
                index = index.saturating_add(1);
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn query_value(path: &str, name: &str) -> Option<String> {
    let (_route, query) = path.split_once('?')?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _value)| *key == name)
        .map(|(_key, value)| form_decoded(value))
}

fn created_time(counter: u64) -> String {
    let hours = counter
        .checked_div(3600)
        .unwrap_or(0)
        .checked_rem(24)
        .unwrap_or(0);
    let minutes = counter
        .checked_div(60)
        .unwrap_or(0)
        .checked_rem(60)
        .unwrap_or(0);
    let seconds = counter.checked_rem(60).unwrap_or(0);
    format!("2026-12-15T{hours:02}:{minutes:02}:{seconds:02}.000Z")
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

fn squashed_selects(properties: &mut Value) {
    let Some(object) = properties.as_object_mut() else {
        return;
    };
    for value in object.values_mut() {
        if let Some(name) = value.pointer_mut("/select/name") {
            let squashed = name
                .as_str()
                .map(|text| text.split_whitespace().collect::<Vec<&str>>().join(" "));
            if let Some(text) = squashed {
                *name = Value::String(text);
            }
        }
    }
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

    fn cursor_index(&self, cursor: Option<&str>) -> usize {
        cursor
            .and_then(|text| text.strip_prefix('c'))
            .and_then(|rest| rest.strip_suffix(self.cursor_suffix.as_str()))
            .and_then(|digits| digits.parse().ok())
            .unwrap_or(0)
    }

    fn page_of(&self, items: Vec<Value>, start: usize) -> Value {
        let end = start.saturating_add(self.page_size);
        let more = items.len() > end;
        let results: Vec<Value> = items.into_iter().skip(start).take(self.page_size).collect();
        let cursor = if more {
            Value::String(format!("c{end}{}", self.cursor_suffix))
        } else {
            Value::Null
        };
        json!({
            "object": "list",
            "results": results,
            "has_more": more,
            "next_cursor": cursor,
        })
    }

    pub(crate) fn database_json(database: &FakeDatabase) -> Value {
        json!({
            "object": "database",
            "id": database.id,
            "title": [{ "type": "text", "text": { "content": database.title }, "plain_text": database.title }],
            "parent": { "type": "page_id", "page_id": database.parent },
            "in_trash": database.trashed == FakeTrash::Trashed,
            "data_sources": [{ "id": database.source, "name": database.title }],
        })
    }

    pub(crate) fn add_database(
        &mut self,
        parent: &str,
        title: &str,
        schema: Value,
    ) -> FakeDatabase {
        let id = self.next_id();
        let database = FakeDatabase {
            id,
            parent: String::from(parent),
            title: String::from(title),
            source: self.next_id(),
            schema,
            created_time: created_time(self.counter),
            trashed: FakeTrash::Active,
        };
        self.databases.push(database.clone());
        let view_id = self.next_id();
        let stamp = created_time(self.counter);
        self.workspace.add_view(FakeNotionView {
            id: view_id,
            database: database.id.clone(),
            data_source: database.source.clone(),
            name: String::from("표"),
            kind: String::from("table"),
            configuration: json!({ "type": "table" }),
            filter: Value::Null,
            sorts: json!([]),
            created_time: stamp,
        });
        database
    }

    fn children(&self, page: &str, path: &str) -> Reply {
        let start = self.cursor_index(query_value(path, "start_cursor").as_deref());
        if self.workspace.page(page).is_some() {
            return Reply::ok(self.page_of(self.workspace.page_children(page), start));
        }
        if !self.parents.iter().any(|parent| parent == page) {
            return Reply::error(404, "object_not_found");
        }
        let mut blocks: Vec<Value> = self
            .databases
            .iter()
            .filter(|database| database.parent == page && database.trashed == FakeTrash::Active)
            .map(|database| {
                json!({
                    "object": "block",
                    "id": database.id,
                    "created_time": database.created_time,
                    "type": "child_database",
                    "child_database": { "title": database.title },
                })
            })
            .collect();
        blocks.extend(self.workspace.child_pages(page));
        Reply::ok(self.page_of(blocks, start))
    }

    fn database(&self, id: &str) -> Reply {
        if let Some(container) = self.workspace.container(id) {
            return Reply::ok(container);
        }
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
            "created_time": row.created_time,
            "in_trash": row.trashed == FakeTrash::Trashed,
            "properties": row.properties,
        })
    }

    fn stored(&self, properties: &Value) -> Value {
        let mut stored = with_plain_text(properties);
        if self.select_spacing == FakeSelectSpacing::Squashed {
            squashed_selects(&mut stored);
        }
        stored
    }

    fn query(&mut self, source: &str, body: &Value) -> Reply {
        if !self
            .databases
            .iter()
            .any(|database| database.source == source)
        {
            return Reply::error(404, "object_not_found");
        }
        let wanted = body.pointer("/filter/title/equals").and_then(Value::as_str);
        let pages: Vec<Value> = self
            .rows
            .iter()
            .filter(|(owner, row)| owner == source && row.trashed == FakeTrash::Active)
            .filter(|(_owner, row)| wanted.is_none_or(|key| row.key == key))
            .filter(|(_owner, row)| self.hidden.get(&row.id).is_none_or(|left| *left == 0))
            .map(|(_owner, row)| Self::page_json(row))
            .collect();
        for (_owner, row) in self.rows.iter().filter(|(owner, _row)| owner == source) {
            if let Some(left) = self.hidden.get_mut(&row.id) {
                *left = left.saturating_sub(1);
            }
        }
        let start = self.cursor_index(body.get("start_cursor").and_then(Value::as_str));
        Reply::ok(self.page_of(pages, start))
    }

    pub(crate) fn echoed(&self, id: &str) -> Option<Value> {
        let view = self.workspace.view(id)?;
        let ids = self.property_names(&view.data_source);
        Some(echoed_view(view, self.workspace.echo, &ids))
    }

    fn property_names(&self, source: &str) -> BTreeMap<String, String> {
        self.databases
            .iter()
            .filter(|database| database.source == source)
            .flat_map(|database| database.schema.as_object().into_iter().flatten())
            .map(|(name, config)| (name.clone(), Self::property_id(name, config)))
            .collect()
    }

    fn property_id(name: &str, config: &Value) -> String {
        config
            .get("id")
            .and_then(Value::as_str)
            .map_or_else(|| format!("id-{name}"), String::from)
    }

    fn property_kind(config: &Value) -> String {
        config
            .as_object()
            .and_then(|fields| fields.keys().find(|key| key.as_str() != "id"))
            .map_or_else(String::new, Clone::clone)
    }

    fn data_source_json(database: &FakeDatabase) -> Value {
        let properties: Map<String, Value> = database
            .schema
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, config)| {
                (
                    name.clone(),
                    json!({
                        "id": Self::property_id(name, config),
                        "name": name,
                        "type": Self::property_kind(config),
                    }),
                )
            })
            .collect();
        json!({
            "object": "data_source",
            "id": database.source,
            "properties": properties,
        })
    }

    fn data_source(&self, source: &str) -> Reply {
        self.databases
            .iter()
            .find(|database| database.source == source)
            .map_or_else(
                || Reply::error(404, "object_not_found"),
                |database| Reply::ok(Self::data_source_json(database)),
            )
    }

    fn add_column(next: &mut Map<String, Value>, name: &str, change: &Value) -> Option<()> {
        if let Some(existing) = next.get(name) {
            return (Self::property_kind(existing) == Self::property_kind(change)).then_some(());
        }
        let _added = next.insert(String::from(name), change.clone());
        Some(())
    }

    fn value_kind(value: &Value) -> String {
        value
            .as_object()
            .and_then(|fields| {
                fields
                    .keys()
                    .find(|key| key.as_str() != "id" && key.as_str() != "type")
            })
            .map_or_else(String::new, Clone::clone)
    }

    fn renamed_schema(
        schema: &Value,
        changes: &Map<String, Value>,
    ) -> Option<(Value, Vec<(String, String)>)> {
        let mut next = schema.as_object().cloned()?;
        let mut moves = Vec::new();
        for (target, change) in changes {
            let Some(new_name) = change.get("name").and_then(Value::as_str) else {
                Self::add_column(&mut next, target, change)?;
                continue;
            };
            let old_name = next
                .iter()
                .find(|(name, config)| {
                    Self::property_id(name, config) == *target || *name == target
                })
                .map(|(name, _config)| name.clone())?;
            let mut config = next.remove(&old_name)?;
            let id = Self::property_id(&old_name, &config);
            if let Some(fields) = config.as_object_mut() {
                fields.insert(String::from("id"), Value::String(id));
            }
            next.insert(String::from(new_name), config);
            moves.push((old_name, String::from(new_name)));
        }
        Some((Value::Object(next), moves))
    }

    fn patch_data_source(&mut self, source: &str, body: &Value) -> Reply {
        let Some(index) = self
            .databases
            .iter()
            .position(|database| database.source == source)
        else {
            return Reply::error(404, "object_not_found");
        };
        let Some(changes) = body.get("properties").and_then(Value::as_object) else {
            return Reply::error(400, "validation_error");
        };
        let Some(current) = self.databases.get(index) else {
            return Reply::error(404, "object_not_found");
        };
        if current.schema.is_null() {
            return Reply::ok(Self::data_source_json(current));
        }
        let Some((schema, moves)) = Self::renamed_schema(&current.schema, changes) else {
            return Reply::error(400, "validation_error");
        };
        for (owner, row) in &mut self.rows {
            if owner == source {
                Self::move_fields(&mut row.properties, &moves);
            }
        }
        let Some(updated) = self.databases.get_mut(index) else {
            return Reply::error(404, "object_not_found");
        };
        updated.schema = schema;
        Reply::ok(Self::data_source_json(updated))
    }

    fn move_fields(properties: &mut Value, moves: &[(String, String)]) {
        let Some(fields) = properties.as_object_mut() else {
            return;
        };
        for (old_name, new_name) in moves {
            if let Some(value) = fields.remove(old_name) {
                fields.insert(new_name.clone(), value);
            }
        }
    }

    fn unknown_property(&self, source: &str, properties: Option<&Value>) -> bool {
        let Some(schema) = self
            .databases
            .iter()
            .find(|database| database.source == source)
            .and_then(|database| database.schema.as_object())
            .filter(|schema| !schema.is_empty())
        else {
            return false;
        };
        properties.and_then(Value::as_object).is_some_and(|given| {
            given.iter().any(|(name, value)| {
                schema
                    .get(name)
                    .is_none_or(|config| Self::property_kind(config) != Self::value_kind(value))
            })
        })
    }

    pub(crate) fn stamp_now(&mut self) -> (String, String) {
        self.stamp()
    }

    fn stamp(&mut self) -> (String, String) {
        let id = self.next_id();
        (id, created_time(self.counter))
    }

    fn create_child_page(&mut self, parent: &str, body: &Value) -> Reply {
        if !self.parents.iter().any(|known| known == parent)
            && self.workspace.page(parent).is_none()
        {
            return Reply::error(404, "object_not_found");
        }
        let title: String = body
            .pointer("/properties/title/title/0/text/content")
            .and_then(Value::as_str)
            .map_or_else(String::new, String::from);
        let (id, at) = self.stamp();
        let reply = self.workspace.add_page(
            parent,
            &title,
            Stamp {
                id: &id,
                created_time: &at,
            },
        );
        self.append_callouts(&id, body);
        Reply::ok(reply)
    }

    fn append_callouts(&mut self, page: &str, body: &Value) {
        let callouts: Vec<Value> = body
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|child| child.get("callout").cloned())
            .collect();
        for callout in callouts {
            let (id, at) = self.stamp();
            self.workspace.add_callout(
                page,
                &callout,
                Stamp {
                    id: &id,
                    created_time: &at,
                },
            );
        }
    }

    fn append_children(&mut self, page: &str, body: &Value) -> Reply {
        if self.workspace.page(page).is_none() {
            return Reply::error(404, "object_not_found");
        }
        self.append_callouts(page, body);
        Reply::ok(
            json!({ "object": "list", "results": [], "has_more": false, "next_cursor": null }),
        )
    }

    fn answer(answer: Answer) -> Reply {
        match answer {
            Answer::Ok(value) => Reply::ok(value),
            Answer::Missing => Reply::error(404, "object_not_found"),
            Answer::Invalid => Reply::error(400, "validation_error"),
        }
    }

    fn trashed_databases(&self) -> BTreeSet<String> {
        self.databases
            .iter()
            .filter(|database| database.trashed == FakeTrash::Trashed)
            .map(|database| database.id.clone())
            .collect()
    }

    fn source_ids(&self, source: &str) -> Option<(BTreeSet<String>, String)> {
        let database = self
            .databases
            .iter()
            .find(|database| database.source == source)?;
        let ids = database
            .schema
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, config)| Self::property_id(name, config))
            .collect();
        Some((ids, database.title.clone()))
    }

    fn create_view(&mut self, body: &Value) -> Reply {
        let text = |pointer: &str| {
            body.pointer(pointer)
                .and_then(Value::as_str)
                .map(String::from)
        };
        let (Some(source), Some(name), Some(kind), Some(page)) = (
            text("/data_source_id"),
            text("/name"),
            text("/type"),
            text("/create_database/parent/page_id"),
        ) else {
            return Reply::error(400, "validation_error");
        };
        let Some((known, title)) = self.source_ids(&source) else {
            return Reply::error(404, "object_not_found");
        };
        if self.workspace.page(&page).is_none() {
            return Reply::error(404, "object_not_found");
        }
        let configuration = body.get("configuration").cloned().unwrap_or(Value::Null);
        let typed = configuration
            .get("type")
            .and_then(Value::as_str)
            .is_none_or(|found| found == kind);
        if !typed || unknown_ids(&configuration, &known).is_none() {
            return Reply::error(400, "validation_error");
        }
        let (container, at) = self.stamp();
        self.workspace.add_container(
            &page,
            (&source, &title),
            Stamp {
                id: &container,
                created_time: &at,
            },
        );
        let (id, created) = self.stamp();
        Reply::ok(self.workspace.add_view(FakeNotionView {
            id,
            database: container,
            data_source: source,
            name,
            kind,
            configuration,
            filter: body.get("filter").cloned().unwrap_or(Value::Null),
            sorts: body.get("sorts").cloned().unwrap_or_else(|| json!([])),
            created_time: created,
        }))
    }

    fn list_views(&self, path: &str) -> Reply {
        let Some(source) = query_value(path, "data_source_id") else {
            return Reply::error(400, "validation_error");
        };
        let trashed = self.trashed_databases();
        let items: Vec<Value> = self
            .workspace
            .listed_views(&trashed)
            .into_iter()
            .filter(|view| view.data_source == source)
            .map(|view| json!({ "object": "view", "id": view.id }))
            .collect();
        let start = self.cursor_index(query_value(path, "start_cursor").as_deref());
        Reply::ok(self.page_of(items, start))
    }

    fn views_route(&mut self, method: &str, parts: &[&str], path: &str, body: &Value) -> Reply {
        if let Some(status) = self.workspace.refusal {
            return Reply::error(status, "validation_error");
        }
        let trashed = self.trashed_databases();
        match (method, parts) {
            ("GET", []) => self.list_views(path),
            ("POST", []) => self.create_view(body),
            ("GET", [id]) => self
                .echoed(id)
                .map_or_else(|| Reply::error(404, "object_not_found"), Reply::ok),
            ("PATCH", [id]) => Self::answer(self.workspace.patch_view(id, body)),
            ("DELETE", [id]) => Self::answer(self.workspace.delete_view(id, &trashed)),
            _ => Reply::error(400, "invalid_request_url"),
        }
    }

    fn create_page(&mut self, body: &Value) -> Reply {
        if let Some(page) = body
            .pointer("/parent/page_id")
            .and_then(Value::as_str)
            .map(String::from)
        {
            return self.create_child_page(&page, body);
        }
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
        if self.unknown_property(&source, body.get("properties")) {
            return Reply::error(400, "validation_error");
        }
        let properties = self.stored(body.get("properties").unwrap_or(&Value::Null));
        let id = self.next_id();
        if self.query_lag > 0 {
            self.hidden.insert(id.clone(), self.query_lag);
        }
        let row = FakeNotionRow {
            id,
            key: row_key(&properties),
            created_time: created_time(self.counter),
            properties,
            trashed: FakeTrash::Active,
        };
        let reply = Self::page_json(&row);
        self.rows.push((source, row));
        Reply::ok(reply)
    }

    fn patch_page(&mut self, id: &str, body: &Value) -> Reply {
        let stored_changes = body
            .get("properties")
            .map(|properties| self.stored(properties));
        let owner = self
            .rows
            .iter()
            .find(|(_owner, row)| row.id == id)
            .map(|(owner, _row)| owner.clone());
        if owner.is_some_and(|source| self.unknown_property(&source, body.get("properties"))) {
            return Reply::error(400, "validation_error");
        }
        let Some((_owner, row)) = self.rows.iter_mut().find(|(_owner, row)| row.id == id) else {
            return Reply::error(404, "object_not_found");
        };
        if body.get("in_trash").and_then(Value::as_bool) == Some(true) {
            row.trashed = FakeTrash::Trashed;
        }
        if let (Some(target), Some(changes)) = (
            row.properties.as_object_mut(),
            stored_changes.as_ref().and_then(Value::as_object),
        ) {
            for (name, value) in changes {
                target.insert(name.clone(), value.clone());
            }
        }
        Reply::ok(Self::page_json(row))
    }

    fn patch_database(&mut self, id: &str, body: &Value) -> Reply {
        if body.get("in_trash").and_then(Value::as_bool) == Some(true)
            && let Some(container) = self.workspace.trash_container(id)
        {
            return Reply::ok(container);
        }
        let Some(database) = self.databases.iter_mut().find(|database| database.id == id) else {
            return Reply::error(404, "object_not_found");
        };
        if body.get("in_trash").and_then(Value::as_bool) == Some(true) {
            database.trashed = FakeTrash::Trashed;
        }
        let reply = Self::database_json(database);
        Reply::ok(reply)
    }

    pub(crate) fn duplicate_row(&mut self, source: &str, key: &str) {
        let Some(original) = self
            .rows
            .iter()
            .find(|(owner, row)| owner == source && row.key == key)
            .map(|(_owner, row)| row.clone())
        else {
            return;
        };
        let id = self.next_id();
        let copy = FakeNotionRow {
            id,
            created_time: created_time(self.counter),
            ..original
        };
        self.rows.push((String::from(source), copy));
    }

    pub(crate) fn insert_row(&mut self, source: &str, raw: &Value) {
        let properties = with_plain_text(raw);
        let id = self.next_id();
        let row = FakeNotionRow {
            id,
            key: row_key(&properties),
            created_time: created_time(self.counter),
            properties,
            trashed: FakeTrash::Active,
        };
        self.rows.push((String::from(source), row));
    }

    fn limited(retry_after: Option<String>) -> Reply {
        Reply {
            status: 429,
            body: json!({ "object": "error", "status": 429, "code": "rate_limited" }),
            retry_after,
        }
    }

    fn fault_reply(&self) -> Option<Reply> {
        match self.faults.get(&self.requests.len())? {
            FakeNotionFault::Status(status) => Some(Reply::error(*status, "injected")),
            FakeNotionFault::RateLimited(seconds) => {
                Some(Self::limited(seconds.map(|value| value.to_string())))
            }
            FakeNotionFault::RetryAfterText(text) => Some(Self::limited(Some(String::from(*text)))),
            FakeNotionFault::Body(body) => Some(Reply::ok(body.clone())),
            FakeNotionFault::AfterApply(_status) => None,
        }
    }

    fn applied_fault(&self) -> Option<u16> {
        match self.faults.get(&self.requests.len())? {
            FakeNotionFault::AfterApply(status) => Some(*status),
            FakeNotionFault::Status(_)
            | FakeNotionFault::RateLimited(_)
            | FakeNotionFault::RetryAfterText(_)
            | FakeNotionFault::Body(_) => None,
        }
    }

    pub(crate) fn handle(&mut self, request: FakeNotionRequest) -> Reply {
        let expected = format!("Bearer {}", self.token);
        let authorized = request.authorization.as_deref() == Some(expected.as_str());
        let versioned = request.notion_version.is_some();
        let version = request.notion_version.clone();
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
        let reply = match path.strip_prefix("/v1/views") {
            Some(_rest) if version.as_deref() != Some(FAKE_VIEWS_VERSION) => {
                Reply::error(400, "missing_version")
            }
            Some(rest) => {
                let route = rest.split_once('?').map_or(rest, |(route, _query)| route);
                let parts: Vec<&str> = route.split('/').filter(|part| !part.is_empty()).collect();
                self.views_route(&method, &parts, &path, &body)
            }
            None => self.route(&method, &path, &body),
        };
        match self.applied_fault() {
            Some(status) => Reply::error(status, "injected_after_apply"),
            None => reply,
        }
    }

    fn route(&mut self, method: &str, path: &str, body: &Value) -> Reply {
        let route = path.split_once('?').map_or(path, |(route, _query)| route);
        let parts: Vec<&str> = route.trim_start_matches('/').split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["v1", "blocks", page, "children"]) => self.children(page, path),
            ("GET", ["v1", "blocks", id]) => self
                .workspace
                .block(id)
                .map_or_else(|| Reply::error(404, "object_not_found"), Reply::ok),
            ("GET", ["v1", "databases", id]) => self.database(id),
            ("POST", ["v1", "databases"]) => self.create_database(body),
            ("POST", ["v1", "data_sources", source, "query"]) => self.query(source, body),
            ("POST", ["v1", "pages"]) => self.create_page(body),
            ("PATCH", ["v1", "pages", id]) => self.patch_page(id, body),
            ("PATCH", ["v1", "blocks", page, "children"]) => self.append_children(page, body),
            ("PATCH", ["v1", "blocks", id]) => Self::answer(self.workspace.update_block(id, body)),
            ("PATCH", ["v1", "databases", id]) => self.patch_database(id, body),
            ("GET", ["v1", "data_sources", source]) => self.data_source(source),
            ("PATCH", ["v1", "data_sources", source]) => self.patch_data_source(source, body),
            _ => Reply::error(400, "invalid_request_url"),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::FakeState;

    fn change(name: &str, config: Value) -> Map<String, Value> {
        let mut changes = Map::new();
        let _fresh = changes.insert(String::from(name), config);
        changes
    }

    #[test]
    fn a_column_add_under_an_existing_name_must_keep_its_kind() {
        let schema = json!({"환율": {"rich_text": {}}});
        let other = change("환율", json!({"number": {"format": "number"}}));
        assert_eq!(FakeState::renamed_schema(&schema, &other), None);
        let same = change("환율", json!({"rich_text": {}}));
        assert_eq!(
            FakeState::renamed_schema(&schema, &same),
            Some((schema.clone(), Vec::new()))
        );
        let fresh = change("오늘 손익(원)", json!({"number": {"format": "won"}}));
        assert_eq!(
            FakeState::renamed_schema(&schema, &fresh),
            Some((
                json!({"환율": {"rich_text": {}}, "오늘 손익(원)": {"number": {"format": "won"}}}),
                Vec::new()
            ))
        );
    }
}
