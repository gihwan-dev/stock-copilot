use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::fake_notion_state::FakeTrash;

pub const FAKE_VIEWS_VERSION: &str = "2026-12-01";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeNotionView {
    pub id: String,
    pub database: String,
    pub data_source: String,
    pub name: String,
    pub kind: String,
    pub configuration: Value,
    pub filter: Value,
    pub sorts: Value,
    pub created_time: String,
}

#[derive(Debug, Clone)]
pub(crate) struct FakePage {
    pub(crate) id: String,
    pub(crate) parent: String,
    pub(crate) title: String,
    pub(crate) created_time: String,
    pub(crate) trashed: FakeTrash,
}

#[derive(Debug, Clone)]
pub(crate) struct FakeBlock {
    pub(crate) id: String,
    pub(crate) page: String,
    pub(crate) created_time: String,
    pub(crate) callout: Value,
}

#[derive(Debug, Clone)]
pub(crate) struct FakeContainer {
    pub(crate) id: String,
    pub(crate) page: String,
    pub(crate) source: String,
    pub(crate) title: String,
    pub(crate) created_time: String,
    pub(crate) trashed: FakeTrash,
    pub(crate) holder: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct FakeHolder {
    pub(crate) id: String,
    pub(crate) page: String,
    pub(crate) above: Option<String>,
    pub(crate) created_time: String,
}

#[derive(Debug, Clone)]
pub(crate) struct FakeStoredView {
    pub(crate) view: FakeNotionView,
    pub(crate) deleted: FakeTrash,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Stamp<'stamp> {
    pub(crate) id: &'stamp str,
    pub(crate) created_time: &'stamp str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FakeViewEcho {
    #[default]
    Plain,
    Decorated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FakeViewListing {
    #[default]
    LiveOnly,
    WithTrashed,
}

#[derive(Debug, Default)]
pub(crate) struct FakeWorkspace {
    pub(crate) pages: Vec<FakePage>,
    pub(crate) blocks: Vec<FakeBlock>,
    pub(crate) containers: Vec<FakeContainer>,
    pub(crate) holders: Vec<FakeHolder>,
    pub(crate) views: Vec<FakeStoredView>,
    pub(crate) refusal: Option<u16>,
    pub(crate) echo: FakeViewEcho,
    pub(crate) listing: FakeViewListing,
}

pub(crate) enum Answer {
    Ok(Value),
    Missing,
    Invalid,
}

fn plain_callout(callout: &Value) -> Value {
    let mut copy = callout.clone();
    if let Some(items) = copy.get_mut("rich_text").and_then(Value::as_array_mut) {
        for item in items {
            let text = item
                .pointer("/text/content")
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(entry) = item.as_object_mut() {
                entry.insert(String::from("plain_text"), text);
            }
        }
    }
    copy
}

fn property_ids(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, item) in fields {
                if name == "property_id"
                    && let Some(id) = item.as_str()
                {
                    found.insert(String::from(id));
                } else {
                    property_ids(item, found);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                property_ids(item, found);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

pub(crate) fn unknown_ids(configuration: &Value, known: &BTreeSet<String>) -> Option<()> {
    let mut used = BTreeSet::new();
    property_ids(configuration, &mut used);
    used.is_subset(known).then_some(())
}

impl FakeWorkspace {
    pub(crate) fn page(&self, id: &str) -> Option<&FakePage> {
        self.pages
            .iter()
            .find(|page| page.id == id && page.trashed == FakeTrash::Active)
    }

    pub(crate) fn add_page(&mut self, parent: &str, title: &str, stamp: Stamp<'_>) -> Value {
        let page = FakePage {
            id: String::from(stamp.id),
            parent: String::from(parent),
            title: String::from(title),
            created_time: String::from(stamp.created_time),
            trashed: FakeTrash::Active,
        };
        let reply = json!({ "object": "page", "id": page.id, "created_time": page.created_time });
        self.pages.push(page);
        reply
    }

    pub(crate) fn add_callout(&mut self, page: &str, callout: &Value, stamp: Stamp<'_>) {
        self.blocks.push(FakeBlock {
            id: String::from(stamp.id),
            page: String::from(page),
            created_time: String::from(stamp.created_time),
            callout: plain_callout(callout),
        });
    }

    pub(crate) fn child_pages(&self, parent: &str) -> Vec<Value> {
        self.pages
            .iter()
            .filter(|page| page.parent == parent && page.trashed == FakeTrash::Active)
            .map(|page| {
                json!({ "object": "block", "id": page.id, "created_time": page.created_time,
                        "type": "child_page", "child_page": { "title": page.title } })
            })
            .collect()
    }

    pub(crate) fn page_children(&self, page: &str) -> Vec<Value> {
        let mut items: Vec<(String, Value)> = self
            .blocks
            .iter()
            .filter(|block| block.page == page)
            .map(|block| {
                (
                    block.created_time.clone(),
                    json!({ "object": "block", "id": block.id, "created_time": block.created_time,
                            "type": "callout", "callout": block.callout }),
                )
            })
            .collect();
        items.extend(
            self.containers
                .iter()
                .filter(|container| {
                    container.page == page
                        && container.trashed == FakeTrash::Active
                        && container.holder.is_none()
                })
                .map(|container| {
                    (
                        container.created_time.clone(),
                        json!({ "object": "block", "id": container.id, "created_time": container.created_time,
                                "type": "child_database", "child_database": { "title": container.title } }),
                    )
                }),
        );
        items.extend(
            self.holders
                .iter()
                .filter(|holder| holder.page == page && holder.above.is_none())
                .map(|holder| {
                    (
                        holder.created_time.clone(),
                        json!({ "object": "block", "id": holder.id, "created_time": holder.created_time,
                                "type": "column_list", "column_list": {}, "has_children": true }),
                    )
                }),
        );
        items.sort_by(|left, right| left.0.cmp(&right.0));
        items.into_iter().map(|(_time, item)| item).collect()
    }

    pub(crate) fn block(&self, id: &str) -> Option<Value> {
        if let Some(holder) = self.holders.iter().find(|holder| holder.id == id) {
            let (kind, parent) = holder.above.as_ref().map_or_else(
                || {
                    (
                        "column_list",
                        json!({ "type": "page_id", "page_id": holder.page }),
                    )
                },
                |above| ("column", json!({ "type": "block_id", "block_id": above })),
            );
            return Some(json!({ "object": "block", "id": holder.id, "type": kind,
                                "parent": parent, kind: {}, "has_children": true }));
        }
        self.blocks.iter().find(|block| block.id == id).map(|block| {
            json!({ "object": "block", "id": block.id, "type": "callout",
                    "parent": { "type": "page_id", "page_id": block.page }, "callout": block.callout })
        })
    }

    pub(crate) fn update_block(&mut self, id: &str, body: &Value) -> Answer {
        let Some(block) = self.blocks.iter_mut().find(|block| block.id == id) else {
            return Answer::Missing;
        };
        let Some(rich) = body.pointer("/callout/rich_text") else {
            return Answer::Invalid;
        };
        block.callout = plain_callout(&json!({ "rich_text": rich }));
        Answer::Ok(
            json!({ "object": "block", "id": block.id, "type": "callout", "callout": block.callout }),
        )
    }

    pub(crate) fn container(&self, id: &str) -> Option<Value> {
        self.containers
            .iter()
            .find(|container| container.id == id)
            .map(|container| {
                let parent = container.holder.as_ref().map_or_else(
                    || json!({ "type": "page_id", "page_id": container.page }),
                    |holder| json!({ "type": "block_id", "block_id": holder }),
                );
                json!({ "object": "database", "id": container.id,
                    "parent": parent,
                    "in_trash": container.trashed == FakeTrash::Trashed,
                    "data_sources": [{ "id": container.source, "name": container.title }] })
            })
    }

    pub(crate) fn trash_container(&mut self, id: &str) -> Option<Value> {
        let container = self
            .containers
            .iter_mut()
            .find(|container| container.id == id)?;
        container.trashed = FakeTrash::Trashed;
        self.container(id)
    }

    fn live_database(&self, database: &str, trashed: &BTreeSet<String>) -> Option<()> {
        let gone = trashed.contains(database)
            || self.containers.iter().any(|container| {
                container.id == database && container.trashed == FakeTrash::Trashed
            });
        (!gone).then_some(())
    }

    pub(crate) fn live_views(&self, trashed: &BTreeSet<String>) -> Vec<&FakeNotionView> {
        self.views
            .iter()
            .filter(|stored| stored.deleted == FakeTrash::Active)
            .filter(|stored| self.live_database(&stored.view.database, trashed).is_some())
            .map(|stored| &stored.view)
            .collect()
    }

    pub(crate) fn listed_views(&self, trashed: &BTreeSet<String>) -> Vec<&FakeNotionView> {
        match self.listing {
            FakeViewListing::LiveOnly => self.live_views(trashed),
            FakeViewListing::WithTrashed => self
                .views
                .iter()
                .filter(|stored| stored.deleted == FakeTrash::Active)
                .map(|stored| &stored.view)
                .collect(),
        }
    }

    pub(crate) fn add_view(&mut self, view: FakeNotionView) -> Value {
        let reply = view_json(&view);
        self.views.push(FakeStoredView {
            view,
            deleted: FakeTrash::Active,
        });
        reply
    }

    pub(crate) fn add_container(&mut self, page: &str, source: (&str, &str), stamp: Stamp<'_>) {
        self.containers.push(FakeContainer {
            id: String::from(stamp.id),
            page: String::from(page),
            source: String::from(source.0),
            title: String::from(source.1),
            created_time: String::from(stamp.created_time),
            trashed: FakeTrash::Active,
            holder: None,
        });
    }

    pub(crate) fn view(&self, id: &str) -> Option<&FakeNotionView> {
        self.views
            .iter()
            .find(|stored| stored.view.id == id && stored.deleted == FakeTrash::Active)
            .map(|stored| &stored.view)
    }

    pub(crate) fn patch_view(&mut self, id: &str, body: &Value) -> Answer {
        let Some(stored) = self
            .views
            .iter_mut()
            .find(|stored| stored.view.id == id && stored.deleted == FakeTrash::Active)
        else {
            return Answer::Missing;
        };
        if let Some(configuration) = body.get("configuration").and_then(Value::as_object) {
            if configuration.get("type").and_then(Value::as_str) != Some(stored.view.kind.as_str())
            {
                return Answer::Invalid;
            }
            let mut merged = stored
                .view
                .configuration
                .as_object()
                .cloned()
                .unwrap_or_else(Map::new);
            for (key, value) in configuration {
                merged.insert(key.clone(), value.clone());
            }
            stored.view.configuration = Value::Object(merged);
        }
        for (field, slot) in [
            ("filter", &mut stored.view.filter),
            ("sorts", &mut stored.view.sorts),
        ] {
            if let Some(value) = body.get(field) {
                *slot = value.clone();
            }
        }
        if let Some(name) = body.get("name").and_then(Value::as_str) {
            stored.view.name = String::from(name);
        }
        Answer::Ok(view_json(&stored.view))
    }

    pub(crate) fn delete_view(&mut self, id: &str, trashed: &BTreeSet<String>) -> Answer {
        let Some(database) = self.view(id).map(|view| view.database.clone()) else {
            return Answer::Missing;
        };
        let siblings = self
            .live_views(trashed)
            .iter()
            .filter(|view| view.database == database)
            .count();
        if siblings <= 1 {
            return Answer::Invalid;
        }
        let Some(stored) = self.views.iter_mut().find(|stored| stored.view.id == id) else {
            return Answer::Missing;
        };
        stored.deleted = FakeTrash::Trashed;
        Answer::Ok(
            json!({ "object": "view", "id": id, "parent": { "type": "database_id", "database_id": database }, "type": stored.view.kind }),
        )
    }
}

pub(crate) fn view_json(view: &FakeNotionView) -> Value {
    let mut shown = json!({
        "object": "view",
        "id": view.id,
        "parent": { "type": "database_id", "database_id": view.database },
        "data_source_id": view.data_source,
        "name": view.name,
        "type": view.kind,
        "filter": view.filter,
        "sorts": view.sorts,
        "configuration": view.configuration,
        "created_time": view.created_time,
        "last_edited_time": view.created_time,
        "url": format!("https://www.notion.so/{}", view.id),
    });
    if view.name.is_empty()
        && let Some(fields) = shown.as_object_mut()
    {
        let _nameless = fields.remove("name");
    }
    shown
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

fn encode_ids(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, inner) in fields.iter_mut() {
                if key == "property_id"
                    && let Some(text) = inner.as_str()
                {
                    *inner = json!(encoded(text));
                } else {
                    encode_ids(inner);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(encode_ids),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn with_defaults(target: Option<&mut Value>, defaults: &Value) {
    let (Some(Value::Object(fields)), Value::Object(extra)) = (target, defaults) else {
        return;
    };
    for (key, inner) in extra {
        fields.entry(key.clone()).or_insert_with(|| inner.clone());
    }
}

fn named_by_id(entry: &mut Value, ids: &BTreeMap<String, String>) {
    let Some(fields) = entry.as_object_mut() else {
        return;
    };
    let id = fields
        .get("property")
        .and_then(Value::as_str)
        .and_then(|name| ids.get(name))
        .map(|id| encoded(id));
    if let Some(found) = id {
        fields.insert(String::from("property"), json!(found));
    }
}

pub(crate) fn echoed_view(
    view: &FakeNotionView,
    echo: FakeViewEcho,
    ids: &BTreeMap<String, String>,
) -> Value {
    let mut shown = view_json(view);
    if echo == FakeViewEcho::Plain {
        return shown;
    }
    encode_ids(&mut shown);
    let configuration = shown.get_mut("configuration");
    with_defaults(
        configuration,
        &json!({ "show_legend": true, "height": "medium", "color_theme": "auto", "hide_empty_groups": false }),
    );
    for axis in ["x_axis", "y_axis", "stack_by"] {
        let found = shown.pointer_mut(&format!("/configuration/{axis}"));
        with_defaults(
            found,
            &json!({ "hide_empty_groups": false, "omit_zero_values": false }),
        );
    }
    if let Some(Value::Array(sorts)) = shown.get_mut("sorts") {
        for entry in sorts.iter_mut() {
            named_by_id(entry, ids);
            with_defaults(Some(entry), &json!({ "type": "property" }));
        }
    }
    if let Some(filter) = shown.get_mut("filter") {
        named_by_id(filter, ids);
    }
    shown
}
