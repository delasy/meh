use super::fixtures::{Scenario, build};
use meh_link::{
    api::{
        DerivedStates, Index, News, ThreadNews,
        threads::{HeldMessage, NotSent, There},
    },
    pairing::DeviceKind,
    shared::State,
};
use meh_proto::{
    compact_events::Turn,
    compat_serde::lenient,
    event::{Archived, Event, EventKind, samples::every_kind},
    extension::InstalledExtension,
    id::{ArtifactId, KeyId, MessageId, ThreadId},
    profile::Harness,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const LATER: &str = "from_later";

fn is_a_word(text: &str) -> bool {
    let is_one = |it: char| it.is_ascii_lowercase() || it.is_ascii_digit() || it == '_';
    text.starts_with(|first: char| first.is_ascii_lowercase()) && text.chars().all(is_one)
}

fn words_in(value: &Value, path: &str, found: &mut Vec<String>) {
    match value {
        Value::String(text) if is_a_word(text) => found.push(path.to_owned()),
        Value::Array(all) => {
            for (at, one) in all.iter().enumerate() {
                words_in(one, &format!("{path}/{at}"), found);
            }
        }
        Value::Object(all) => {
            for (key, one) in all {
                let key = key.replace('~', "~0").replace('/', "~1");
                words_in(one, &format!("{path}/{key}"), found);
            }
        }
        _ => {}
    }
}

fn each_from_later(value: &Value) -> impl Iterator<Item = (String, Value)> {
    let mut found = vec![];
    words_in(value, "", &mut found);
    assert!(!found.is_empty());
    found.into_iter().map(move |path| {
        let mut later = value.clone();
        *later.pointer_mut(&path).unwrap() = LATER.into();
        (path, later)
    })
}

fn is_full(name: &str, its: &impl Serialize) {
    let its = serde_json::to_value(its).unwrap();
    let is_empty = its.is_null() || its == json!([]) || its == json!({}) || its == json!(false);
    assert!(
        !is_empty,
        "put something in `{name}`, so it's looked at too"
    );
}

macro_rules! are_full {
    ($all:expr, $type:ident { $($field:ident),* $(; but $($not:ident),*)? }) => {
        let $type { $($field,)* $($($not: _,)*)? } = $all;
        $(is_full(stringify!($field), $field);)*
    };
}

fn fills(into: &mut Value, with: Value) {
    match (into, with) {
        (Value::Object(all), Value::Object(with)) => {
            for (key, one) in with {
                fills(all.entry(key).or_insert(Value::Null), one);
            }
        }
        (into, with) => *into = with,
    }
}

fn a_summary_with_everything(of: &Value) -> Value {
    let mut summary: meh_proto::thread::Summary = serde_json::from_value(of.clone()).unwrap();
    let mut all = of.clone();
    for kind in every_kind() {
        let seq = summary.seq + 1;
        if summary
            .apply(&Event {
                seq,
                at_ms: seq,
                kind,
            })
            .is_err()
        {
            continue;
        }
        let now = serde_json::to_value(&summary).unwrap();
        for (key, one) in now.as_object().unwrap() {
            let is_said = !one.is_null() && *one != json!([]) && *one != json!(false);
            if is_said {
                all[key] = one.clone();
            }
        }
    }
    let pr = all["pr"].clone();
    assert!(pr.is_object());
    all["earlier_prs"] = json!([pr]);
    all["archived"] = json!(Archived::ByHand);
    all
}

fn facts_of_all() -> Value {
    let mut state = State::default();
    let brings = |name| {
        (
            String::from(name),
            InstalledExtension::without_files(&meh_bundle::package(name)),
        )
    };
    let all = ["pi", "ios-simulator", "openrouter", "sentry"].map(brings);
    state.extensions.extend(all);
    state.only_facts();
    json!(state.extension_facts)
}

fn index_with_everything() -> Index {
    let index = build(Scenario::SignIns, DeviceKind::App).index;
    let (thread, listed) = index
        .threads
        .iter()
        .find(|(_, it)| it.summary.pr.is_some())
        .unwrap();
    let (thread, worker) = (thread.to_string(), listed.worker.to_string());
    let connector = index.state.connectors.keys().next().unwrap().to_string();
    let profile = listed.summary.profile.to_string();
    let key = KeyId::made_at(1).to_string();
    let summary = a_summary_with_everything(&serde_json::to_value(&listed.summary).unwrap());
    let project = listed.target.project().unwrap().to_string();
    let [message, other] = [1, 2].map(MessageId::made_at);
    let (question, starting) = (summary["question"].clone(), ThreadId::made_at(5));
    let state = json!({
        "way_in": {"type": "nothing"}, "can": [{"type": "sign_in"}], "leads_to": {"type": "host", "is": "x.dev"},
    });
    let device = json!({"since_ms": 1, "why": "copied_key"});
    let screen = json!({"by": "browser", "id": "preview"});
    let thing =
        json!({"at": "3.0", "at_ms": 1, "kind": "page", "title": "Docs", "url": "https://x.dev"});
    let mut all = serde_json::to_value(&index).unwrap();
    let agent = serde_json::to_value(Harness::IN_MEH[0]).unwrap();
    let agent = agent.as_str().unwrap();
    let start = json!({
        "id": starting, "on": {"on": "computer", "id": worker}, "project": project,
        "profile": profile, "choice": {"model": "Opus"}, "content": [{"type": "text", "text": "Hi"}],
    });
    fills(
        &mut all,
        json!({
            "threads": {&thread: {
                "summary": summary,
                "there": {
                    "held": {"by": "limit", "most": 1, "ahead": 2}, "is_stale": true,
                    "left": [{"id": "1", "name": "Vite"}],
                    "branch": "meh/It", "pushed": {"commit": "A1", "turn": 1},
                    "also_pushed": [{"branch": "Two", "commit": "B2", "turn": 1}],
                    "screens": [screen],
                },
                "whats_new": {"upto": 3, "things": [thing], "screens": [screen], "tried": 1},
                "status": {"is": "needs_you", "does": "asks"},
            }},
            "workers": {&worker: {
                "own_sign_ins": {agent: "nobody"}, "sandboxes": {"is": "ready"}, "extensions": {"X": {
                    "works": {"type": "missing", "what": "Node"}, "check": {"type": "running"},
                }},
            }},
            "apps": {&worker: {"online": true, "system": "mac"}},
            "updates": {&worker: {
                "is": {"step": "failed", "version": "1.0", "how": "not_sent", "why": "No",
                       "again": {"when": "within_a_day"}, "at_ms": 1},
                "can": {"do": "update"},
            }},
            "has_nightlies": true,
            "underway": [{"of": {"kind": "device", "device": &worker}, "is": {"stage": "waits"}}],
            "newest_agents": {agent: {"version": "1.0"}},
            "agent_sign_ins": {&profile: {"run": 1, "device": worker, "harness": agent,
                "terminal": "sign-in-1",
                "is": {"stage": "open", "url": "https://x.dev", "code": "AB12-CD34"}}},
            "icons": {"X": {"sum": "A1"}},
            "connector_tools": {&connector: "A1"},
            "connectors": {&connector: state}, "services": {"X": state},
            "work": {"icons/X": {"since_ms": 1}},
            "questions": [{"device": worker, "about": "copied_key", "since_ms": 1, "answers": ["remove"]}],
            "waiting": [{"device": worker, "name": "Studio", "since_ms": 1}],
            "may_answer": [worker], "holds_messages": true,
            "held_messages": {&thread: [
                {"id": message, "thread": thread, "at_ms": 1, "content": [], "why": "asked"},
                {"id": other, "thread": thread, "at_ms": 1,
                 "content": [{"type": "text", "text": "Hi"}]},
            ]},
            "held_answers": {&thread: [{"question": question, "answer": "Yes", "by": worker, "at_ms": 1}]},
            "starting": {starting.to_string(): {"start": start, "at_ms": 1}},
            "states": {"extensions": {"coverage": {
                "on": {&worker: {
                    "is": "ready", "check": {"type": "running"},
                    "setting_up": {"thread": thread, "is": "working"},
                }},
                "runs_on": {"type": "every"}, "needs_setup": true,
            }}, "tags": {"X": {"name": "X", "icon": "tag", "on": [worker], "by_itself": [worker], "is_offered": true}}},
            "state": {
                "devices": {&worker: {"suspended": device, "concerns": {"outdated": 1}}},
                "extensions": {"coverage": {"manifest": "{}", "service": {"name": "X", "url": "X"}}},
                "destinations": {"coverage": {"label": "X", "dsn": "X", "since_ms": 1}},
                "runs_on": {"coverage": {"type": "tag", "tag": "X"}}, "extensions_off": ["coverage"], "agents_wanted": ["coverage"], "extensions_gone": {"coverage": {"ms": 1, "count": 1, "device": worker}},
                "accounts": {"coverage": {"since_ms": 1}}, "pages_pinned": {"coverage": true},
                "newer_commands": {"gh": {"version": "1.2.3", "get": {"linux-x64": {"url": "X", "sha256": "X", "file": "X"}}}},
                "habitat": "sandbox", "install": "67e55044-10b1-426f-9247-bb680e5fe0c8", "no_updates": true, "channel": "nightly",
                "export": {"to": {"type": "sentry", "dsn": "X"}, "since_ms": 1},
            },
        }),
    );
    all["newest_commands"] = json!({"gh": "1.2.4"});
    all["drawings"] = json!({"X": "A1"});
    all["views"] = json!([{"extension": "changes", "in": "thread", "name": "X", "icon": "diff",
        "picture": "A1", "from": "A1", "opens": ["change"]}]);
    all["state"]["asked_skills"] = json!({"acme/skills": {"X": {"at_ms": 1}}});
    all["state"]["options_on"] = json!({"coverage": ["X"]});
    all["state"]["named_pages_pinned"] = json!({"coverage": {"traces": true}});
    all["state"]["artifacts_pinned"] = json!({ArtifactId::made_at(1).to_string(): true});
    all["state"]["prompt_projects"] = json!({
        "coverage": {"installation": "1-0", "account_since_ms": 1, "sources": {"S": project}},
    });
    all["state"]["extensions_used_in"] = json!({"coverage": {"chats": false}});
    all["state"]["keys"] = json!({key: {"models": ["X"], "off": [profile]}});
    all["state"]["words"] = json!({"X": {"heard_as": ["X"]}});
    all["state"]["no_push_relay"] = json!(true);
    all["state"]["no_basic_telemetry"] = json!(true);
    all["can_share"] = json!(true);
    all["extension_catalogs"] = json!("X");
    all["state"]["extension_repositories"] = json!({"acme/tools": {}});
    all["panels_opened"] = json!(["terminal"]);
    all["thread_order"] = json!({"pinned": [&thread], "spaces": [ThreadId::made_at(6)]});
    all["pages_unread"] = json!({"account:coverage": {"tone": "warn"}});
    all["permissions"] = json!({meh_proto::id::PermissionId::made_at(1).to_string(): {
        "thread": ThreadId::made_at(1), "state": "waiting", "scopes": ["admin"], "format": 1,
        "title": "X", "says": "X", "trouble": "X", "where_to_answer": "X", "asked_ms": 1,
    }});
    all["awaited_sign_ins"] = json!({ThreadId::made_at(1).to_string(): [{
        "whose": meh_link::shared::ToolOwner::Connector(meh_proto::id::ConnectorId::made_at(1)),
        "permission": meh_proto::id::PermissionId::made_at(1),
        "needs": "sign_in",
    }]});
    let space = meh_proto::id::SpaceId::made_at(1).to_string();
    all["spaces"] = json!({&space: {
        "thread_id": ThreadId::made_at(6), "owner_device_id": worker, "name": "X", "group": "X",
        "icon": {"glyph": "house", "label": "X"}, "linked_projects": [project], "inputs_rev": 1,
        "has_begun": true, "unavailable": true, "deleting": true,
        "memory_hash": "A1", "files_rev": 1,
    }});
    all["state"]["spaces"] = json!({&space: {"name": "X", "group": "X"}});
    all["last_here"] = json!({"thread": ThreadId::made_at(1), "device": meh_proto::id::DeviceId::made_at(1), "at_ms": 1});
    all["slow_move"] =
        json!({"to": meh_proto::id::DeviceId::made_at(1), "name": "X", "since_ms": 1});
    let artifact = meh_proto::id::ArtifactId::made_at(1).to_string();
    all["artifacts"] = json!({&artifact: {
        "id": &artifact, "kind": "widget", "scope": {"kind": "thread", "id": ThreadId::made_at(1)},
        "name": "X", "icon": "box", "latest_version": 1, "state_schema_version": 1,
        "state_rev": 1, "has_errors": true, "created_at_ms": 1, "updated_at_ms": 1,
        "archived_at_ms": 2,
    }});
    let automation = meh_proto::id::AutomationId::made_at(1).to_string();
    let run = meh_proto::id::AutomationRunId::made_at(2).to_string();
    all["automations"] = json!({&automation: {
        "id": &automation, "owner": {"space": &space}, "name": "X", "enabled": true,
        "paused_reason": "user", "paused_error": "X",
        "schedule": {"kind": "interval", "every_ms": 3_600_000},
        "timezone": "UTC", "active_hours": {"start_minute": 540, "end_minute": 1080, "days": [1]},
        "min_interval_ms": 3_600_000, "target_project": &project,
        "on": {"on": "computer", "id": &worker}, "profile": &profile,
        "model": "Opus", "effort": "high", "allow_pay_per_use": true,
        "report_mode": "quiet_unless_findings", "next_run_ms": 10, "definition_rev": 1,
        "consecutive_failures": 1, "last_started_at_ms": 1, "last_status": "reported",
        "active_run": &run,
    }});
    all["automation_findings"] = json!({&run: {
        "id": &run, "automation_id": &automation, "automation_name": "X",
        "owner": {"space": &space}, "thread_id": &thread, "status": "reported",
        "summary": "X", "error": "X", "scheduled_for_ms": 1, "started_at_ms": 2,
        "finished_at_ms": 3, "promoted_at_ms": 4,
    }});
    all["threads"][&thread]["automation"] = json!({
        "id": &automation, "run": &run, "owner": {"space": &space}, "promoted": true,
    });
    all["knows_chats"] = json!(true);
    all["knows_extensions"] = json!(meh_proto::extension::API);
    all["state"]["extension_facts"] = facts_of_all();
    let read: Index = serde_json::from_value(all).unwrap();
    are_full!(
        &read,
        Index {
            knows_chats,
            state,
            threads,
            spaces,
            artifacts,
            automations,
            automation_findings,
            workers,
            quotas,
            sign_ins,
            apps,
            loads,
            prs,
            github,
            skill_sources,
            extension_catalogs,
            updates,
            underway,
            has_nightlies,
            can_share,
            notifications,
            last_here,
            newest_agents,
            newest_commands,
            icons,
            drawings,
            views,
            panels_opened,
            thread_order,
            pages_unread,
            models,
            agent_sign_ins,
            connector_tools,
            connectors,
            services,
            todos,
            states,
            work,
            questions,
            waiting,
            may_answer,
            holds_messages,
            held_messages,
            held_answers,
            permissions,
            awaited_sign_ins,
            starting,
            slow_move,
            knows_extensions
        }
    );
    are_full!(
        state,
        State {
            devices,
            projects,
            chats,
            spaces,
            profiles,
            keys,
            connectors,
            diagnostics,
            habitat,
            export,
            no_updates,
            no_push_relay,
            no_basic_telemetry,
            channel,
            advanced,
            runs_on,
            extensions_used_in,
            extensions_off,
            extensions,
            extension_facts,
            extensions_gone,
            agents_wanted,
            accounts,
            destinations,
            pages_pinned,
            named_pages_pinned,
            artifacts_pinned,
            options_on,
            prompt_projects,
            skills,
            asked_skills,
            extension_repositories,
            newer_commands,
            words,
            install;
            but off_only_here
        }
    );
    are_full!(
        states.as_ref().unwrap(),
        DerivedStates {
            devices,
            profiles,
            extensions,
            tags
        }
    );
    let there = &threads[&thread.parse::<ThreadId>().unwrap()].there;
    are_full!(there, There { is_stale, left, branch, pushed, also_pushed, screens; but held, newest });
    read
}

#[test]
fn a_value_from_a_later_version_costs_an_app_nothing_but_itself() {
    let index = index_with_everything();
    let is_archived = |index: &Index| {
        let its = index.threads.values();
        its.filter(|its| its.summary.archived.is_some()).count()
    };
    for (path, later) in each_from_later(&serde_json::to_value(&index).unwrap()) {
        let read = lenient(|| serde_json::from_value::<Index>(later));
        let read = read.unwrap_or_else(|error| panic!("{path}: {error}"));
        assert!(read.threads.keys().eq(index.threads.keys()), "{path}");
        assert!(read.workers.keys().eq(index.workers.keys()), "{path}");
        let (now, was) = (&read.state.devices, &index.state.devices);
        assert!(now.keys().eq(was.keys()), "{path}");
        assert_eq!(is_archived(&read), is_archived(&index), "{path}");
    }
}

#[test]
fn whoever_acts_on_the_settings_refuses_them_rather_than_miss_a_part() {
    let state = serde_json::to_value(index_with_everything().state).unwrap();
    let has_its_own_answer = |path: &str| {
        ["/export/to/", "/habitat"]
            .iter()
            .any(|its| path.starts_with(its))
            || path.ends_with("/suspended/why")
    };
    let mut missed = vec![];
    for (path, later) in each_from_later(&state).filter(|(path, _)| !has_its_own_answer(path)) {
        let read = serde_json::from_value::<State>(later.clone());
        if read.is_ok_and(|read| serde_json::to_value(read).unwrap() != later) {
            missed.push(path);
        }
    }
    assert_eq!(missed, [""; 0]);
}

#[test]
fn one_waiting_message_that_cant_be_read_doesnt_hide_the_others() {
    let index = index_with_everything();
    let (thread, messages) = index.held_messages.into_iter().next().unwrap();
    let first = messages[0].id;
    let mut news = serde_json::to_value(News::HeldMessages { thread, messages }).unwrap();
    news["messages"][1]["content"][0]["type"] = LATER.into();
    let News::HeldMessages { messages, .. } = lenient(|| serde_json::from_value(news)).unwrap()
    else {
        panic!("it's about messages");
    };
    let left: Vec<_> = messages.into_iter().map(|its| its.id).collect();
    assert_eq!(left, [first]);
}

#[test]
fn why_a_message_wasnt_sent_is_never_taken_for_one_that_may_go() {
    let message = json!({
        "id": MessageId::made_at(1), "thread": ThreadId::made_at(1), "at_ms": 1, "content": [],
        "why": {LATER: "No"},
    });
    let read = || HeldMessage::deserialize(&message);
    assert!(read().is_err());
    assert_eq!(lenient(read).unwrap().why, Some(NotSent::Unknown));
}

#[test]
fn an_event_that_cant_be_read_keeps_its_place() {
    for kind in every_kind() {
        let event = Event {
            seq: 1,
            at_ms: 9,
            kind,
        };
        let said = serde_json::to_value(&event).unwrap();
        let fields = said.as_object().unwrap().keys();
        let others = fields.filter(|name| !["seq", "at_ms", "last"].contains(&name.as_str()));
        for name in others {
            let mut later = said.clone();
            later[name] = match name.as_str() {
                "kind" => LATER.into(),
                _ => json!({LATER: true}),
            };
            let news = json!({"type": "event", "event": later});
            let Ok(ThreadNews::Event { event: read, .. }) =
                lenient(|| serde_json::from_value(news))
            else {
                panic!("{name} of {said}");
            };
            assert_eq!((read.seq, read.at_ms), (1, 9), "{name} of {said}");
            let turn = json!({"first": 1, "last": 2, "events": [later, said]});
            let turn: Turn = lenient(|| serde_json::from_value(turn)).unwrap();
            assert_eq!(turn.events, [read.clone(), event.clone()]);
            if name != "kind" {
                assert_eq!(read.last_seq(), event.last_seq(), "{name} of {said}");
            }
            let is_strict = serde_json::from_value::<Event>(later);
            let is_unknown = matches!(read.kind, EventKind::Unknown | EventKind::Skipped(_));
            assert!(is_unknown || is_strict.is_ok(), "{name} of {said}");
        }
    }
}

#[test]
fn space_summary_memory_hash_and_files_rev_are_backward_and_forward_compatible() {
    use meh_link::api::SpaceSummary;
    use meh_proto::id::DeviceId;

    let older_gateway = json!({
        "thread_id": ThreadId::made_at(1),
        "owner_device_id": DeviceId::made_at(2),
        "name": "Home",
        "inputs_rev": 1,
        "has_begun": true,
    });
    let summary: SpaceSummary = serde_json::from_value(older_gateway).unwrap();
    assert_eq!(summary.memory_hash, None);
    assert_eq!(summary.files_rev, 0);

    let encoded = serde_json::to_value(&summary).unwrap();
    assert!(
        encoded.get("memory_hash").is_none(),
        "None memory_hash should be omitted on the wire"
    );
    assert!(
        encoded.get("files_rev").is_none(),
        "zero files_rev should be omitted on the wire"
    );

    let newer_gateway = json!({
        "thread_id": ThreadId::made_at(1),
        "owner_device_id": DeviceId::made_at(2),
        "name": "Home",
        "inputs_rev": 1,
        "has_begun": true,
        "memory_hash": "deadbeef",
        "files_rev": 4,
        "future_field": {"nested": true},
    });
    let summary: SpaceSummary = lenient(|| serde_json::from_value(newer_gateway)).unwrap();
    assert_eq!(summary.memory_hash.as_deref(), Some("deadbeef"));
    assert_eq!(summary.files_rev, 4);
}

#[test]
fn automations_are_backward_and_forward_compatible() {
    use meh_link::api::{
        Scope,
        automations::{
            AutomationDetail, AutomationQuestion, AutomationQuestionKind, AutomationRun,
            AutomationSchedule, CreatedBy, PausedReason, ReportMode, RunLifecycle, RunStatus,
        },
        permissions::{FORMAT, MayApprove, PermissionRequest},
    };
    use meh_proto::id::{AutomationId, AutomationRunId, SpaceId};

    let mut old_gateway_index = serde_json::to_value(Index::default()).unwrap();
    let obj = old_gateway_index.as_object_mut().unwrap();
    obj.remove("automations");
    obj.remove("automation_findings");
    let decoded_old: Index = serde_json::from_value(old_gateway_index).unwrap();
    assert!(decoded_old.automations.is_empty());
    assert!(decoded_old.automation_findings.is_empty());
    assert!(!decoded_old.state.advanced.automations);
    let encoded_default = serde_json::to_value(&decoded_old).unwrap();
    assert!(encoded_default.get("automations").is_none());
    assert!(encoded_default.get("automation_findings").is_none());

    let aid = AutomationId::made_at(1);
    let rid = AutomationRunId::made_at(2);
    let space = SpaceId::made_at(3);
    let future_detail_json = json!({
        "id": aid,
        "owner": {"space": space},
        "definition_rev": 2,
        "next_run_ms": 1000,
        "definition": {
            "name": "Future Job",
            "prompt": "Run checks",
            "schedule": {"kind": LATER, "custom": 123},
            "envelope": {
                "min_interval_ms": 300_000,
                "timezone": "UTC",
                "on": {"on": "anywhere"},
                "report_mode": LATER,
                "future_field": true
            },
            "created_by": LATER,
            "enabled": false,
            "paused_reason": LATER,
            "future_def_field": "ok"
        },
        "progress": {
            "last_status": LATER,
            "future_progress_field": 42
        },
        "extra_root": {"nested": true}
    });
    let detail: AutomationDetail = lenient(|| serde_json::from_value(future_detail_json)).unwrap();
    assert_eq!(detail.definition.schedule, AutomationSchedule::Unknown);
    assert_eq!(detail.definition.envelope.report_mode, ReportMode::Unknown);
    assert_eq!(detail.definition.created_by, CreatedBy::Unknown);
    assert_eq!(detail.definition.paused_reason, Some(PausedReason::Unknown));
    assert_eq!(detail.progress.last_status, Some(RunStatus::Unknown));

    let future_run_json = json!({
        "id": rid,
        "automation_id": aid,
        "scheduled_for_ms": 10,
        "lifecycle": LATER,
        "status": LATER,
        "future_run_field": true
    });
    let run: AutomationRun = lenient(|| serde_json::from_value(future_run_json)).unwrap();
    assert_eq!(run.lifecycle, RunLifecycle::Unknown);
    assert_eq!(run.status, RunStatus::Unknown);

    let future_question_json = json!({
        "kind": {"kind": LATER},
        "owner": {"space": space},
        "name": "Job",
        "prompt": "Check",
        "schedule": {"kind": LATER},
        "envelope": {
            "min_interval_ms": 300_000,
            "timezone": "UTC",
            "on": {"on": "anywhere"},
            "report_mode": LATER
        },
        "future_q": 1
    });
    let question: AutomationQuestion =
        lenient(|| serde_json::from_value(future_question_json)).unwrap();
    assert_eq!(question.kind, AutomationQuestionKind::Unknown);
    assert_eq!(question.schedule, AutomationSchedule::Unknown);
    assert_eq!(question.envelope.report_mode, ReportMode::Unknown);

    let future_news = json!({
        "news": "automation",
        "automation": aid,
        "summary": {
            "id": aid,
            "owner": {"space": space},
            "name": "Job",
            "enabled": false,
            "paused_reason": LATER,
            "schedule": {"kind": LATER},
            "timezone": "UTC",
            "min_interval_ms": 300_000,
            "on": {"on": "anywhere"},
            "report_mode": LATER,
            "definition_rev": 1,
            "last_status": LATER
        }
    });
    let news: News = lenient(|| serde_json::from_value(future_news)).unwrap();
    assert!(matches!(news, News::Automation { automation, summary: Some(_) } if automation == aid));

    let future_finding_news = json!({
        "news": "automation_finding",
        "run": rid,
        "finding": {
            "id": rid,
            "automation_id": aid,
            "automation_name": "Job",
            "owner": {"space": space},
            "status": LATER,
            "scheduled_for_ms": 10,
            "future_finding_field": "ok"
        }
    });
    let finding_news: News = lenient(|| serde_json::from_value(future_finding_news)).unwrap();
    assert!(
        matches!(
            finding_news,
            News::AutomationFinding {
                run,
                finding: Some(ref f),
            } if run == rid && f.status == RunStatus::Unknown
        ),
        "News::AutomationFinding with unknown status must deserialize cleanly"
    );

    let old_get_index: meh_link::api::devices::GetIndex =
        serde_json::from_value(json!({})).unwrap();
    assert!(!old_get_index.knows_automations);
    let old_follow_news: meh_link::api::devices::FollowNews =
        serde_json::from_value(json!({})).unwrap();
    assert!(!old_follow_news.knows_automations);

    let listed_auto: meh_link::api::automations::ListedAutomation = serde_json::from_value(json!({
        "id": aid,
        "run": rid,
        "owner": {"space": space},
    }))
    .unwrap();
    assert!(!listed_auto.promoted);

    let perm: PermissionRequest = serde_json::from_value(json!({
        "thread": ThreadId::made_at(1),
        "state": "waiting",
        "scopes": ["admin"],
        "format": FORMAT + 1,
        "title": "Create automation",
        "says": "",
        "where_to_answer": "Answer on your computer",
        "asked_ms": 1,
    }))
    .unwrap();
    assert_eq!(perm.may_approve(|_| true), MayApprove::NeedsANewerApp);
    assert_eq!(
        perm.may_approve(|s| s == Scope::Operate),
        MayApprove::Elsewhere
    );
}
