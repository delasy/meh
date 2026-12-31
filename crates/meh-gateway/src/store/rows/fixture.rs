use super::What;
use crate::{base::stored_values::ValueKind, now_ms};
use crate::{store::Store, test_harness::summary};
use meh_daemon_common::mcp_servers::ServerConfig;
use meh_link::{
    api::{HeldMessage, Listed},
    keys::DeviceKey,
    pairing::DeviceKind,
    push::PushKeyPair,
    release::Version,
    shared::{Connector, Device, McpServer, Profile, Project, ProjectScope, Skills, State, Where},
};
use meh_proto::{
    content::Block,
    extension::{self, Package},
    id::{
        ClickId, ConnectorId, DeviceId, KeyId, MessageId, PermissionId, ProfileId, ProjectId,
        QuestionId, SpaceId, ThreadId,
    },
    profile::{Account, Harness},
};
use rusqlite::{Connection, params_from_iter, types::Value as Cell};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

const BUILD: &str = "it";

#[derive(Clone, Copy)]
pub struct Those {
    pub number: u64,
    pub device: DeviceId,
    pub project: ProjectId,
    pub pending_project: ProjectId,
    pub profile: ProfileId,
    pub key: KeyId,
    pub connector: ConnectorId,
    pub thread: ThreadId,
    pub space: SpaceId,
}

impl Those {
    pub fn numbered(number: u64) -> Self {
        Self {
            number,
            device: DeviceId::made_at(number * 10),
            project: ProjectId::made_at(number * 10 + 1),
            pending_project: ProjectId::made_at(number * 10 + 7),
            profile: ProfileId::made_at(number * 10 + 2),
            key: KeyId::made_at(number * 10 + 6),
            connector: ConnectorId::made_at(number * 10 + 3),
            thread: ThreadId::made_at(number * 10 + 4),
            space: SpaceId::made_at(number * 10 + 7),
        }
    }

    pub fn id(&self, of: What) -> String {
        match of {
            What::Device => self.device.to_string(),
            What::Project => self.project.to_string(),
            What::Profile => self.profile.to_string(),
            What::Connector => self.connector.to_string(),
            What::Thread => self.thread.to_string(),
        }
    }

    fn named(&self, what: &str) -> String {
        format!("{what}-{}", self.number)
    }
}

fn cell(value: &Value) -> Cell {
    match value {
        Value::Null => Cell::Null,
        Value::Bool(is) => Cell::Integer((*is).into()),
        Value::Number(number) => match number.as_i64() {
            Some(whole) => Cell::Integer(whole),
            None => Cell::Real(number.as_f64().unwrap()),
        },
        Value::String(text) => Cell::Text(text.clone()),
        Value::Array(_) | Value::Object(_) => Cell::Text(value.to_string()),
    }
}

fn add(db: &Connection, table: &str, row: Value) {
    let row = row.as_object().unwrap();
    let columns: Vec<_> = row.keys().map(|column| format!("\"{column}\"")).collect();
    let marks = vec!["?"; row.len()].join(", ");
    let columns = columns.join(", ");
    let sql = format!("INSERT INTO {table} ({columns}) VALUES ({marks})");
    db.execute(&sql, params_from_iter(row.values().map(cell)))
        .unwrap();
}

pub fn fill(path: &Path, those: &[Those]) {
    drop(Store::open(path).unwrap());
    let db = Connection::open(path).unwrap();
    for its in those {
        settings(&db, its);
        connectors(&db, its);
        threads(&db, its);
        usage(&db, its);
        devices(&db, its);
        spaces(&db, its);
        artifacts(&db, its);
        automations(&db, its);
        seed_stored_values(&db, its);
    }
    let own = Version::own().to_string();
    let wanted = those.iter().map(|its| {
        let to = json!({"to": "profile", "profile": its.profile, "on": its.device});
        json!([to, {"since_ms": 1, "rang": true, "put_off_ms": null}])
    });
    let pinned = those.iter().map(|its| json!(its.thread));
    let last_here = json!({"thread": those[0].thread, "device": those[0].device, "at_ms": 1});
    for (kind, id, value) in [
        (ValueKind::LastHere, "last", last_here),
        (ValueKind::PanelsOpened, "panels", json!(["terminal"])),
        (ValueKind::ThreadOrder, "pinned", pinned.collect()),
        (ValueKind::Notifications, "seen", json!(1)),
        (ValueKind::Notifications, "cleared", json!(1)),
        (ValueKind::Todos, "all", wanted.collect()),
        (ValueKind::ReceiptKey, "own", json!("a-key")),
        (ValueKind::Ran, &own, json!(now_ms())),
    ] {
        insert_value(&db, kind, id, value);
    }
}

pub fn put_builds(home: &Path, those: &[Those]) {
    let builds = home.join("builds");
    fs::create_dir_all(&builds).unwrap();
    for its in those {
        let (_, _, file) = a_set(its);
        fs::write(builds.join(file), BUILD).unwrap();
    }
}

fn a_set(its: &Those) -> (&'static str, Value, String) {
    let which = ["running", "coming"][its.number as usize - 1];
    let (file, sum) = ("mehd-linux-x64", format!("{:064}", its.number));
    let text = format!("mehd 0.1.1\nbuild 1600\n{sum}  {file}  {}\n", BUILD.len());
    let kept = json!({"of": {"text": text}, "since_ms": 1, "files": [file]});
    (which, kept, format!("{file}-{}", &sum[..16]))
}

fn connector(its: &Those) -> Connector {
    let server = McpServer::Http {
        url: format!("https://{}.invalid/mcp", its.named("docs")),
        secrets: [("X-Key".to_owned(), "KEY".to_owned())].into(),
        sign_in: true,
    };
    Connector {
        name: its.named("docs"),
        server,
        used_in: ProjectScope::default(),
    }
}

fn settings(db: &Connection, its: &Those) {
    let device = Device::new(
        its.named("gpu"),
        DeviceKind::Computer,
        DeviceKey::generate().public(),
    );
    let project = Project {
        name: its.named("api"),
        icon: Some(meh_link::shared::ProjectIconOverride {
            label: None,
            tint: None,
            image: Some(meh_link::icons::Icon {
                sum: "a".into(),
                fades_on_dark: false,
                fades_on_light: false,
            }),
        }),
        ..Project::default()
    };
    let pending_project = Project {
        name: its.named("pending"),
        ..Project::default()
    };
    let profile = Profile {
        name: its.named("Work"),
        harness: Harness::IN_MEH[0],
        account: Account::key("sk-good-4f2a"),
        group: None,
    };
    let connector = connector(its);
    let skills = Skills::default();
    let package = package(its);
    let extension = json!({"package": extension::InstalledExtension::without_files(&package)});
    let gone = json!({"gone": {"ms": 1, "count": 0, "device": its.device}});
    for (kind, id, json) in [
        ("device", its.device.to_string(), json!(device)),
        ("project", its.project.to_string(), json!(project)),
        (
            "project",
            its.pending_project.to_string(),
            json!(pending_project),
        ),
        ("profile", its.profile.to_string(), json!(profile)),
        (
            "provider_key",
            its.key.to_string(),
            json!({"models": ["big"]}),
        ),
        ("connector", its.connector.to_string(), json!(connector)),
        ("skills", its.named("acme/skills"), json!(skills)),
        ("extension_repository", its.named("acme/tools"), json!({})),
        ("extension", is_on(its), extension),
        (
            "extension_used_in",
            is_on(its),
            json!({"own": {its.project.to_string(): false}}),
        ),
        ("account", is_on(its), json!({})),
        ("extension", its.named("own:gone"), gone),
    ] {
        add(
            db,
            "settings",
            json!({"kind": kind, "id": id, "json": json}),
        );
    }
    let gone = json!({"kind": "device", "id": DeviceId::made_at(its.number), "at_ms": 1});
    add(db, "gone", gone);
    let package = json!({"mark": package.mark(), "package": package});
    add(db, "packages", package);
    let page_seen = json!({"page_key": format!("account:{}", is_on(its)), "seen_latest": "v1"});
    add(db, "page_seen", page_seen);
    let key = json!({
        "name": format!("key/{}", its.profile), "value": "hush", "since_ms": 1,
        "given": its.device,
    });
    add(db, "secrets", key);
    let of_connector = format!("connector/{}/KEY", its.connector);
    let of_connector = json!({"name": of_connector, "value": "hush", "given": its.device});
    add(db, "secrets", of_connector);
    let of_account = format!("account/{}", is_on(its));
    add(db, "secrets", json!({"name": of_account, "value": "hush"}));
    let sign_in = format!("sign-in/{}", its.connector);
    let ending = json!({"name": sign_in, "value": "hush", "since_ms": now_ms()});
    add(db, "ending", ending);
}

fn package(its: &Those) -> extension::Package {
    let account = json!({
        "authorize": "https://docs.invalid/authorize", "token": "https://docs.invalid/token",
        "client": "c1", "hosts": {"docs.invalid": "Bearer"},
    });
    let ours = json!({"api": 11, "name": "Docs", "account": account});
    let manifest = json!({"extensions": {"tools.meh": ours}});
    let code = its.named("code");
    let mut package = extension::Package::new(manifest.to_string(), code.as_str());
    let servers = json!({"mcpServers": {"docs": {"type": "http", "url": "https://docs.invalid"}}});
    let servers = servers.to_string().into();
    package.files.insert(extension::SERVERS.to_owned(), servers);
    package
}

fn is_on(its: &Those) -> String {
    its.named("own:on")
}

fn connectors(db: &Connection, its: &Those) {
    let connector = connector(its);
    let mut state = State::default();
    let kept = extension::InstalledExtension::without_files(&package(its));
    state.extensions.insert(is_on(its), kept);
    let of_extension = ServerConfig::from_service(&state, is_on(its).parse().unwrap()).unwrap();
    for serving in [
        ServerConfig::from_connector(its.connector, &connector),
        of_extension,
    ] {
        let key = serving.key();
        let service = json!({"key": key, "tried": {}, "spoke": "null"});
        add(db, "services", service);
        let learned = json!({"hello": {}, "tools": [], "looked_ms": 1});
        add(db, "learned", json!({"service": key, "learned": learned}));
    }
    let tools = json!({
        "connector": its.connector, "server": connector.server.mark(), "sum": "s",
        "tools": {"sum": "s", "tools": []},
    });
    add(db, "connector_tools", tools);
}

fn threads(db: &Connection, its: &Those) {
    let mut summary = summary(its.profile);
    summary.pinned = true;
    let listed = Listed::new(its.device, its.project, summary);
    add(db, "threads", json!({"id": its.thread, "listed": listed}));
    let trail = json!({"seq": 5, "answer": "It works now."});
    add(db, "trails", json!({"thread": its.thread, "trail": trail}));
    let held = HeldMessage {
        id: MessageId::made_at(its.number + 6),
        thread: its.thread,
        at_ms: 6,
        content: vec![Block::text("Wait for me")],
        seen: None,
        edits: Default::default(),
        by: Some(its.device),
        from: None,
        artifact: None,
        asked_by: None,
        saw: Default::default(),
        paused_there: Default::default(),
        not_sent: None,
        why: None,
        is_reworded: false,
        was_an_answer: false,
        reply_to: None,
    };
    add(
        db,
        "held_messages",
        json!({"id": held.id, "thread": its.thread, "at_ms": 6, "message": held}),
    );
    let file = "INSERT INTO held_files (id, message, mime, bytes) VALUES (?1, ?2, ?3, x'00')";
    let of = (its.named("file"), held.id.to_string(), "image/png");
    db.execute(file, of).unwrap();
    let id = its.named("news");
    let is = json!({
        "id": id, "thread": its.thread, "at_ms": 1, "came_ms": 1,
        "what": {"is": "needs_you", "text": "Which?"},
    });
    let news = json!({
        "id": id, "thread": its.thread, "at_ms": 1, "is_read": 0,
        "row": {"is": is, "rang": true},
    });
    add(db, "notifications", news);
    let id = PermissionId::made_at(its.number + 7);
    let request = json!({
        "id": id, "thread": its.thread, "call": "1", "action": "rename_device", "values": {},
        "subject": "it", "scopes": ["admin"], "format": 1, "title": "Rename it",
        "doing": "Renaming it", "done": "You renamed it", "declined": "You didn't rename it",
        "asked_ms": 1, "trouble": null, "revision": 0, "is_unanswered": true, "is_replaced": false,
        "progress": {"is": "waiting"},
    });
    let row = json!({
        "id": id, "thread": its.thread, "call": "1", "is_open": 1, "request": request,
    });
    add(db, "permissions", row);
    let package = Package::new("{}", its.named("asked"));
    let keep = "INSERT INTO permission_files (permission, kind, mark, content)
                VALUES (?1, 'extension', ?2, ?3)";
    let row = (id.to_string(), package.mark(), json!(package).to_string());
    db.execute(keep, (row.0, row.1, row.2.into_bytes()))
        .unwrap();
    let look = json!({
        "id": its.number, "thread": its.thread, "repository": "acme/tools", "at_ms": 1,
        "counts_for_thread": 1,
    });
    add(db, "repository_looks", look);
    let awaited = json!({"thread": its.thread, "whose": its.connector});
    add(db, "awaited_sign_ins", awaited);
    let message = json!({
        "number": its.number, "thread": its.thread, "id": held.id, "can_lift": 1,
    });
    add(db, "client_messages", message);
    let repeated = json!({"thread": its.thread, "call": "2", "permission": id});
    add(db, "repeated_calls", repeated);
    add(db, "subthreads", json!({"thread": its.thread}));
    let was_deleted = ThreadId::made_at(its.number + 5);
    let deletion = json!({"thread": was_deleted, "worker": its.device});
    add(db, "deletions", deletion);
}

fn usage(db: &Connection, its: &Those) {
    let ledger = its.named("ledger");
    let from = json!({"id": its.number, "worker": its.device, "ledger": ledger, "had": 1});
    add(db, "used_from", from);
    let used = json!({
        "ended_ms": 9, "thread": its.thread, "seq": 5, "model": "big", "chose": "big",
        "source": its.number, "project": its.project, "profile": its.profile, "began_ms": 1,
        "ended": "finished", "input": 1, "output": 1, "cache_read": 0, "cache_write": 0,
    });
    add(db, "used", used);
    let turn = json!({
        "number": 1, "thread": its.thread, "seq": 5, "project": its.project,
        "profile": its.profile, "choice": {"model": "big", "effort": null}, "began_ms": 1,
        "ended_ms": 9, "end": "finished", "usage": {"all": {
            "input": 1, "output": 1, "cache_read": 0, "cache_write": 0,
        }},
    });
    let exporting = json!({"thread": its.thread, "seq": 5, "ended_ms": now_ms(), "turn": turn});
    add(db, "exporting", exporting);
    let reading = json!({
        "profile": its.profile, "limit": "all", "window": "5h", "as_of_ms": 7,
        "used_percent": 29.5,
    });
    add(db, "readings", reading);
    add(
        db,
        "quotas",
        json!({"profile": its.profile, "readings": []}),
    );
}

fn spaces(db: &Connection, its: &Those) {
    let deleted = SpaceId::made_at(its.number + 50);
    for (space, thread) in [(its.space, 60), (deleted, 70)] {
        let of_space = json!({
            "id": space, "thread_id": ThreadId::made_at(its.number + thread),
            "group": null, "owner_device_id": its.device, "name": its.named("Launch"),
            "icon": "{}", "linked_projects": json!([its.project]).to_string(),
            "inputs_rev": 1, "has_begun": true, "unavailable": false,
        });
        add(db, "spaces", of_space);
    }
    let space = its.space;
    let brief = json!({"space_id": space, "content_hash": "h", "text": "Ship it"});
    add(db, "space_briefs", brief);
    let snapshot = json!({
        "space_id": space, "content_hash": "h", "owner_device_id": its.device,
        "observed_at_ms": 1, "oversized": false, "text": "Fridays",
    });
    add(db, "space_memory_snapshots", snapshot);
    let deletion = json!({"space_id": deleted, "owner_device_id": its.device});
    add(db, "space_deletions", deletion);
}

fn devices(db: &Connection, its: &Those) {
    let info = json!(meh_link::api::WorkerInfo::default());
    add(db, "workers", json!({"id": its.device, "info": info}));
    let info = json!(meh_link::api::AppInfo::default());
    add(db, "apps", json!({"id": its.device, "info": info}));
    let models = json!({
        "worker": its.device, "profile": its.profile, "agent": "1.0.0", "as_of_ms": 7,
        "models": [],
    });
    add(db, "models", models);
    let measured = json!({
        "worker": its.device, "load": meh_link::system_load::SystemLoad::default(), "memory": {},
        "disk": {}, "cpu": {}, "own": meh_link::storage_usage::HostStorage::default(),
    });
    add(db, "measured", measured);
    let moment = json!({
        "worker": its.device, "at_ms": 1, "cpu_percent": 1, "memory_bytes": 1,
        "threads_bytes": 1, "threads_cpu_percent": 1,
    });
    add(db, "moments", moment);
    let line = json!({"at_ms": 5, "device": its.device, "what": "paired"});
    add(db, "audit", line);
}

fn insert_value(db: &Connection, kind: ValueKind, id: impl ToString, value: Value) {
    let row = json!({"kind": kind.name(), "id": id.to_string(), "held": value.to_string()});
    add(db, "kept", row);
}

fn artifacts(db: &Connection, its: &Those) {
    let artifact = meh_proto::id::ArtifactId::made_at(its.number + 20);
    let hash = "a".repeat(64);
    add(
        db,
        "artifacts",
        json!({
            "id": artifact,
            "kind": "widget",
            "scope_kind": "thread",
            "scope_id": its.thread,
            "name": "Board",
            "icon": "box",
            "latest_version": 1,
            "state_schema_version": 1,
            "state_rev": 1,
            "created_by": its.thread,
            "idempotency_key": "k1",
            "created_at_ms": 1,
            "updated_at_ms": 1,
            "archived_at_ms": null,
        }),
    );
    add(
        db,
        "artifact_versions",
        json!({
            "artifact_id": artifact,
            "version": 1,
            "files_manifest_json": {
                "index.html": {"hash": hash, "mime": "text/html", "bytes": 12}
            },
            "state_schema_version": 1,
            "state_checkpoint_hash": hash,
            "note": "initial",
            "created_at_ms": 1,
        }),
    );
    add(
        db,
        "artifact_state",
        json!({
            "artifact_id": artifact,
            "state_rev": 1,
            "state_schema_version": 1,
            "state_json": {"count": 1},
        }),
    );
    add(
        db,
        "artifact_receipts",
        json!({
            "artifact_id": artifact,
            "operation_id": "op-1",
            "seq": 1,
            "outcome_json": {"state_rev": 1, "state_schema_version": 1},
        }),
    );
    add(
        db,
        "artifact_diagnostics",
        json!({
            "seq": its.number,
            "artifact_id": artifact,
            "version": 1,
            "message": "oops",
            "source": "index.html",
            "line": 3,
            "at_ms": 1,
        }),
    );
    add(
        db,
        "artifact_extension_notes",
        json!({
            "artifact_id": artifact,
            "extension_id": is_on(its),
            "value_json": {"url": "https://docs.invalid/s/abc"},
        }),
    );
}

fn automations(db: &Connection, its: &Those) {
    let automation = meh_proto::id::AutomationId::made_at(its.number + 30);
    let run = meh_proto::id::AutomationRunId::made_at(its.number + 31);
    let definition = json!({
        "name": its.named("Check"),
        "prompt": "Check CI status",
        "schedule": {"kind": "interval", "every_ms": 3_600_000},
        "active_hours": null,
        "envelope": {
            "min_interval_ms": 3_600_000,
            "active_hours": null,
            "timezone": "UTC",
            "profile": its.profile,
            "model": null,
            "effort": null,
            "on": {"on": "computer", "id": its.device},
            "target_project": its.project,
            "allow_pay_per_use": false,
            "report_mode": "quiet_unless_findings",
        },
        "created_by": "user",
        "enabled": false,
        "paused_reason": "user",
        "paused_error": null,
    });
    let progress = json!({
        "consecutive_failures": 0,
        "last_started_at_ms": 1,
        "last_finished_at_ms": 2,
        "last_status": "quiet",
        "last_summary": null,
        "state_json": {"cursor": 1},
        "created_at_ms": 1,
        "updated_at_ms": 2,
    });
    add(
        db,
        "automations",
        json!({
            "id": automation,
            "owner_kind": "space",
            "owner_id": its.space,
            "next_run_ms": null,
            "definition_rev": 1,
            "definition_json": definition,
            "progress_json": progress,
        }),
    );
    add(
        db,
        "automation_runs",
        json!({
            "id": run,
            "automation_id": automation,
            "thread_id": its.thread,
            "worker_device_id": its.device,
            "scheduled_for_ms": 1,
            "started_at_ms": 1,
            "finished_at_ms": 2,
            "lifecycle": "finished",
            "status": "quiet",
            "summary": "All clear",
            "error": null,
            "reviewed_at_ms": null,
            "promoted_at_ms": null,
        }),
    );
}

fn seed_stored_values(db: &Connection, its: &Those) {
    let Those {
        device,
        project,
        profile,
        connector,
        thread,
        ..
    } = *its;
    let (now, before) = (now_ms(), DeviceId::made_at(its.number + 5));
    let (which, set, _) = a_set(its);
    let site = ["linear.app", "notion.com"][its.number as usize - 1];
    let pr = json!({
        "number": 1, "url": "u", "title": "t", "branch": "b", "state": "open", "checks": [],
        "reviews": [], "comments": [], "mergeable": "yes", "changes_requested": false,
    });
    let receipt = json!({"number": 1, "given": "it", "shown": null});
    let starting = ThreadId::made_at(its.number + 7);
    let starts = json!({
        "start": {
            "id": starting, "on": Where::Anywhere, "project": project, "profile": profile,
            "choice": {"model": "big", "effort": null}, "content": [],
        },
        "at_ms": 6, "on": device,
    });
    let push_key = PushKeyPair::generate().public();
    let question = QuestionId::made_at(its.number);
    let answer = json!([{"question": question, "answer": "Left", "by": device, "at_ms": now}]);
    for (kind, id, value) in [
        (ValueKind::BroughtBy, project.to_string(), json!(device)),
        (ValueKind::Build, which.to_owned(), set),
        (
            ValueKind::Click,
            ClickId::made_at(its.number).to_string(),
            json!({"by": device, "on": "m", "at_ms": now, "did": {"did": "changed"}}),
        ),
        (
            ValueKind::ConnectorKey,
            format!("connector/{connector}/KEY"),
            json!({"since_ms": 1, "from": "KEY", "on": device}),
        ),
        (
            ValueKind::ConnectorNetwork,
            connector.to_string(),
            json!({"origin": "https://mcp.acme.dev", "network": "internet"}),
        ),
        (ValueKind::FlaggedThrough, device.to_string(), json!(5)),
        (
            ValueKind::FoundAgent,
            its.named("agent"),
            json!({"version": "1.0.0", "mark": "", "at_ms": now}),
        ),
        (ValueKind::Handed, device.to_string(), json!({})),
        (ValueKind::HeldAnswer, thread.to_string(), answer),
        (
            ValueKind::Icon,
            site.to_owned(),
            json!({"is": null, "as_of_ms": now}),
        ),
        (
            ValueKind::LeftoverAgents,
            device.to_string(),
            json!(BTreeMap::from([(Harness::IN_MEH[0], json!({}))])),
        ),
        (
            ValueKind::Raised,
            its.number.to_string(),
            json!({"about": "copy", "goes_on": true, "is_read": false,
                "flag": {"title": "A damaged copy", "on": device, "thread": thread}}),
        ),
        (ValueKind::MadeOn, project.to_string(), json!(device)),
        (
            ValueKind::PendingProjectIcon,
            its.pending_project.to_string(),
            json!(true),
        ),
        (
            ValueKind::Placed,
            thread.to_string(),
            json!({"on": device, "at_ms": now, "parent": thread}),
        ),
        (
            ValueKind::ProjectIcon,
            project.to_string(),
            json!({"png": "aGk=", "icon": {"sum": "a", "fades_on_dark": false, "fades_on_light": false}}),
        ),
        (
            ValueKind::PullRequest,
            format!("acme/api#{}", its.number),
            json!({"is": pr, "as_of_ms": 1, "mark": "m"}),
        ),
        (
            ValueKind::ProviderModels,
            its.key.to_string(),
            json!({"models": [], "as_of_ms": now}),
        ),
        (
            ValueKind::PushRegistration,
            device.to_string(),
            json!({"token": "t", "pass": "p", "key": push_key, "sandbox": true}),
        ),
        (ValueKind::ReadUpto, thread.to_string(), json!(5)),
        (ValueKind::Receipt, device.to_string(), receipt),
        (
            ValueKind::Rings,
            device.to_string(),
            json!({"needs_you": true, "finished": true}),
        ),
        (ValueKind::Replaced, before.to_string(), json!(device)),
        (ValueKind::SignedOut, connector.to_string(), json!(1)),
        (ValueKind::SignedOutAccount, is_on(its), json!(1)),
        (
            ValueKind::SkillsBrought,
            format!("{project}/{profile}"),
            json!([{"name": "look", "about": ""}]),
        ),
        (
            ValueKind::SkillsBrought,
            format!("{project}/{profile}/{device}"),
            json!([{"name": "uncommitted:mine", "about": ""}]),
        ),
        (ValueKind::Starting, starting.to_string(), json!(starts)),
        (ValueKind::Repository, its.named("acme/tools"), json!({})),
        (ValueKind::SkillSource, its.named("acme/skills"), json!({})),
        (
            ValueKind::ExtensionCatalog,
            its.named("acme/tools"),
            json!({}),
        ),
        (
            ValueKind::StillOpen,
            connector.to_string(),
            json!({"1": null}),
        ),
        (
            ValueKind::SpaceIcon,
            its.space.to_string(),
            json!({"png": "aGk=", "icon": {"sum": "a", "fades_on_dark": false, "fades_on_light": false}}),
        ),
        (ValueKind::StillOpenAccount, is_on(its), json!({"1": null})),
        (
            ValueKind::Changed,
            thread.to_string(),
            json!([{"to": {"do": "pin", "pinned": true}, "at_ms": now}]),
        ),
        (
            ValueKind::WaitingCommand,
            format!("{} {{\"npm\":\"acme\"}}", its.named("command")),
            json!({"version": "1.2.3", "get": {}}),
        ),
        (
            ValueKind::Wanted,
            thread.to_string(),
            json!({"archived": "by_hand", "at_ms": now}),
        ),
    ] {
        insert_value(db, kind, id, value);
    }
}
