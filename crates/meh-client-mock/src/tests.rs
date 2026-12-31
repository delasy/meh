use super::*;
use meh_client::{
    actions::{SignedIn, SignsIn},
    client_state::{ClientState, Notice, Stores},
    permissions::approval,
    sign_ins,
    usage::each_day_kept,
};
use meh_link::{
    api::{
        Hidden, Listed,
        agents::Presence,
        devices::GetLoad,
        notifications::ListNotifications,
        permissions::{PermissionState, ReadRequestedSkill},
        profiles::{AddProfile, ProfileSource},
        settings::{Change, ChangeSettings, Named},
        views::{LookAtPage, LookAtPanel, PageOf, PageScope, ReadThreadDetails, Saw},
    },
    shared::Where,
};
use meh_proto::{
    event::{PermissionEnd, SecretRequest},
    extension::ExtensionMetadata,
    id::ProfileId,
    thread::Needs,
    ui::View,
};
use meh_testing::{hears, soon};
use serde_json::json;
use std::collections::BTreeSet;

#[tokio::test]
async fn every_scenario_builds_and_streams_its_initial_state() {
    let runtime = Handle::current();
    for scenario in Scenario::ALL {
        let mock = Mock::new(scenario, Pacing::Instant);
        let link = mock.link(runtime.clone());
        let mut following = link.follow();
        let first = soon(following.news.recv()).await.unwrap();
        match scenario {
            Scenario::Offline => assert!(matches!(first, Told::Offline(_))),
            Scenario::Suspended => assert!(matches!(first, Told::Suspended)),
            Scenario::Error => assert!(matches!(first, Told::Refused(_))),
            Scenario::Empty => {
                let Told::News(News::All { index }) = first else {
                    panic!("expected initial index for {scenario:?}");
                };
                assert!(index.threads.is_empty());
                assert_eq!(index.state.projects.len(), 0);
            }
            Scenario::Crowd => {
                let Told::News(News::All { index }) = first else {
                    panic!("expected initial index for {scenario:?}");
                };
                assert!(index.state.projects.len() > 100);
            }
            Scenario::Typical
            | Scenario::Long
            | Scenario::Spaces
            | Scenario::Automations
            | Scenario::SignIns
            | Scenario::Accounts
            | Scenario::Parts
            | Scenario::Permissions => {
                let Told::News(News::All { index }) = first else {
                    panic!("expected initial index for {scenario:?}");
                };
                assert!(index.threads.len() >= 6);
                assert!(!index.state.devices.is_empty());
                assert!(!index.state.profiles.is_empty());
                for profile in index.state.profiles.values() {
                    assert!(index.workers.keys().any(|&id| {
                        index.device(id).presence(profile.harness) == Presence::Here
                    }));
                }
                assert!(!index.prs.is_empty());
            }
        }
    }
}

#[tokio::test]
async fn threads_dropped_on_pinned_get_their_places_and_lose_them_once_unpinned() {
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(Handle::current());
    let mut following = link.follow();
    let (mut board, mut happened) = ClientState::new(Stores::memory());
    board.connects(link.clone());
    let Told::News(initial) = soon(following.news.recv()).await.unwrap() else {
        panic!("expected online news");
    };
    board.hears(initial);
    assert!(board.can_reorder_threads());
    let threads = board.index.threads.iter();
    let free = threads.filter(|(_, listed)| OrderedSection::of(listed).is_none());
    let [one, two] = free.map(|(id, _)| *id).take(2).collect::<Vec<_>>()[..] else {
        panic!("typical has two threads that aren't pinned");
    };
    board.reorder_thread(one, None);
    board.reorder_thread(two, Some(one));
    let shown = board.index.threads_in(OrderedSection::Pinned);
    assert!(shown.ends_with(&[two, one]));
    let mut there = async || {
        board.happened(happened.recv().await.unwrap());
        let index = mock.lock().index.clone();
        let is_pinned = [one, two].map(|id| index.threads[&id].summary.pinned);
        (index.thread_order.unwrap().pinned, is_pinned)
    };
    let is_moved = |its: &(Vec<ThreadId>, _)| *its == (shown.clone(), [true, true]);
    meh_testing::until(&mut there, is_moved).await;

    let (thread, pinned) = (one, false);
    board.tell(PinThread { thread, pinned });
    let mut there = async || {
        board.happened(happened.recv().await.unwrap());
        mock.lock().index.thread_order.clone().unwrap().pinned
    };
    let is_out = |order: &Vec<_>| order.last() == Some(&two) && !order.contains(&one);
    meh_testing::until(&mut there, is_out).await;
}

#[tokio::test]
async fn a_move_made_offline_doesnt_pin_what_another_app_unpinned_meanwhile() {
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(Handle::current());
    let (mut board, mut happened) = ClientState::new(Stores::memory());
    board.connects(link.clone());
    let index = Box::new(link.index().await.unwrap());
    board.hears(News::All { index });
    let threads = board.index.threads.iter();
    let free = threads.filter(|(_, listed)| OrderedSection::of(listed).is_none());
    let [one, two] = free.map(|(id, _)| *id).take(2).collect::<Vec<_>>()[..] else {
        panic!("typical has two threads that aren't pinned");
    };
    for thread in [one, two] {
        mock.append_event(thread, EventKind::Pinned { pinned: true });
    }
    let index = Box::new(link.index().await.unwrap());
    board.hears(News::All { index });

    mock.go_offline("disconnected");
    board.is_cut_off();
    board.reorder_thread(one, Some(two));
    let pinned = |index: &Index| index.threads_in(OrderedSection::Pinned);
    assert!(pinned(&board.index).ends_with(&[one, two]));
    mock.append_event(one, EventKind::Pinned { pinned: false });
    mock.go_online();
    let index = Box::new(link.index().await.unwrap());
    let there = pinned(&index);
    assert!(!there.contains(&one));
    board.hears(News::All { index });
    let problem = loop {
        let notices = board.happened(soon(happened.recv()).await.unwrap());
        let mut problems = notices.into_iter().filter_map(|it| match it {
            Notice::Problem(problem) => Some(problem),
            _ => None,
        });
        if let Some(problem) = problems.next() {
            break problem;
        }
    };
    assert!(problem.why.contains("isn't pinned anymore"), "{problem:?}");
    assert_eq!(pinned(&mock.lock().index), there);
    assert_eq!(pinned(&board.index), there);
}

#[tokio::test]
async fn a_space_that_hasnt_begun_is_moved_before_and_after_others() {
    let mock = Mock::new(Scenario::Spaces, Pacing::Instant);
    let link = mock.link(Handle::current());
    let (mut board, mut happened) = ClientState::new(Stores::memory());
    board.connects(link.clone());
    let index = Box::new(link.index().await.unwrap());
    let spaces = |index: &Index| index.threads_in(OrderedSection::Spaces);
    let first = spaces(&index)[0];
    let new = index.spaces.values().find(|its| !its.has_begun).unwrap();
    let new = new.thread_id;
    assert!(!index.threads.contains_key(&new));
    board.hears(News::All { index });
    for (thread, before) in [(new, first), (first, new)] {
        board.reorder_thread(thread, Some(before));
        let shown = spaces(&board.index);
        assert_eq!(shown[..2], [thread, before]);
        let there = async || {
            let notices = board.happened(happened.recv().await.unwrap());
            let is_refused = notices.iter().any(|it| matches!(it, Notice::Problem(_)));
            assert!(!is_refused, "{thread}");
            spaces(&mock.lock().index)
        };
        meh_testing::until(there, |there| *there == shown).await;
    }
}

#[tokio::test]
async fn board_drives_a_mock_gateway_for_pin_rename_start_and_answer() {
    let runtime = Handle::current();
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(runtime.clone());
    let mut following = link.follow();
    let (mut board, _happened) = ClientState::new(Stores::memory());
    board.connects(link.clone());

    let Told::News(initial) = soon(following.news.recv()).await.unwrap() else {
        panic!("expected online news");
    };
    board.hears(initial);

    let (asking_thread, question) = board
        .index
        .threads
        .iter()
        .find_map(|(&id, listed)| listed.summary.question.map(|q| (id, q)))
        .expect("typical scenario has a thread waiting on a question");

    board.tell(PinThread {
        thread: asking_thread,
        pinned: true,
    });
    let mut seen_pinned = false;
    hears(
        &mut seen_pinned,
        async |done| match following.news.recv().await? {
            Told::News(news) => {
                board.hears(news);
                *done = board.index.threads[&asking_thread].summary.pinned;
                Some(())
            }
            _ => Some(()),
        },
        |done| *done,
    )
    .await;

    let answer = AnswerQuestion {
        thread: asking_thread,
        question,
        answer: "Refresh silently and hide the banner".into(),
    };
    assert!(board.answer(answer, None));
    let mut answered = false;
    hears(
        &mut answered,
        async |done| match following.news.recv().await? {
            Told::News(news) => {
                board.hears(news);
                let status = &board.index.threads[&asking_thread].status;
                *done = status.needs.is_none() && !status.works();
                Some(())
            }
            _ => Some(()),
        },
        |done| *done,
    )
    .await;

    let project = *board.index.state.projects.keys().next().expect("a project");
    let (&profile, _) = board.index.state.profiles.iter().next().expect("a profile");
    let model = board.index.models[&profile].all[0].model.id.clone();
    let new_id = ThreadId::made_at(mock.now());
    let started = link
        .tell(StartThread {
            id: new_id,
            on: Where::Anywhere,
            target: project.into(),
            profile,
            choice: meh_proto::event::ModelChoice {
                model,
                effort: None,
            },
            content: vec![Block::text("quick: summarize the repository")],
            parent: None,
            sender: None,
            artifact: None,
            title: Some("Quick summary".into()),
            notes: ExtensionMetadata::new(),
            message: None,
            may_wait: false,
            habitat: None,
            prompt_source: None,
        })
        .await
        .unwrap();
    assert_eq!(started.thread, new_id);

    let mut finished = false;
    hears(
        &mut finished,
        async |done| match following.news.recv().await? {
            Told::News(news) => {
                board.hears(news);
                *done = board
                    .index
                    .threads
                    .get(&new_id)
                    .is_some_and(|listed| listed.summary.seq >= 5 && !listed.status.works());
                Some(())
            }
            _ => Some(()),
        },
        |done| *done,
    )
    .await;

    let events = link.ask(ListEvents {
        thread: new_id,
        after: 0,
        limit: None,
        whole: false,
        widgets: false,
    });
    assert!(
        events
            .await
            .unwrap()
            .items
            .iter()
            .any(|e| matches!(e.kind, EventKind::AgentMessage { .. }))
    );
}

#[tokio::test]
async fn skills_have_their_full_names_as_the_gateway_gives_them() {
    let link = Mock::new(Scenario::Typical, Pacing::Instant).link(Handle::current());
    let index = link.index().await.unwrap();
    let (&thread, _) = index.threads.iter().next().unwrap();
    let there = link
        .ask(GetThreadSkills {
            thread,
            wait: false,
        })
        .await;
    let names = there.unwrap().skills.into_iter().map(|skill| skill.name);
    let names: Vec<_> = names.collect();
    assert_eq!(
        names,
        ["acme-skills:release-notes", "acme-skills:review-pr"]
    );
}

#[tokio::test]
async fn mock_serves_search_usage_load_notifications_blobs_and_settings() {
    let runtime = Handle::current();
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(runtime);
    let index = link.index().await.unwrap();

    let usage = link.ask(each_day_kept(mock.now())).await.unwrap();
    assert!(!usage.used.is_empty());

    let gateway = link.paired().gateway;
    let load = link
        .ask(GetLoad {
            knows_chats: true,
            device: gateway,
            knows_spaces: true,
        })
        .await
        .unwrap();
    assert!(!load.moments.is_empty());

    let notifications = link.ask(ListNotifications::default()).await.unwrap();
    assert!(!notifications.items.is_empty());

    let mut search = link.search(SearchThreads {
        chat: None,
        knows_chats: true,
        words: "invoice".into(),
        project: None,
        space: None,
        kind: None,
        file: None,
        knows_spaces: true,
    });
    let mut hits = 0usize;
    while let Some(result) = soon(search.news.recv()).await {
        match result.unwrap() {
            Results::Hits { hits: found, .. } => hits += found.len(),
            Results::Done => break,
            Results::NoAnswer { .. } => {}
        }
    }
    assert!(hits >= 1);

    let (&project, _) = index.state.projects.iter().next().unwrap();
    link.tell(ChangeSettings {
        changes: vec![Change::Name {
            of: Named::Project(project),
            name: "renamed-project".into(),
        }],
    })
    .await
    .unwrap();
    let updated = link.index().await.unwrap();
    assert_eq!(updated.state.projects[&project].name, "renamed-project");

    mock.go_offline("disconnected");
    assert!(link.index().await.is_err());
    mock.go_online();
    assert!(link.index().await.is_ok());
}

#[test]
fn parses_demo_links_with_optional_scenario() {
    assert_eq!(parse_link("meh://demo"), Some(Scenario::Typical));
    assert_eq!(parse_link("meh://demo/"), Some(Scenario::Typical));
    assert_eq!(parse_link("meh://demo/crowd"), Some(Scenario::Crowd));
    assert_eq!(parse_link("meh://demo/empty/"), Some(Scenario::Empty));
    assert_eq!(parse_link("meh://demo/unknown"), None);
    assert_eq!(parse_link("meh://pair/127.0.0.1:7433/#ABC123"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thread_with_nothing_open_says_so() {
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(Handle::current());
    let mut following = link.follow_screens(mock.threads()[0]);
    let open = soon(following.news.recv()).await.unwrap().unwrap();
    assert_eq!(open, []);
}

#[tokio::test]
async fn a_message_about_a_secret_makes_the_agent_ask_for_one_and_go_on() {
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(Handle::current());
    let now = async || link.index().await.unwrap();
    let index = now().await;
    let mut threads = index.threads.iter();
    let rests = threads.find(|(_, its)| its.status.needs.is_none() && !its.status.works());
    let thread = *rests.expect("a thread that rests").0;
    for (n, value) in [(1, Some("sk_test")), (2, None)] {
        let message = SendMessage {
            thread,
            id: MessageId::made_at(n),
            content: vec![Block::text("Give me a secret")],
            seen: None,
            reply_to: None,
        };
        link.tell(message).await.unwrap();
        let listed = async || now().await.threads[&thread].clone();
        let asks = meh_testing::until(listed, |its| its.summary.secret.is_some()).await;
        let secret = asks.summary.secret.unwrap();
        assert_eq!(
            (&*secret.name, secret.minutes),
            ("STRIPE_TEST_KEY", SecretRequest::USUAL_MINUTES)
        );
        let given = GiveSecret {
            thread,
            request: secret.id,
            value: value.map(|value| Hidden(value.to_owned())),
        };
        link.tell(given).await.unwrap();
        let goes_on = |its: &Listed| its.summary.secret.is_none() && !its.status.is_in_a_turn();
        meh_testing::until(listed, goes_on).await;
    }
}

#[tokio::test]
async fn a_replaced_key_is_the_same_one_and_still_works() {
    let link = Mock::new(Scenario::Typical, Pacing::Instant).link(Handle::current());
    let before = link.index().await.unwrap().state;
    let mut all = before.profiles.iter();
    let its = all.find_map(|(id, its)| Some((*id, its.account.provider_key()?)));
    let (id, key) = its.expect("a profile with a provider's key");
    let provider = before.profiles[&id].account.provider().unwrap().to_owned();
    let gives = |id, name: Option<&str>| AddProfile {
        id,
        group: None,
        from: ProfileSource::Provider {
            provider: provider.clone(),
            key: Hidden("sk-or-v1-9z8y".into()),
            name: name.map(str::to_owned),
            agents: [].into(),
        },
    };
    link.tell(gives(id, None)).await.unwrap();
    let new = ProfileId::made_at(1);
    link.tell(gives(new, Some("Work"))).await.unwrap();
    let index = link.index().await.unwrap();
    let replaced = &index.state.profiles[&id].account;
    assert_ne!(replaced, &before.profiles[&id].account);
    assert_eq!(replaced.provider_key(), Some(key));
    assert_eq!(index.state.keys[&key], before.keys[&key]);
    for id in [id, new] {
        assert!(!index.profile(id, now_ms()).needs_sign_in);
    }
}

#[tokio::test]
async fn it_says_whats_new_until_one_app_opened_it() {
    let mock = Mock::new(Scenario::Typical, Pacing::Instant);
    let link = mock.link(Handle::current());
    let mut following = link.follow();
    let (mut board, _happened) = ClientState::new(Stores::memory());
    board.connects(link);
    let Told::News(first) = soon(following.news.recv()).await.unwrap() else {
        panic!("expected online news");
    };
    board.hears(first);
    let is_new = |board: &ClientState, thread| {
        let new = board.index.threads[&thread].whats_new.as_ref().unwrap();
        !new.things().is_empty()
    };
    let threads = mock.threads();
    assert!(threads.iter().all(|thread| !is_new(&board, *thread)));
    let block = Block::ResourceLink {
        uri: "https://acme.dev".into(),
        name: String::new(),
        mime: None,
        bytes: None,
        resource: None,
    };
    let (thread, content) = (threads[0], vec![block]);
    let by = "show".into();
    mock.append_event(
        thread,
        EventKind::Shown {
            content,
            by,
            title: None,
        },
    );
    let mut other = mock.link(Handle::current()).follow();
    let mut hears = async |board: &mut ClientState, is_it: bool| {
        while is_new(board, thread) != is_it {
            if let Told::News(news) = soon(following.news.recv()).await.unwrap() {
                board.hears(news);
            }
        }
    };
    hears(&mut board, true).await;
    let key = meh_client::tabs::Key::Page("https://acme.dev/".into());
    assert!(board.see(thread, &key, None));
    loop {
        let Told::News(News::Thread { listed, .. }) = soon(other.news.recv()).await.unwrap() else {
            continue;
        };
        if listed.whats_new.unwrap().things().is_empty() {
            break;
        }
    }
}

#[tokio::test]
async fn sample_html_pages_are_about_threads_that_open() {
    let link = Mock::new(Scenario::Parts, Pacing::Instant).link(Handle::current());
    let mut following = link.follow();
    let Told::News(News::All { index }) = soon(following.news.recv()).await.unwrap() else {
        panic!("no index");
    };
    let (thread, listed) = index.threads.iter().next().unwrap();
    let (thread, project) = (*thread, listed.target.project().unwrap());
    let panel = |panel: &str, page_hash| LookAtPanel {
        thread,
        panel: panel.to_owned(),
        at: None,
        page_hash,
        supports_prompt: false,
        supports_copy: false,
    };
    let graph = link.ask(panel("graph", None)).await.unwrap();
    let page = graph.page.unwrap();
    assert!(page.files.is_some());
    assert_eq!(page.threads.unwrap()["items"][0]["thread"], json!(thread));
    let again = link.ask(panel("graph", Some(page.hash))).await.unwrap();
    assert!(again.page.unwrap().files.is_none());
    let progress = link.ask(panel("own:progress", None)).await.unwrap();
    assert!(progress.page.is_some());
    let checks = link.ask(panel("own:checks", None)).await.unwrap();
    let threads = checks.page.unwrap().threads.unwrap();
    assert_eq!(threads["items"][0]["thread"], json!(thread));
    assert_ne!(threads["items"][1]["thread"], json!(thread));
    for (extension, of) in [
        ("graph", PageOf::Project { project }),
        ("own:checks", PageOf::Project { project }),
        ("hours", PageOf::Account),
    ] {
        let its = LookAtPage {
            extension: extension.to_owned(),
            page: None,
            of,
            at: None,
            page_hash: None,
            supports_prompt: false,
            supports_destination: false,
            supports_copy: false,
            reload: false,
        };
        assert!(link.ask(its).await.unwrap().page.is_some(), "{extension}");
    }
    let details = ReadThreadDetails {
        extension: "graph".to_owned(),
        page: None,
        thread,
        scope: PageScope::Thread { thread },
        from: String::new(),
    };
    assert_eq!(
        link.ask(details).await.unwrap()["prompt"],
        "Keep what somebody puts into the cart, also without an account."
    );
}

#[tokio::test]
async fn every_part_opens_from_one_list_and_only_in_its_scenario() {
    for (scenario, is_there) in [(Scenario::Parts, true), (Scenario::Typical, false)] {
        let link = Mock::new(scenario, Pacing::Instant).link(Handle::current());
        let mut following = link.follow();
        let Told::News(News::All { index }) = soon(following.news.recv()).await.unwrap() else {
            panic!("expected initial index for {scenario:?}");
        };
        let thread = *index.threads.keys().next().unwrap();
        let its = |at: Option<Value>| LookAtPanel {
            thread,
            panel: "own:every-part".to_owned(),
            at,
            page_hash: None,
            supports_prompt: false,
            supports_copy: false,
        };
        let looked = link.ask(its(None)).await.unwrap();
        let Saw::View(view) = looked.is else {
            assert!(!is_there);
            continue;
        };
        assert!(is_there);
        let View::Column { mut children } = *view else {
            panic!("a page with a list");
        };
        let Some(View::Rows { rows, .. }) = children.pop() else {
            panic!("a list");
        };
        assert_eq!(rows.len(), pages().len());
        for (row, page) in rows.into_iter().zip(pages()) {
            let looked = link.ask(its(row.open)).await.unwrap();
            let saw: Saw = serde_json::from_value(json!({"view": page.view})).unwrap();
            assert_eq!(looked.is, saw);
            assert_eq!(looked.around, page.around, "{}", page.name);
        }
    }
}

#[tokio::test]
async fn a_changed_permission_needs_a_second_yes_and_then_its_outcome_is_a_note() {
    let mock = Mock::new(Scenario::Permissions, Pacing::Instant);
    let link = mock.link(Handle::current());
    let title = "Add Warehouse from acme/tools?";
    let index = mock.lock().index.clone();
    let found = index.permissions.iter().find(|(_, its)| its.title == title);
    let (permission, thread) = found.map(|(id, its)| (*id, its.thread)).unwrap();
    assert_eq!(index.threads[&thread].status.needs, Some(Needs::Answer));
    assert!(index.notifications.unread.contains_key(&thread));
    let asked = link.ask(GetPermission { permission }).await.unwrap();
    let yes = approval(permission, &asked, &BTreeSet::new()).unwrap();
    let changed = link.tell(yes).await.unwrap().changed.expect("it changed");
    assert_ne!(changed.now.hash, asked.hash);
    let yes = approval(permission, &changed.now, &BTreeSet::new()).unwrap();
    assert_eq!(link.tell(yes).await.unwrap().changed, None);
    let world = mock.lock();
    assert!(!world.index.permissions.contains_key(&permission));
    assert!(!world.index.notifications.unread.contains_key(&thread));
    assert_eq!(world.index.threads[&thread].status.needs, None);
    let last = &world.threads[&thread].events.last().unwrap().kind;
    assert!(
        matches!(last, EventKind::Note { text, permission: Some(its), .. }
            if text.starts_with("You added Warehouse")
                && (its.id, its.end) == (permission, Some(PermissionEnd::Done)))
    );
}

#[tokio::test]
async fn a_permission_stays_online_until_you_ask_to_go_offline() {
    let mock = Mock::for_device(Scenario::Permissions, Pacing::Instant, DeviceKind::Phone);
    let link = mock.link(Handle::current());
    let index = link.index().await.unwrap();
    let mut requests = index.permissions.values();
    let adding = requests.find(|it| it.title == "Adding Builds").unwrap();
    let status = index.threads[&adding.thread].status;
    assert_eq!(status.does, meh_proto::thread::Does::Waits);
    assert_eq!(status.needs, None);
    let mut waiting = index.permissions.values();
    let thread = waiting
        .find(|it| it.title == "Add Postgres from acme/tools?")
        .unwrap()
        .thread;
    let _following = link.follow_thread(thread, Since::Start);
    link.tell(SendMessage {
        thread,
        id: MessageId::made_at(1),
        content: vec![Block::text("Go offline")],
        seen: None,
        reply_to: None,
    })
    .await
    .unwrap();
    assert!(matches!(link.index().await, Err(ClientError::Lost)));
    mock.go_online();
    let index = link.index().await.unwrap();
    assert!(index.notifications.unread.contains_key(&thread));
}

#[tokio::test]
async fn one_permission_waits_in_a_thread_whose_computer_is_away() {
    let mock = Mock::new(Scenario::Permissions, Pacing::Instant);
    let link = mock.link(Handle::current());
    let index = link.index().await.unwrap();
    let mut requests = index.permissions.iter();
    let title = "Add Photos from acme/tools?";
    let (&permission, asking) = requests.find(|(_, it)| it.title == title).unwrap();
    let thread = asking.thread;
    assert!(!index.device(index.threads[&thread].worker).is_there());
    let mut news = link.follow_thread(thread, Since::Start);
    assert_eq!(news.news.recv().await, Some(ThreadNews::Offline));
    link.tell(DeclinePermission { permission }).await.unwrap();
    let index = link.index().await.unwrap();
    assert_ne!(index.threads[&thread].status.needs, Some(Needs::Answer));
    let kept = &index.permissions[&permission];
    assert_eq!(kept.state, PermissionState::Declined);
    assert_eq!(kept.says, "You didn't add Photos from acme/tools");
}

#[tokio::test]
async fn a_connector_is_signed_in_once_its_page_comes_back() {
    use tokio::{io::AsyncWriteExt as _, net::TcpStream};

    let mock = Mock::new(Scenario::SignIns, Pacing::Instant);
    let link = mock.link(tokio::runtime::Handle::current());
    let connector_in = |index: &Index| {
        sign_ins::wanted(index).find_map(|to| match to {
            SignInTo::Connector { connector } => Some(connector),
            SignInTo::Profile { .. } => None,
        })
    };
    let connector = connector_in(&link.index().await.unwrap()).unwrap();
    let (mut board, mut happened) = ClientState::new(Stores::memory());
    board.connects(link.clone());
    let name = None;
    let doing = board.does(SignsIn { connector, name });
    let is_its = |its: &SignsIn| its.connector == connector;
    assert!(board.is_doing(is_its) && board.page_of(is_its).is_none());
    while board.is_doing(is_its) {
        let it = happened.recv().await.expect("the board is there");
        for notice in board.happened(it) {
            let Notice::Opens(url) = notice else { continue };
            assert_eq!(board.page_of(is_its), Some(&*url));
            let (site, asked) = url
                .strip_prefix("http://")
                .and_then(|it| it.split_once('/'))
                .unwrap();
            let mut there = TcpStream::connect(site).await.unwrap();
            let asked = format!("GET /{asked} HTTP/1.1\r\n\r\n");
            there.write_all(asked.as_bytes()).await.unwrap();
        }
    }
    assert_eq!(doing.ended().await, Some(Ok(Arc::new(SignedIn::Yes))));
    assert_eq!(connector_in(&link.index().await.unwrap()), None);
}

#[tokio::test]
async fn a_yes_to_some_skills_names_them_and_only_what_was_asked_can_be_read() {
    let mock = Mock::new(Scenario::Permissions, Pacing::Instant);
    let link = mock.link(Handle::current());
    let index = link.index().await.unwrap();
    let title = "Turn on 4 skills from acme/skills?";
    let found = index.permissions.iter().find(|(_, its)| its.title == title);
    let (permission, thread) = found.map(|(id, its)| (*id, its.thread)).unwrap();
    let asked = link.ask(GetPermission { permission }).await.unwrap();
    let skill = &asked.question.skills[0];
    let reads = |id: &str, sum: &str| ReadRequestedSkill {
        permission,
        id: id.to_owned(),
        sum: sum.to_owned(),
    };
    let read = link.ask(reads(&skill.id, &skill.sum)).await.unwrap();
    assert_eq!((&read.name, &read.sum), (&skill.name, &skill.sum));
    assert!(link.ask(reads(&skill.id, "another")).await.is_err());
    assert!(link.ask(reads("another", &skill.sum)).await.is_err());

    let unknown = ["another".to_owned()].into();
    let yes = approval(permission, &asked, &unknown).unwrap();
    assert!(link.tell(yes).await.is_err());
    let left = ["changelog".to_owned(), "triage".to_owned()].into();
    let yes = approval(permission, &asked, &left).unwrap();
    assert_eq!(link.tell(yes).await.unwrap().changed, None);
    let world = mock.lock();
    let last = &world.threads[&thread].events.last().unwrap().kind;
    let says = "You turned on release-notes and db-migrate from acme/skills";
    assert!(matches!(last, EventKind::Note { text, .. } if text == says));
}

#[tokio::test]
async fn an_older_format_is_refused_before_changed_even_when_hash_is_stale() {
    let mock = Mock::new(Scenario::Permissions, Pacing::Instant);
    let link = mock.link(Handle::current());
    let index = link.index().await.unwrap();
    let title = "Turn on 4 skills from acme/skills?";
    let permission = index
        .permissions
        .iter()
        .find_map(|(id, its)| (its.title == title).then_some(*id))
        .unwrap();
    let asked = link.ask(GetPermission { permission }).await.unwrap();
    assert!(asked.format > 0);
    let err = link
        .tell(ApprovePermission {
            permission,
            hash: "stale".to_owned(),
            format: asked.format - 1,
            leaves_out: BTreeSet::new(),
            automation: None,
        })
        .await
        .unwrap_err();
    assert!(
        matches!(err, ClientError::Refused { ref message, .. } if message.contains("Update meh")),
        "{err:?}"
    );
}

#[tokio::test]
async fn sending_to_an_automation_run_preserves_promoted_automation_metadata() {
    let mock = Mock::new(Scenario::Automations, Pacing::Instant);
    let link = mock.link(Handle::current());
    let index = link.index().await.unwrap();
    let run_thread = index
        .automation_findings
        .values()
        .find_map(|f| f.thread_id)
        .expect("seeded automation run thread");
    assert!(
        index.threads[&run_thread]
            .automation
            .is_some_and(|a| !a.promoted)
    );
    link.tell(SendMessage {
        thread: run_thread,
        id: MessageId::made_at(999),
        content: vec![Block::text("Investigate this")],
        seen: None,
        reply_to: None,
    })
    .await
    .unwrap();
    let after = link.index().await.unwrap();
    assert!(
        after.threads[&run_thread]
            .automation
            .is_some_and(|a| a.promoted),
        "append_event via listed_after must preserve promoted automation metadata"
    );
}
