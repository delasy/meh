use super::*;
use crate::{
    components::{
        extensions::{get_offers, get_package},
        spaces::tests::owned_by,
    },
    shared::api::{Software, listens},
    test_harness::{Bench, Laptop, Worker, summary, with_a_thread},
};
use axum::http::HeaderMap;
use futures_core::Stream as _;
use meh_link::{
    api::{
        Listed, SpaceSummary, ThreadOrder, Why,
        devices::BEFORE_CLIENTS_SAID,
        extensions::{GetExtensionPackage, GetOfferedExtensions},
        settings::Change,
        spaces,
    },
    system_load::SystemLoad,
};
use meh_proto::{
    extension::{Ours, Package},
    id::{ProfileId, ProjectId, SpaceId, ThreadId},
};
use std::pin::Pin;
use tokio::sync::watch;

#[test]
fn an_app_with_two_connections_is_online_until_both_are_gone() {
    let bench = Bench::new();
    let (gateway, app) = (&bench.gateway, Laptop::joins(&bench.gateway).id);
    let opens = || {
        let software = Software {
            release: "0.41.0".into(),
            number: None,
            system: "linux".into(),
        };
        OpenApp::new(gateway, app, software, true).unwrap()
    };
    let is_online = || gateway.index().apps[&app].online;
    let (first, again) = (opens(), opens());
    drop(first);
    assert!(is_online());
    drop(again);
    assert!(!is_online());
    let kept = bench.opened_again().index().apps[&app].clone();
    assert_eq!((kept.online, kept.system.as_str()), (false, "linux"));
}

#[test]
fn only_a_client_thats_there_counts_as_open() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let worker = Worker::joins(gateway, 2);
    for other in [worker.id, gateway.id(), DeviceId::made_at(8)] {
        assert!(OpenApp::new(gateway, other, Software::default(), true).is_none());
    }
    assert!(gateway.index().apps.is_empty());
}

#[tokio::test]
async fn a_worker_gets_only_whats_its_own() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let (worker, _, thread) = with_a_thread(&bench);
    let other = Worker::joins(gateway, 3);
    let app = Laptop::joins(gateway).id;
    let asks = async |device| {
        let caller = gateway.lets_in(device, &[Scope::Member]).unwrap();
        get_index(gateway.clone(), caller, GetIndex::OURS)
            .await
            .unwrap()
    };
    let mut whole = gateway.index();
    whole.state.only_facts();
    assert_eq!(asks(app).await, whole);
    let its = asks(worker).await;
    assert_eq!(its.threads.keys().collect::<Vec<_>>(), [&thread]);
    assert_eq!(its.workers.keys().collect::<Vec<_>>(), [&worker]);
    assert!(asks(other.id).await.threads.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_app_that_falls_behind_gets_all_of_it_again_after_a_pause() {
    let bench = Bench::new();
    let (gateway, app) = (&bench.gateway, Laptop::joins(&bench.gateway));
    let caller = gateway.lets_in(app.id, &[Scope::Member]).unwrap();
    let its = (gateway.clone(), caller, FollowNews::OURS);
    let (_stays, session) = watch::channel(());
    let headers = HeaderMap::new();
    let open = listens(its, session, &headers, follow_news);
    let mut said = open.await.unwrap().into_body().into_data_stream();
    let mut wholes = vec![];
    while wholes.len() < 3 {
        let next = std::future::poll_fn(|context| Pin::new(&mut said).poll_next(context));
        let said = meh_testing::soon(next).await.unwrap().unwrap();
        if String::from_utf8_lossy(&said).contains("\"index\"") {
            wholes.push(Instant::now());
            for _ in 0..3000 {
                let worker = gateway.id();
                let load = SystemLoad::default();
                gateway.core().view().show(News::Load { worker, load });
            }
        }
    }
    for two in wholes.windows(2) {
        assert!(two[1] - two[0] >= BETWEEN_WHOLE_INDEXES);
    }
}

#[tokio::test]
async fn an_older_app_never_gets_the_two_it_brings_itself() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let app = Laptop::joins(gateway).id;
    for asks_for_views in [true, false] {
        let caller = gateway.lets_in(app, &[Scope::Member]).unwrap();
        let asked = GetIndex {
            asks_for_views,
            asks_for_facts: false,
            ..GetIndex::OURS
        };
        let index = get_index(gateway.clone(), caller, asked).await.unwrap();
        let state = Box::new(gateway.index().state);
        let changed = News::State {
            state,
            questions: vec![],
            may_answer: [].into(),
            views: None,
        };
        let asked = FollowNews {
            asks_for_views,
            asks_for_facts: false,
            ..FollowNews::OURS
        };
        let changed = as_asked(gateway, changed, asked);
        let News::State { state: later, .. } = changed else {
            panic!("it's still about settings");
        };
        for state in [&index.state, &*later] {
            for name in ["changes", "files"] {
                assert_eq!(state.extensions.contains_key(name), asks_for_views);
            }
            assert!(state.extensions.contains_key("sentry"));
        }
    }
    let views = gateway.index().views.unwrap();
    let first: Vec<_> = views[..2].iter().map(|it| &*it.extension).collect();
    assert_eq!(first, ["changes", "files"]);
}

#[tokio::test]
async fn whats_made_for_an_app_is_never_kept_with_the_settings() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let app = Laptop::joins(gateway).id;
    let caller = gateway.lets_in(app, &[Scope::Admin]).unwrap();
    let asked = GetIndex::OURS;
    let index = get_index(gateway.clone(), caller, asked).await.unwrap();
    let facts = index.state.extension_facts.unwrap();
    assert!(facts.contains_key("sentry") && index.state.extensions.is_empty());
    let extension = "sentry".to_owned();
    gateway.set(Change::RemoveExtension { extension }).unwrap();
    let whole = bench.all_on_disk();
    let has = |text: &str| whole.windows(text.len()).any(|its| its == text.as_bytes());
    assert!(has("sentry"), "its manifest is");
    let made = ["extension_facts", "is_experimental", "runs_on_devices"];
    assert!(made.iter().all(|name| !has(name)));
}

#[tokio::test]
async fn an_older_client_gets_each_extension_as_it_knows_it() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let app = Laptop::joins(gateway).id;
    let caller = || gateway.lets_in(app, &[Scope::Admin]).unwrap();
    let asked: GetIndex = serde_json::from_str("{}").unwrap();
    let index = get_index(gateway.clone(), caller(), asked).await.unwrap();
    let follows: FollowNews = serde_json::from_str("{}").unwrap();
    let whole = Box::new(gateway.index());
    let News::All { index: told } = as_asked(gateway, News::All { index: whole }, follows) else {
        panic!("it's still all of it");
    };
    assert_eq!(told.state, index.state);

    assert_eq!(index.state.extension_facts, None);

    let now = gateway.index().state;
    let asked_18: GetIndex = serde_json::from_str(r#"{"knows_extensions": 18}"#).unwrap();
    let index_18 = get_index(gateway.clone(), caller(), asked_18)
        .await
        .unwrap();
    for (id, kept) in &index.state.extensions {
        if id == "sentry" && !kept.is_known_to(BEFORE_CLIENTS_SAID) {
            assert_eq!(kept.mark, now.extensions[id].mark, "{id}");
            let kept_18 = &index_18.state.extensions[id];
            assert!(kept_18.is_known_to(18), "{id}");
            assert_ne!(kept_18.mark, now.extensions[id].mark, "{id}");
            let asked = GetExtensionPackage {
                mark: kept_18.mark.clone(),
            };
            let file = get_package(gateway.clone(), caller(), asked).await.unwrap();
            let package: Package = serde_json::from_slice(&file.bytes.0).unwrap();
            assert_eq!(package.mark(), kept_18.mark, "{id}");
            assert_eq!(package.manifest, kept_18.manifest, "{id}");
            continue;
        }
        assert!(kept.is_known_to(BEFORE_CLIENTS_SAID), "{id}");
        let is_same = now.extensions[id].is_known_to(BEFORE_CLIENTS_SAID);
        assert_eq!(kept.mark == now.extensions[id].mark, is_same, "{id}");
        let mark = kept.mark.clone();
        let asked = GetExtensionPackage { mark };
        let file = get_package(gateway.clone(), caller(), asked).await.unwrap();
        let package: Package = serde_json::from_slice(&file.bytes.0).unwrap();
        assert_eq!(package.mark(), kept.mark, "{id}");
        assert_eq!(package.manifest, kept.manifest, "{id}");
    }
    let pi = &index.state.extensions["pi"];
    assert!(pi.is_an_agent() && !pi.manifest.contains("pi_messages"));
    assert!(now.extensions["pi"].manifest.contains("pi_messages"));
    assert_eq!(index.state.extensions_off, now.extensions_off);

    let extension = "pi".to_owned();
    gateway.set(Change::RemoveExtension { extension }).unwrap();
    let offered = async |asked| {
        let all = get_offers(gateway.clone(), caller(), asked).await.unwrap();
        let mut all = all.offers.into_iter();
        all.find(|offer| offer.extension == "pi").unwrap()
    };
    let older = offered(serde_json::from_str("{}").unwrap()).await;
    let newest = offered(GetOfferedExtensions::OURS).await;
    assert!(older.ours.is_null() && newest.ours.is_object());
    assert!((1..=BEFORE_CLIENTS_SAID).contains(&older.to_older.api));
    let in_pieces = Ours::read(serde_json::to_value(&older.to_older).unwrap()).unwrap();
    assert_eq!(in_pieces.agent.unwrap().harness("pi"), pi.agent("pi"));
    assert_eq!(older.mark, newest.mark, "that's what is added");
}

#[tokio::test]
async fn an_older_app_gets_only_default_pages_in_views_while_api_19_gets_all() {
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let app = Laptop::joins(gateway).id;
    let caller = || gateway.lets_in(app, &[Scope::Admin]).unwrap();
    let manifest = serde_json::json!({
        "name": "multi",
        "description": "",
        "extensions": {"tools.meh": {
            "api": 19,
            "name": "Multi",
            "icon": "box",
            "page": {"name": "Overview"},
            "pages": {
                "board": {"name": "Board"},
                "timeline": {"name": "Timeline"},
            },
        }}
    })
    .to_string();
    let package = Package::new(manifest, "export default {};");
    gateway
        .set(meh_link::api::extensions::KeepExtension {
            extension: "own:multi".to_owned(),
            package,
            source: None,
        })
        .unwrap();

    for asks_for_facts in [false, true] {
        let old_index = get_index(
            gateway.clone(),
            caller(),
            GetIndex {
                knows_chats: true,
                asks_for_views: true,
                asks_for_facts,
                knows_extensions: 18,
                knows_spaces: false,
                knows_artifacts: false,
                knows_global_artifacts: false,
                knows_automations: false,
                knows_client_scopes: false,
            },
        )
        .await
        .unwrap();
        let old_multi: Vec<_> = old_index
            .views
            .unwrap()
            .into_iter()
            .filter(|place| place.extension == "own:multi")
            .collect();
        assert_eq!(old_multi.len(), 1, "asks_for_facts={asks_for_facts}");
        assert_eq!(old_multi[0].page, None);

        let full_views = gateway.index().views.unwrap();
        let state = Box::new(gateway.index().state);
        let news = News::State {
            state,
            questions: vec![],
            may_answer: [].into(),
            views: Some(full_views),
        };
        let old_news = as_asked(
            gateway,
            news,
            FollowNews {
                knows_chats: true,
                asks_for_views: true,
                asks_for_facts,
                knows_extensions: 18,
                knows_spaces: false,
                knows_artifacts: false,
                knows_global_artifacts: false,
                knows_automations: false,
                knows_client_scopes: false,
            },
        );
        let News::State {
            views: Some(old_news_views),
            ..
        } = old_news
        else {
            panic!("expected News::State with views");
        };
        let old_news_multi: Vec<_> = old_news_views
            .into_iter()
            .filter(|place| place.extension == "own:multi")
            .collect();
        assert_eq!(old_news_multi.len(), 1, "asks_for_facts={asks_for_facts}");
        assert_eq!(old_news_multi[0].page, None);
    }

    let new_index = get_index(gateway.clone(), caller(), GetIndex::OURS)
        .await
        .unwrap();
    let new_multi: Vec<_> = new_index
        .views
        .unwrap()
        .into_iter()
        .filter(|place| place.extension == "own:multi")
        .collect();
    assert_eq!(new_multi.len(), 3);
    let page_ids: Vec<_> = new_multi.iter().map(|place| place.page).collect();
    assert_eq!(
        page_ids,
        [
            None,
            Some("board".parse().unwrap()),
            Some("timeline".parse().unwrap())
        ]
    );
    let froms: std::collections::BTreeSet<_> = new_multi.iter().map(|p| &p.from).collect();
    assert_eq!(froms.len(), 3, "each page has a distinct Place.from");
}

#[test]
fn an_older_app_hears_of_nothing_in_a_space() {
    let [thread, child] = [1, 2].map(ThreadId::made_at);
    let (space, worker) = (SpaceId::made_at(1), DeviceId::made_at(2));
    let summary = || summary(ProfileId::made_at(1));
    let in_space = Listed::new(worker, space, summary());
    let mut below = summary();
    below.parent = Some(thread);
    let below = Listed::new(worker, ProjectId::made_at(1), below);
    let its = SpaceSummary {
        thread_id: thread,
        ..owned_by(worker)
    };
    let mut hidden = HiddenSpaces::default();
    let mut index = Index::default();
    index.spaces.insert(space, its.clone());
    index.state.spaces = spaces::refs(&index.spaces);
    index.threads.insert(child, below.clone());
    let order = ThreadOrder {
        pinned: vec![child],
        spaces: vec![thread],
    };
    index.thread_order = Some(order.clone());
    let all = News::All {
        index: Box::new(index),
    };
    let Some(News::All { index }) = hidden.shown(all) else {
        panic!("it hears the rest");
    };
    assert!(index.spaces.is_empty() && index.state.spaces.is_empty());
    assert!(index.threads.contains_key(&child));
    let without = ThreadOrder {
        spaces: vec![],
        ..order.clone()
    };
    assert_eq!(index.thread_order.as_ref(), Some(&without));
    let news = hidden.shown(News::ThreadOrder { order });
    assert_eq!(news, Some(News::ThreadOrder { order: without }));

    let listed = |thread, listed: &Listed| News::Thread {
        thread,
        listed: Box::new(listed.clone()),
    };
    let alert = |thread| News::Alert {
        thread,
        why: Why::NeedsYou,
        text: "Which?".into(),
        threads: vec![],
    };
    let kept = News::LeftTheList {
        threads: vec![child],
    };
    let left = News::LeftTheList {
        threads: vec![thread, child],
    };
    assert_eq!(hidden.shown(left), Some(kept));
    for news in [
        News::Space {
            space,
            summary: Some(Box::new(its)),
        },
        listed(thread, &in_space),
        News::ThreadGone { thread },
        News::LeftTheList {
            threads: vec![thread],
        },
        alert(thread),
    ] {
        assert_eq!(hidden.shown(news), None);
    }
    for news in [
        listed(child, &below),
        News::ThreadGone { thread: child },
        alert(child),
    ] {
        assert_eq!(hidden.shown(news.clone()), Some(news));
    }
}

#[test]
fn follow_news_translates_every_chat_event_for_an_older_app() {
    use meh_link::{api::Starting, shared::ChatRoom};
    use meh_proto::id::ChatId;
    use serde_json::json;
    let bench = Bench::new();
    let gateway = &bench.gateway;
    let worker = Worker::joins(gateway, 2);
    let chat = ChatId::made_at(2);
    bench
        .edits(|state| {
            state.chats.insert(chat, ChatRoom::default());
        })
        .unwrap();
    let (thread, profile) = (ThreadId::made_at(1), ProfileId::made_at(1));
    let listed = Box::new(Listed::new(worker.id, chat, summary(profile)));
    let mut index = gateway.index();
    index.state.only_facts();
    index.threads.insert(thread, *listed.clone());
    let mut info = Box::<meh_link::api::WorkerInfo>::default();
    info.threads.knows_chats = true;
    let start = serde_json::from_value(json!({
        "id":thread,"chat":chat,"profile":profile,"on":{"on":"anywhere"},
        "choice":{"model":"m"},"content":[]
    }))
    .unwrap();
    let starting = Starting {
        start,
        at_ms: 1,
        on: None,
        sent: None,
        has_begun: false,
    };
    index.starting.insert(thread, starting.clone());
    let known = index.state.clone();
    let news = [
        News::All {
            index: Box::new(index),
        },
        News::State {
            state: Box::new(known.clone()),
            questions: vec![],
            may_answer: Default::default(),
            views: None,
        },
        News::Worker {
            worker: worker.id,
            info,
        },
        News::Thread {
            thread,
            listed: listed.clone(),
        },
        News::NotOnTheList {
            thread,
            listed: Some(listed),
        },
        News::Starting {
            thread,
            starting: Some(Box::new(starting)),
        },
    ];
    let old = FollowNews {
        knows_chats: false,
        ..FollowNews::OURS
    };
    for mut original in news {
        let mut legacy = as_asked(gateway, original.clone(), old);
        let wire = serde_json::to_string(&legacy).unwrap();
        assert!(
            !wire.contains(r#""chat":"#) && !wire.contains(r#""chats":"#),
            "{wire}"
        );
        assert!(wire.contains(&chat.to_string()), "{wire}");
        legacy.projects_to_chats(&known);
        if let News::All { index } = &mut original {
            index.knows_chats = false;
        }
        assert_eq!(legacy, original);
    }
}

#[tokio::test]
async fn an_older_app_without_artifacts_capability_sees_none() {
    use meh_link::{api::artifacts::CreateArtifactRequest, pairing::Bytes};
    use meh_proto::artifact::{ArtifactKind, ArtifactScope, INDEX_HTML};
    use std::collections::BTreeMap;

    let bench = Bench::new();
    let app = Laptop::joins(&bench.gateway).id;
    let caller = || bench.gateway.lets_in(app, &[Scope::Admin]).unwrap();
    let thread = ThreadId::made_at(1);
    let project = ProjectId::made_at(1);
    bench
        .edits(|state| {
            state
                .projects
                .insert(project, meh_link::shared::Project::default());
        })
        .unwrap();
    let listed = Listed::new(bench.gateway.id(), project, summary(ProfileId::made_at(1)));
    bench.gateway.with(|core| {
        core.save(crate::While::ItsTheGateway, crate::Keep::ForSure, |step| {
            step.show(News::Thread {
                thread,
                listed: Box::new(listed),
            });
            Ok(())
        })
        .unwrap();
    });
    let created = crate::components::artifacts::create_for_worker(
        &bench.gateway,
        &CreateArtifactRequest {
            thread,
            kind: ArtifactKind::Widget,
            scope: ArtifactScope::Thread(thread),
            name: "Board".into(),
            icon: None,
            files: BTreeMap::from([(INDEX_HTML.to_owned(), Bytes(b"<h1>Hi</h1>".to_vec()))]),
            initial_state: None,
            idempotency_key: None,
        },
        |_| Ok(()),
    )
    .unwrap();

    let old_index = get_index(
        bench.gateway.clone(),
        caller(),
        GetIndex {
            knows_artifacts: false,
            ..GetIndex::OURS
        },
    )
    .await
    .unwrap();
    assert!(old_index.artifacts.is_empty());

    let new_index = get_index(bench.gateway.clone(), caller(), GetIndex::OURS)
        .await
        .unwrap();
    assert!(new_index.artifacts.contains_key(&created.summary.id));
}

#[tokio::test]
async fn an_older_app_without_automations_capability_sees_none_on_index_or_stream() {
    use meh_link::{
        api::automations::{
            ApprovedEnvelope, AutomationDefinition, AutomationDetail, AutomationProgress,
            AutomationRun, AutomationSchedule, CreatedBy, ListedAutomation, ReportMode,
            RunLifecycle, RunStatus,
        },
        shared::Where,
    };
    use meh_proto::{
        id::{AutomationId, AutomationRunId},
        thread::ThreadTarget,
    };

    let bench = Bench::new();
    let gateway = &bench.gateway;
    let worker = Worker::joins(gateway, 2);
    let old_app = Laptop::joins(gateway).id;
    let new_app = Laptop::joins(gateway).id;
    let project = ProjectId::made_at(10);
    let profile = ProfileId::made_at(11);
    let space = SpaceId::made_at(12);
    let space_thread = ThreadId::made_at(13);
    let run_thread = ThreadId::made_at(14);
    let normal_thread = ThreadId::made_at(15);
    let aid = AutomationId::made_at(16);
    let rid = AutomationRunId::made_at(17);

    bench
        .edits(|state| {
            state.advanced.automations = true;
            state
                .projects
                .insert(project, meh_link::shared::Project::default());
        })
        .unwrap();

    let mut detail = AutomationDetail {
        id: aid,
        owner: ThreadTarget::Space(space),
        definition_rev: 1,
        next_run_ms: Some(10_000),
        active_run: None,
        definition: AutomationDefinition {
            name: "Health Check".into(),
            prompt: "Check".into(),
            schedule: AutomationSchedule::Interval {
                every_ms: 3_600_000,
            },
            active_hours: None,
            envelope: ApprovedEnvelope {
                min_interval_ms: 3_600_000,
                active_hours: None,
                timezone: "UTC".into(),
                profile: Some(profile),
                model: None,
                effort: None,
                on: Where::Anywhere,
                target_project: Some(project),
                allow_pay_per_use: false,
                report_mode: ReportMode::QuietUnlessFindings,
            },
            created_by: CreatedBy::User,
            enabled: true,
            paused_reason: None,
            paused_error: None,
        },
        progress: AutomationProgress::default(),
    };
    let run = AutomationRun {
        id: rid,
        automation_id: aid,
        thread_id: Some(run_thread),
        worker_device_id: Some(worker.id),
        scheduled_for_ms: 1_000,
        started_at_ms: Some(1_001),
        finished_at_ms: Some(1_002),
        lifecycle: RunLifecycle::Finished,
        status: RunStatus::Reported,
        summary: Some("Disk warning".into()),
        error: None,
        reviewed_at_ms: None,
        promoted_at_ms: None,
    };

    gateway.with(|core| {
        core.save(crate::While::ItsTheGateway, crate::Keep::ForSure, |step| {
            let mut space_summary = owned_by(worker.id);
            space_summary.thread_id = space_thread;
            space_summary.has_begun = true;
            crate::components::spaces::put(step, space, &space_summary)?;
            crate::components::automations::insert_automation(step, &detail)?;
            crate::components::automations::reserve_run(step, &run, &detail)?;
            crate::components::automations::finish_run(
                step,
                run.id,
                RunStatus::Reported,
                Some("Disk warning".into()),
                None,
                1_002,
                &detail,
            )?;
            crate::components::threads::set_automation(
                step,
                run_thread,
                ListedAutomation {
                    id: aid,
                    run: rid,
                    owner: ThreadTarget::Space(space),
                    promoted: false,
                },
            )?;
            Ok(())
        })
        .unwrap();
    });

    let mut run_sum = summary(profile);
    run_sum.seq = 1;
    let (link, _) = gateway.link(worker.id);
    gateway
        .report(
            worker.id,
            link,
            vec![meh_link::api::Report::Thread {
                thread: run_thread,
                target: ThreadTarget::Project(project),
                summary: Box::new(run_sum),
            }],
        )
        .unwrap();

    let old_caller = gateway.lets_in(old_app, &[Scope::Read]).unwrap();
    let new_caller = gateway.lets_in(new_app, &[Scope::Read]).unwrap();

    let old_index = get_index(
        gateway.clone(),
        old_caller.clone(),
        GetIndex {
            knows_automations: false,
            ..GetIndex::OURS
        },
    )
    .await
    .unwrap();
    assert!(old_index.automations.is_empty());
    assert!(old_index.automation_findings.is_empty());
    assert!(
        !old_index.threads.contains_key(&run_thread),
        "old client must not see unpromoted automation runs in GetIndex"
    );

    let new_index = get_index(gateway.clone(), new_caller.clone(), GetIndex::OURS)
        .await
        .unwrap();
    assert!(new_index.automations.contains_key(&aid));
    assert!(new_index.automation_findings.contains_key(&rid));
    assert!(
        !new_index.threads.contains_key(&run_thread),
        "unpromoted automation runs must stay out of ListedThreads for all clients"
    );

    let (_stays_old, session_old) = watch::channel(());
    let (_stays_new, session_new) = watch::channel(());
    let headers = HeaderMap::new();
    let mut old_stream = listens(
        (
            gateway.clone(),
            old_caller,
            FollowNews {
                knows_automations: false,
                ..FollowNews::OURS
            },
        ),
        session_old,
        &headers,
        follow_news,
    )
    .await
    .unwrap()
    .into_body()
    .into_data_stream();
    let mut new_stream = listens(
        (gateway.clone(), new_caller, FollowNews::OURS),
        session_new,
        &headers,
        follow_news,
    )
    .await
    .unwrap()
    .into_body()
    .into_data_stream();

    async fn next_news(stream: &mut axum::body::BodyDataStream) -> Vec<News> {
        let chunk = meh_testing::soon(std::future::poll_fn(|cx| {
            Pin::new(&mut *stream).poll_next(cx)
        }))
        .await
        .unwrap()
        .unwrap();
        let text = String::from_utf8_lossy(&chunk);
        text.lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|json| serde_json::from_str::<News>(json).unwrap())
            .collect()
    }

    let old_initial = next_news(&mut old_stream).await;
    let Some(News::All { index: old_all }) = old_initial.first() else {
        panic!("expected News::All first for old client, got {old_initial:?}");
    };
    assert!(old_all.automations.is_empty());
    assert!(old_all.automation_findings.is_empty());
    assert!(!old_all.threads.contains_key(&run_thread));

    let new_initial = next_news(&mut new_stream).await;
    let Some(News::All { index: new_all }) = new_initial.first() else {
        panic!("expected News::All first for new client, got {new_initial:?}");
    };
    assert!(new_all.automations.contains_key(&aid));
    assert!(new_all.automation_findings.contains_key(&rid));
    assert!(!new_all.threads.contains_key(&run_thread));

    detail.definition.name = "Health Check v2".into();
    detail.definition_rev = 2;
    gateway.with(|core| {
        core.save(crate::While::ItsTheGateway, crate::Keep::ForSure, |step| {
            crate::components::automations::update_automation(step, &detail)?;
            let _ = crate::components::automations::dismiss_findings(step, &[rid], None, 2_000)?;
            step.show(News::Alert {
                thread: run_thread,
                why: Why::Finished,
                text: "automation finished".into(),
                threads: vec![run_thread],
            });
            step.show(News::Thread {
                thread: normal_thread,
                listed: Box::new(Listed::new(worker.id, project, summary(profile))),
            });
            Ok(())
        })
        .unwrap();
    });

    let mut old_seen = vec![];
    while !old_seen
        .iter()
        .any(|n| matches!(n, News::Thread { thread, .. } if *thread == normal_thread))
    {
        old_seen.extend(next_news(&mut old_stream).await);
    }
    assert!(
        old_seen
            .iter()
            .all(|n| !matches!(n, News::Automation { .. } | News::AutomationFinding { .. })),
        "old client with knows_automations=false must receive zero News::Automation*, got {old_seen:?}"
    );
    assert!(
        old_seen.iter().all(|n| !matches!(
            n,
            News::Thread { thread, .. } | News::Alert { thread, .. } if *thread == run_thread
        )),
        "old client must receive zero unpromoted automation thread/alert news, got {old_seen:?}"
    );

    let mut new_seen = vec![];
    while !new_seen
        .iter()
        .any(|n| matches!(n, News::Thread { thread, .. } if *thread == normal_thread))
    {
        new_seen.extend(next_news(&mut new_stream).await);
    }
    assert!(
        new_seen
            .iter()
            .any(|n| matches!(n, News::Automation { automation, .. } if *automation == aid)),
        "new client must receive News::Automation: {new_seen:?}"
    );
    assert!(
        new_seen
            .iter()
            .any(|n| matches!(n, News::AutomationFinding { run, finding: None } if *run == rid)),
        "new client must receive News::AutomationFinding: {new_seen:?}"
    );
}

#[tokio::test]
async fn an_older_app_without_global_artifacts_capability_sees_global_omitted_and_removed_on_promote()
 {
    use meh_link::{
        api::artifacts::{
            CreateArtifactRequest, ManageArtifactAction, WorkerManageArtifactRequest,
        },
        pairing::Bytes,
    };
    use meh_proto::artifact::{ArtifactKind, ArtifactScope, INDEX_HTML};
    use std::collections::BTreeMap;

    let bench = Bench::new();
    let app = Laptop::joins(&bench.gateway).id;
    let caller = || {
        bench
            .gateway
            .lets_in(app, &[Scope::Admin, Scope::Operate, Scope::Read])
            .unwrap()
    };
    let project = ProjectId::made_at(1);
    let thread = ThreadId::made_at(2);
    bench
        .edits(|state| {
            state
                .projects
                .insert(project, meh_link::shared::Project::default());
        })
        .unwrap();
    let listed = Listed::new(bench.gateway.id(), project, summary(ProfileId::made_at(1)));
    bench.gateway.with(|core| {
        core.save(crate::While::ItsTheGateway, crate::Keep::ForSure, |step| {
            step.show(News::Thread {
                thread,
                listed: Box::new(listed),
            });
            Ok(())
        })
        .unwrap();
    });

    let created = crate::components::artifacts::create_for_worker(
        &bench.gateway,
        &CreateArtifactRequest {
            thread,
            kind: ArtifactKind::Widget,
            scope: ArtifactScope::Thread(thread),
            name: "Shared Board".into(),
            icon: None,
            files: BTreeMap::from([(INDEX_HTML.to_owned(), Bytes(b"<h1>Hi</h1>".to_vec()))]),
            initial_state: None,
            idempotency_key: None,
        },
        |_| Ok(()),
    )
    .unwrap();
    let id = created.summary.id;

    let promoted = crate::components::artifacts::manage_for_worker(
        &bench.gateway,
        &WorkerManageArtifactRequest {
            thread,
            artifact: id,
            action: ManageArtifactAction::Promote {
                target: ArtifactScope::Global,
            },
        },
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(promoted.scope, ArtifactScope::Global);

    let old_index = get_index(
        bench.gateway.clone(),
        caller(),
        GetIndex {
            knows_artifacts: true,
            knows_global_artifacts: false,
            ..GetIndex::OURS
        },
    )
    .await
    .unwrap();
    assert!(!old_index.artifacts.contains_key(&id));

    let new_index = get_index(bench.gateway.clone(), caller(), GetIndex::OURS)
        .await
        .unwrap();
    assert!(new_index.artifacts.contains_key(&id));

    let news = News::Artifact {
        artifact: id,
        summary: Some(Box::new(promoted)),
    };
    let rewritten = as_asked(
        &bench.gateway,
        news,
        FollowNews {
            knows_artifacts: true,
            knows_global_artifacts: false,
            ..FollowNews::OURS
        },
    );
    assert!(matches!(
        rewritten,
        News::Artifact {
            artifact,
            summary: None
        } if artifact == id
    ));
}

#[tokio::test]
async fn older_clients_only_see_the_switches_they_expect() {
    let bench = Bench::new();
    let laptop = crate::test_harness::joins(&bench.gateway, 20, "macbook", DeviceKind::App);
    let phone = crate::test_harness::joins(&bench.gateway, 21, "iphone", DeviceKind::Phone);
    let caller = bench.gateway.lets_in(laptop, &[Scope::Member]).unwrap();

    let old_index = get_index(
        bench.gateway.clone(),
        caller.clone(),
        GetIndex {
            knows_client_scopes: false,
            ..GetIndex::OURS
        },
    )
    .await
    .unwrap();
    assert!(old_index.device(laptop).switches.is_empty());
    assert_eq!(
        old_index
            .device(phone)
            .switches
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [Scope::Manage]
    );

    let new_index = get_index(bench.gateway.clone(), caller, GetIndex::OURS)
        .await
        .unwrap();
    assert_eq!(
        new_index
            .device(laptop)
            .switches
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [Scope::Operate, Scope::Manage, Scope::Admin]
    );
    assert_eq!(
        new_index
            .device(phone)
            .switches
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [Scope::Operate, Scope::Manage, Scope::Admin]
    );

    let news = News::DeviceIs {
        device: laptop,
        state: Some(Box::new(new_index.device(laptop).into_owned())),
    };
    let filtered = as_asked(
        &bench.gateway,
        news,
        FollowNews {
            knows_client_scopes: false,
            ..FollowNews::OURS
        },
    );
    match filtered {
        News::DeviceIs {
            state: Some(state), ..
        } => assert!(state.switches.is_empty()),
        other => panic!("unexpected news: {other:?}"),
    }
}
