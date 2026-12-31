use super::State;
use crate::{
    Result, Step, StoreError, View,
    base::{
        Tx,
        db::{Stored, id, json, parse, text},
        stored_values::{ValueKind, load_all, set},
    },
    shared::thread_order,
};
use meh_daemon_common::icon_drawing::Drawn;
use meh_link::{
    api::{News, OrderedSection, SpaceSummary, Spaces},
    pairing::Bytes,
    rpc::RpcError,
};
use meh_proto::id::{DeviceId, SpaceId};
use rusqlite::{Connection, params};
use std::collections::BTreeSet;

pub const TABLES: &str = "CREATE TABLE spaces (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL UNIQUE,
    \"group\" TEXT,
    owner_device_id TEXT NOT NULL,
    name TEXT NOT NULL,
    icon TEXT,
    linked_projects TEXT NOT NULL,
    inputs_rev INTEGER NOT NULL,
    has_begun INTEGER NOT NULL,
    unavailable INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE space_briefs (
    space_id TEXT PRIMARY KEY,
    content_hash TEXT NOT NULL,
    text TEXT NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE space_memory_snapshots (
    seq INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    owner_device_id TEXT NOT NULL,
    observed_at_ms INTEGER NOT NULL,
    oversized INTEGER NOT NULL,
    text TEXT NOT NULL
) STRICT;
CREATE INDEX space_memory_snapshots_by_space ON space_memory_snapshots (space_id, seq);
CREATE TABLE space_deletions (
    space_id TEXT PRIMARY KEY,
    owner_device_id TEXT NOT NULL
) STRICT, WITHOUT ROWID;";

const LEFT_ELSEWHERE: &str = "a space with that ID is still being removed from another device";

pub fn load(tx: &Tx) -> Result<State> {
    Ok(State {
        icons: load_all(tx, ValueKind::SpaceIcon)?,
        ..State::default()
    })
}

pub fn all(db: &Connection) -> Stored<Spaces> {
    let mut query = db.prepare(
        "SELECT id, thread_id, \"group\", owner_device_id, name, icon, linked_projects,
             inputs_rev, has_begun, unavailable,
             EXISTS (SELECT 1 FROM space_deletions WHERE space_id = spaces.id),
             (SELECT content_hash FROM space_memory_snapshots
              WHERE space_id = spaces.id ORDER BY seq DESC LIMIT 1)
         FROM spaces",
    )?;
    let mut rows = query.query([])?;
    let mut found = Spaces::new();
    while let Some(row) = rows.next()? {
        let read = || -> Stored<(SpaceId, SpaceSummary)> {
            let icon: Option<String> = row.get(5)?;
            let summary = SpaceSummary {
                thread_id: id(&text(row, 1)?)?,
                group: row.get(2)?,
                owner_device_id: id(&text(row, 3)?)?,
                name: text(row, 4)?,
                icon: icon.and_then(|icon| parse(&icon).ok()),
                linked_projects: parse(&text(row, 6)?)?,
                inputs_rev: row.get::<_, i64>(7)?.cast_unsigned(),
                has_begun: row.get(8)?,
                unavailable: row.get(9)?,
                deleting: row.get(10)?,
                memory_hash: row.get(11)?,
                files_rev: 0,
            };
            Ok((id(&text(row, 0)?)?, summary))
        };
        match read() {
            Ok((space, summary)) => drop(found.insert(space, summary)),
            Err(error) => meh_telemetry::report!(error, "left a space alone that can't be read"),
        }
    }
    Ok(found)
}

pub(super) fn all_in_step(step: &Step) -> Stored<Spaces> {
    let mut found = all(step.tx())?;
    for (space, summary) in &mut found {
        if let Some(live) = step.index().spaces.get(space) {
            summary.memory_hash = live.memory_hash.clone();
            summary.files_rev = live.files_rev;
        }
    }
    Ok(found)
}

pub fn put(step: &mut Step, space: SpaceId, its: &SpaceSummary) -> Result<()> {
    step.tx()
        .execute(
            "INSERT INTO spaces (id, thread_id, \"group\", owner_device_id, name, icon,
                 linked_projects, inputs_rev, has_begun, unavailable)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (id) DO UPDATE SET \"group\" = excluded.\"group\",
                 owner_device_id = excluded.owner_device_id, name = excluded.name,
                 icon = excluded.icon, linked_projects = excluded.linked_projects,
                 inputs_rev = excluded.inputs_rev, has_begun = excluded.has_begun,
                 unavailable = excluded.unavailable",
            params![
                space.to_string(),
                its.thread_id.to_string(),
                its.group,
                its.owner_device_id.to_string(),
                its.name,
                its.icon.as_ref().map(json),
                json(&its.linked_projects),
                its.inputs_rev.cast_signed(),
                its.has_begun,
                its.unavailable,
            ],
        )
        .map_err(StoreError::from)?;
    let summary = Some(Box::new(its.clone()));
    step.show(News::Space { space, summary });
    thread_order::update_section(step, its.thread_id, Some(OrderedSection::Spaces))
}

pub fn set_icon(step: &mut Step, space: SpaceId, drawn: Option<Drawn>) -> Result<()> {
    set(step.tx(), ValueKind::SpaceIcon, &space, drawn.as_ref())?;
    step.change(move |state: &mut State| match drawn {
        Some(drawn) => drop(state.icons.insert(space, drawn)),
        None => drop(state.icons.remove(&space)),
    });
    Ok(())
}

pub fn icon_png(view: &View, sum: &str) -> Option<Bytes> {
    let mut icons = view.mine::<State>().icons.values();
    let found = icons.find(|drawn| drawn.icon.sum == sum)?;
    Some(found.png.clone())
}

pub fn start_deletion(step: &mut Step, space: SpaceId, its: &SpaceSummary) -> Result<()> {
    delete_later(step, space, its.owner_device_id)?;
    let deleting = SpaceSummary {
        deleting: true,
        ..its.clone()
    };
    put(step, space, &deleting)
}

pub fn plan_folder(step: &Step, space: SpaceId, owner: DeviceId) -> Result<()> {
    let is_elsewhere = step.tx().query_row(
        "SELECT EXISTS (SELECT 1 FROM space_deletions WHERE space_id = ?1 AND owner_device_id != ?2)",
        params![space.to_string(), owner.to_string()],
        |row| row.get(0),
    );
    if is_elsewhere.map_err(StoreError::from)? {
        return Err(RpcError::from(LEFT_ELSEWHERE).into());
    }
    delete_later(step, space, owner)
}

pub fn keep_folder(step: &Step, space: SpaceId) -> Result<()> {
    let sql = "DELETE FROM space_deletions WHERE space_id = ?1";
    let deleted = step.tx().execute(sql, [space.to_string()]);
    deleted.map_err(StoreError::from)?;
    Ok(())
}

pub fn forget_deletions(step: &Step, owner: DeviceId) -> Result<()> {
    let sql = "DELETE FROM space_deletions WHERE owner_device_id = ?1";
    let deleted = step.tx().execute(sql, [owner.to_string()]);
    deleted.map_err(StoreError::from)?;
    Ok(())
}

fn delete_later(step: &Step, space: SpaceId, owner: DeviceId) -> Result<()> {
    step.tx()
        .execute(
            "INSERT INTO space_deletions (space_id, owner_device_id) VALUES (?1, ?2)
             ON CONFLICT (space_id) DO NOTHING",
            params![space.to_string(), owner.to_string()],
        )
        .map_err(StoreError::from)?;
    Ok(())
}

pub fn deletions_on(db: &Connection, owner: DeviceId) -> Stored<BTreeSet<SpaceId>> {
    let mut query =
        db.prepare("SELECT space_id FROM space_deletions WHERE owner_device_id = ?1")?;
    let rows = query.query_map([owner.to_string()], |row| text(row, 0))?;
    let mut found = BTreeSet::new();
    for row in rows {
        match row.map_err(Into::into).and_then(|row| id(&row)) {
            Ok(space) => drop(found.insert(space)),
            Err(error) => {
                meh_telemetry::report!(
                    error,
                    "left a deletion of a space alone that can't be read"
                );
            }
        }
    }
    Ok(found)
}

pub fn finish_deletion(step: &mut Step, space: SpaceId) -> Result<()> {
    for sql in [
        "DELETE FROM spaces WHERE id = ?1",
        "DELETE FROM space_briefs WHERE space_id = ?1",
        "DELETE FROM space_memory_snapshots WHERE space_id = ?1",
        "DELETE FROM space_deletions WHERE space_id = ?1",
    ] {
        step.tx()
            .execute(sql, [space.to_string()])
            .map_err(StoreError::from)?;
    }
    set_icon(step, space, None)?;
    step.change(move |state: &mut State| {
        state.memory_seq.remove(&space);
    });
    let Some(its) = step.index().spaces.get(&space) else {
        return Ok(());
    };
    let thread = its.thread_id;
    step.show(News::Space {
        space,
        summary: None,
    });
    thread_order::remove(step, thread)
}
