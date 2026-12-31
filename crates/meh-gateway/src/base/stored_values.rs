use super::db::{Stored, id, json, parse, text};
use rusqlite::{Connection, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDecodeError {
    Delete,
    Keep,
}

macro_rules! kinds {
    ($($kind:ident $name:literal $on_decode_error:ident,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ValueKind {
            $($kind,)+
        }

        impl ValueKind {
            #[cfg(test)]
            pub const ALL: &[Self] = &[$(Self::$kind,)+];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => $name,)+
                }
            }

            pub const fn on_decode_error(self) -> OnDecodeError {
                match self {
                    $(Self::$kind => OnDecodeError::$on_decode_error,)+
                }
            }
        }
    };
}

kinds! {
    BroughtBy "brought_by" Keep,
    Build "build" Delete,
    Changed "changed" Delete,
    Click "click" Delete,
    ConnectorKey "connector_key" Keep,
    ConnectorNetwork "connector_network" Delete,
    ExtensionCatalog "extension_catalog" Delete,
    FlaggedThrough "flagged_through" Delete,
    FoundAgent "found_agent" Delete,
    Handed "handed" Delete,
    HeldAnswer "held_answer" Delete,
    Icon "icon" Delete,
    LastHere "last_here" Delete,
    LeftoverAgents "leftover agents" Delete,
    MadeOn "made_on" Keep,
    Notifications "notifications" Delete,
    PanelsOpened "panels_opened" Delete,
    PendingProjectIcon "pending_project_icon" Delete,
    Placed "placed" Delete,
    ProjectIcon "project_icon" Keep,
    ProviderModels "provider_models" Delete,
    PullRequest "pr" Delete,
    PushRegistration "push_registration" Delete,
    Raised "raised" Delete,
    Ran "ran" Delete,
    ReadUpto "read_upto" Delete,
    Receipt "receipt" Delete,
    ReceiptKey "receipt-key" Delete,
    Replaced "replaced" Keep,
    Repository "repository" Delete,
    Rings "rings" Delete,
    SignedOut "signed_out_connector" Delete,
    SignedOutAccount "signed_out_account" Delete,
    SkillSource "skill source" Delete,
    SkillsBrought "skills brought" Delete,
    SpaceIcon "space_icon" Keep,
    Starting "starting" Delete,
    StillOpen "still_open_connector" Delete,
    StillOpenAccount "still_open_account" Delete,
    ThreadOrder "thread_order" Keep,
    WaitingCommand "waiting_command" Delete,
    Wanted "wanted" Delete,
    Todos "wanted_sign_ins" Delete,
}

fn read_rows(db: &Connection, kind: ValueKind) -> Stored<Vec<(String, String)>> {
    let mut query = db.prepare("SELECT id, held FROM kept WHERE kind = ?1")?;
    let rows = query.query_map([kind.name()], |row| Ok((text(row, 0)?, text(row, 1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn load_all<K: FromStr + Ord, V: DeserializeOwned>(
    db: &Connection,
    kind: ValueKind,
) -> Stored<BTreeMap<K, V>> {
    let mut found = BTreeMap::new();
    for (key, value) in read_rows(db, kind)? {
        match (id(&key), parse(&value), kind.on_decode_error()) {
            (Ok(key), Ok(value), _) => drop(found.insert(key, value)),
            (.., OnDecodeError::Keep) => {
                tracing::warn!(kind = kind.name(), "left something kept that can't be read");
            }
            (.., OnDecodeError::Delete) => {
                let kind_name = kind.name();
                tracing::warn!(
                    kind = kind_name,
                    "dropped something kept that can't be read"
                );
                if let Err(error) = set(db, kind, &key, None::<&()>) {
                    meh_telemetry::report!(error, "couldn't drop something that can't be read");
                }
            }
        }
    }
    Ok(found)
}

pub fn load_keys<K: FromStr>(db: &Connection, kind: ValueKind) -> Stored<Vec<K>> {
    let ids = read_rows(db, kind)?.into_iter();
    Ok(ids.filter_map(|(key, _)| id(&key).ok()).collect())
}

pub fn set(
    db: &Connection,
    kind: ValueKind,
    id: &impl ToString,
    value: Option<&impl Serialize>,
) -> Stored<()> {
    let id = id.to_string();
    match value {
        Some(value) => db.execute(
            "INSERT INTO kept (kind, id, held) VALUES (?1, ?2, ?3)
             ON CONFLICT (kind, id) DO UPDATE SET held = excluded.held",
            params![kind.name(), id, json(value)],
        ),
        None => db.execute(
            "DELETE FROM kept WHERE kind = ?1 AND id = ?2",
            [kind.name(), &id],
        ),
    }?;
    Ok(())
}
