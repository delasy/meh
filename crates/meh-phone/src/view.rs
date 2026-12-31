use crate::{
    panel::space::shown_space, profiles, session_state::Last, settings, sign_ins, todos, usage,
};
use meh_client::{
    active_updates::{self, Mark, Row},
    automations,
    client_state::ClientState,
    compose,
    devices::{self, Shows},
    empty_states::{Moment, say},
    extensions::{InSidebar, Listed as ListedPage, Pages},
    formatting, id_across_versions, limits,
    notifications::{self, History, Line, Security},
    now_ms,
    overview::icon_or_puzzle,
    project_icon::{self, ProjectIcon},
    project_name,
    pull_request::Together,
    questions, search, sidebar,
    space_icon::{self, SpaceIcon},
    spaces,
    system::{System, device_icon},
};
use meh_link::{
    api::{Index, Listed, Scope, automations::RunStatus, profiles::Room},
    placement,
    shared::ToolOwner,
};
use meh_proto::{
    id::{DeviceId, ProjectId, SpaceId, ThreadId},
    thread::{State, ThreadTarget},
    ui::{PageUnread, Tone},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const WHAT_MANAGES: [&str; 4] = ["act", "button", "sign_in", "sign_in_button"];
const IF_IT_MANAGES: [&str; 2] = ["can_sign_in", "can_sign_in_again"];

fn only_to_read(shown: Value) -> Value {
    match shown {
        Value::Array(all) => all.into_iter().map(only_to_read).collect(),
        Value::Object(its) => {
            let its = its.into_iter().map(|(name, value)| {
                let value = match &*name {
                    name if WHAT_MANAGES.contains(&name) => Value::Null,
                    name if IF_IT_MANAGES.contains(&name) => json!(false),
                    _ => only_to_read(value),
                };
                (name, value)
            });
            Value::Object(its.collect())
        }
        shown => shown,
    }
}

pub fn icon(index: &Index, device: DeviceId) -> &'static str {
    device_icon(index, device, System::of(index, device))
}

pub fn found(
    index: &Index,
    typed: &str,
    looking: &search::Looking,
    now: u64,
    connected: bool,
    can_operate: bool,
) -> Value {
    let pages = match typed.trim().is_empty() {
        true => Pages::default(),
        false => Pages::of(index, None),
    };
    let opens = |of| place(Some(index), of, can_operate).is_some();
    let icons = Icons::of(index);
    let groups = search::groups_of(index, typed, looking, &pages, now, opens);
    let groups = groups.into_iter().map(|group| {
        let found = group
            .found
            .into_iter()
            .map(|item| one_found(index, item, &icons, connected, can_operate));
        json!({"name": group.name, "found": found.collect::<Vec<_>>()})
    });
    groups.collect()
}

fn place(index: Option<&Index>, of: sidebar::Place, can_operate: bool) -> Option<Value> {
    use sidebar::Page;
    Some(match of {
        sidebar::Place::Thread(thread) => json!({"thread": thread}),
        sidebar::Place::Project(project) => json!({"project": project}),
        sidebar::Place::Artifact(id) => {
            let name = index
                .and_then(|idx| idx.artifacts.get(&id))
                .map(|s| s.name.as_str())
                .unwrap_or("Artifact");
            json!({"artifact": id, "name": name})
        }
        sidebar::Place::NewThread if can_operate => json!({"new_thread": true}),
        sidebar::Place::NewSpace if can_operate => json!({"new_space": true}),
        sidebar::Place::Settings(Page::General) => json!({"settings": "Settings"}),
        sidebar::Place::Settings(
            page @ (Page::Devices
            | Page::Profiles
            | Page::Connectors
            | Page::Skills
            | Page::Extensions),
        ) => {
            json!({"settings": page.name()})
        }
        sidebar::Place::Profile(id) => json!({"profile": id}),
        sidebar::Place::Device(id) => json!({"device": id}),
        sidebar::Place::Connector(id) => json!({"connector": id}),
        sidebar::Place::Skills(mark) => {
            let source = meh_client::skills::marked(index?, mark)?;
            json!({"skill_source": source.is.from.to_string()})
        }
        sidebar::Place::Notifications => json!({"notifications": true}),
        sidebar::Place::Extension(project, id, None) => json!({"page": id, "project": project}),
        sidebar::Place::Extension(project, id, Some(named)) => {
            json!({"page": id, "named": named, "project": project})
        }
        sidebar::Place::PageOfAccount(id, None) => json!({"page": id}),
        sidebar::Place::PageOfAccount(id, Some(named)) => json!({"page": id, "named": named}),
        _ => return None,
    })
}

pub(crate) fn project_icon_json(icon: &ProjectIcon) -> Value {
    match icon {
        ProjectIcon::Monogram { label, tint, image } => {
            let mut obj = json!({
                "kind": "monogram",
                "label": label,
                "tint": tint,
            });
            if let Some(image) = image {
                obj["image_sum"] = json!(image.sum);
                obj["fades_on_dark"] = json!(image.fades_on_dark);
                obj["fades_on_light"] = json!(image.fades_on_light);
            }
            obj
        }
        ProjectIcon::Chat => json!({
            "kind": "chat",
        }),
    }
}

pub(crate) fn space_icon_json(icon: &SpaceIcon) -> Value {
    let SpaceIcon {
        label,
        tint,
        glyph,
        image,
    } = icon;
    json!({
        "kind": "space",
        "label": label,
        "tint": tint,
        "glyph": glyph,
        "image_sum": image.as_ref().map(|its| &its.sum),
        "fades_on_dark": image.as_ref().map(|its| its.fades_on_dark),
        "fades_on_light": image.as_ref().map(|its| its.fades_on_light),
    })
}

struct Icons {
    projects: BTreeMap<ProjectId, ProjectIcon>,
    spaces: BTreeMap<SpaceId, SpaceIcon>,
}

impl Icons {
    fn of(index: &Index) -> Self {
        Self {
            projects: project_icon::all(&index.state.projects),
            spaces: space_icon::all(&index.spaces),
        }
    }

    fn tile(&self, target: ThreadTarget) -> Option<Value> {
        match target {
            ThreadTarget::Project(id) => self.projects.get(&id).map(project_icon_json),
            ThreadTarget::Space(id) => self.spaces.get(&id).map(space_icon_json),
            ThreadTarget::Chat(_) => Some(project_icon_json(&ProjectIcon::Chat)),
        }
    }
}

fn one_found(
    index: &Index,
    found: search::Found,
    icons: &Icons,
    connected: bool,
    can_operate: bool,
) -> Value {
    let project_tile = match found.place {
        sidebar::Place::Project(id) | sidebar::Place::ProjectSettings(id) => icons.tile(id.into()),
        sidebar::Place::Thread(id) => {
            let target = index.threads.get(&id).map(|listed| listed.target);
            let target = target.filter(|target| target.space().is_some());
            target.and_then(|target| icons.tile(target))
        }
        _ => None,
    };
    let place = place(Some(index), found.place, can_operate);
    let icon = if project_tile.is_some() {
        None
    } else {
        found.icon.as_deref().map(icon_or_puzzle)
    };
    let title = found.title;
    let mut row = match found.is {
        search::Is::Elsewhere { kind } => {
            json!({"place": place, "title": title, "icon": icon, "detail": kind})
        }
        search::Is::Thread(its) => json!({
            "place": place,
            "title": title,
            "icon": icon,
            "detail": its.within,
            "age": its.age,
            "archived": its.is_archived,
            "state": its.mark,
            "working": its.mark == State::Working && connected,
        }),
    };
    if let Some(tile) = project_tile {
        row["project_icon"] = tile;
    }
    row
}

fn thread_aloud(row: &sidebar::Row) -> String {
    let mut words = row.title.clone();
    if row.space.is_some() {
        words.push_str(", space");
    } else if !row.project_name.is_empty() {
        words.push_str(", in ");
        words.push_str(&row.project_name);
    }
    for detail in [row.says, row.asks.as_deref().unwrap_or_default()] {
        if !detail.is_empty() {
            words.push_str(", ");
            words.push_str(detail);
        }
    }
    words
}

const EMPTY_SPACE_PROMPT: &str = "What should we work on?";

fn space(board: &ClientState, thread: ThreadId, last: &Last, now: u64) -> Option<Value> {
    let index = &*board.index;
    let (id, its) = shown_space(index, thread)?;
    let owner = index.device(its.owner_device_id);
    let start = board.space_start(thread);
    let start = start.filter(|_| !its.unavailable);
    let notice = start.as_ref();
    let notice = notice.and_then(|(_, start)| compose::space::notice(index, id, start, now));
    let view = spaces::is_main_thread(index, thread)
        .then(|| spaces::conversation_view(index, thread, last.space_transcript()));
    Some(json!({
        "where": spaces::where_it_is(index, its),
        "device_name": index.state.device_name(its.owner_device_id),
        "device_icon": icon(index, its.owner_device_id),
        "device_state": devices::in_a_word(owner.is),
        "online": owner.is_online(),
        "unavailable": spaces::why_unavailable(index, its),
        "has_begun": spaces::can_archive(index, its),
        "picks_its_model": start.is_some(),
        "notice": notice,
        "view": view,
    }))
}

fn prompt(board: &ClientState, thread: ThreadId, listed: &Listed) -> String {
    match board.space_start(thread) {
        Some(_) => EMPTY_SPACE_PROMPT.to_owned(),
        None => compose::prompt(&board.index, listed),
    }
}

fn marks(marks: sidebar::Marks) -> Value {
    let (does, icon) = match marks {
        sidebar::Marks::Read => ("read", "check-check"),
        sidebar::Marks::Unread => ("unread", "circle-dot"),
    };
    json!({"do": does, "icon": icon, "words": marks.words()})
}

fn moves(board: &ClientState, showing: &sidebar::Showing, thread: ThreadId) -> Vec<Value> {
    let directions = [
        (sidebar::Direction::Up, "move_up", "Move up"),
        (sidebar::Direction::Down, "move_down", "Move down"),
    ];
    let moves = directions
        .into_iter()
        .filter_map(|(direction, does, name)| {
            board.move_by_one(showing, thread, direction)?;
            Some(json!({"do": does, "name": name}))
        });
    moves.collect()
}

fn drop_targets(
    board: &ClientState,
    sections: &[sidebar::Section],
    thread: ThreadId,
) -> Vec<Value> {
    let targets = board.drop_targets(sections, thread).into_iter();
    let targets = targets.map(|target| {
        json!({
            "group": target.group.id(),
            "has_places": target.action.has_places(),
            "unchanged": target.unchanged,
        })
    });
    targets.collect()
}

fn lines(index: &Index, all: Vec<Line>) -> Vec<Value> {
    let said = all.into_iter().map(|line| {
        let mut said = json!(line);
        let logo = line.logo.as_ref();
        said["logo"] = json!(logo.map(|logo| crate::todos::drawing(index, logo)));
        said["is_unread"] = json!(line.is_unread());
        said["aloud"] = json!(line.aloud());
        said["takes_a_click"] = json!(line.takes_a_click());
        said["in_short"] = json!(line.security.as_ref().and_then(Security::in_short));
        said
    });
    said.collect()
}

fn updates(index: &Index, rows: &[Row]) -> Vec<Value> {
    let said = rows.iter().map(|row| {
        json!({
            "key": row.what.to_string(),
            "logo": crate::todos::drawing(index, &row.logo),
            "name": row.name,
            "version": row.version,
            "status": row.status(),
            "aloud": row.aloud(),
            "stage": match row.shows {
                Shows::Ready | Shows::Waiting => "waiting",
                Shows::Sending(_) | Shows::Restarting | Shows::Proving => "going",
                Shows::Updated => "done",
            },
            "share": row.percent().map(|percent| f64::from(percent) / 100.),
        })
    });
    said.collect()
}

fn mark(mark: Mark) -> &'static str {
    match mark {
        Mark::Turning => "turning",
        Mark::Waiting => "waiting",
    }
}

pub struct Context<'a> {
    pub own: DeviceId,
    pub showing: &'a sidebar::Showing,
    pub page_project: Option<ProjectId>,
    pub last_project: Option<ProjectId>,
    pub history: Option<&'a History>,
    pub in_browser: Option<ToolOwner>,
    pub synced: bool,
    pub disconnected: bool,
    pub notify_finished: bool,
    pub last: &'a Last,
}

fn unread_tone(unread: PageUnread) -> &'static str {
    match unread.tone {
        Some(Tone::Bad) => "bad",
        Some(Tone::Warn) => "warn",
        Some(Tone::Good) => "good",
        None | Some(Tone::Unknown) => "news",
    }
}

fn sidebar_page(its: &ListedPage) -> Option<Value> {
    let id = match its.page {
        None => its.extension.to_string(),
        Some(page) => format!("{}/{page}", its.extension),
    };
    Some(json!({
        "id": id,
        "extension": its.extension,
        "page": its.page,
        "name": its.name,
        "by": its.by,
        "icon": icon_or_puzzle(&its.icon),
        "place": place(None, its.place, false)?,
        "pinned": its.is_pinned,
        "unread": its.unread.map(unread_tone),
    }))
}

pub fn build(board: &ClientState, ctx: &Context<'_>) -> Value {
    let Context {
        own,
        showing,
        page_project,
        last_project,
        history,
        in_browser,
        synced,
        disconnected,
        notify_finished,
        last,
    } = *ctx;
    let (index, now) = (&*board.index, now_ms());
    let as_of = board.as_of();
    let underway = active_updates::rows(as_of.is_none().then_some(index), None);
    let here = showing
        .open
        .and_then(|id| index.threads.get(&id))
        .and_then(|its| its.target.project())
        .or(page_project);
    let all_pages = Pages::of(index, here);
    let in_sidebar = InSidebar::new(index, &all_pages, last_project);
    let pages: Vec<Value> = in_sidebar.pinned().filter_map(sidebar_page).collect();
    let project = in_sidebar.project.map(|id| project_name(index, id));
    let page_groups: Vec<Value> = [
        ("Across your projects".to_owned(), &in_sidebar.of_accounts),
        (
            format!("In {}", project.unwrap_or_default()),
            &in_sidebar.of_a_project,
        ),
    ]
    .into_iter()
    .filter(|(_, its)| !its.is_empty())
    .filter_map(|(name, its)| {
        let pages: Vec<Value> = its.iter().filter_map(sidebar_page).collect();
        (!pages.is_empty()).then(|| json!({"name": name, "pages": pages}))
    })
    .collect();
    let unpinned_pages_unread = in_sidebar.unpinned_unread().map(unread_tone);
    let own_may = |scope: Scope| {
        meh_client::devices::may(index, own, meh_link::pairing::DeviceKind::Phone, scope)
    };
    let can_operate = own_may(Scope::Operate);
    let listed = sidebar::sections(index, showing, now);
    let sections: Vec<Value> = listed
        .iter()
        .map(|section| {
            let group = section.group.id();
            let rows: Vec<Value> = section
                .rows
                .iter()
                .map(|row| {
                    let of_space = row.space.as_ref().map(|its| space_icon_json(&its.icon));
                    let project_icon =
                        of_space.unwrap_or_else(|| project_icon_json(&row.project_icon));
                    let (space_id, artifacts, total_artifacts, artifacts_expanded) = match row
                        .space
                        .as_ref()
                    {
                        Some(space) => {
                            let list: Vec<Value> = space
                                .artifacts
                                .iter()
                                .map(|art| {
                                    let pinned =
                                        index.state.artifacts_pinned.get(&art.id) == Some(&true);
                                    let can_pin = pinned
                                        || index.artifacts.get(&art.id).is_some_and(|summary| {
                                            summary.archived_at_ms.is_none()
                                                && !matches!(
                                                    summary.scope,
                                                    meh_proto::artifact::ArtifactScope::Thread(_)
                                                )
                                        });
                                    json!({
                                        "id": art.id,
                                        "name": art.name,
                                        "icon": art.icon,
                                        "has_errors": art.has_errors,
                                        "pinned": pinned,
                                        "can_pin": can_pin,
                                    })
                                })
                                .collect();
                            let is_active = showing.is_space_active(index, space.id, row.thread);
                            let expanded = space.total_artifacts > 0
                                && showing.is_space_expanded(space.id, is_active);
                            (Some(space.id), list, space.total_artifacts, expanded)
                        }
                        None => (None, Vec::new(), 0, false),
                    };
                    json!({
                        "id": format!("row:{group}:{}", row.thread),
                        "thread": row.thread,
                        "title": row.title,
                        "state": row.state,
                        "for_you": row.state.is_for_you(),
                        "working": row.state == State::Working && synced && !disconnected,
                        "says": row.says,
                        "aloud": thread_aloud(row),
                        "project": row.project_name,
                        "project_id": id_across_versions(row.target),
                        "project_icon": project_icon,
                        "asks": row.asks,
                        "detail": row.detail,
                        "pr": row.pr,
                        "moves": moves(board, showing, row.thread),
                        "drop_targets": drop_targets(board, &listed, row.thread),
                        "space_id": space_id,
                        "artifacts": artifacts,
                        "total_artifacts": total_artifacts,
                        "artifacts_expanded": artifacts_expanded,
                    })
                })
                .collect();
            let hides = section.hides.filter(|hidden| hidden.state.is_for_you());
            json!({
                "id": group,
                "name": section.name,
                "group": group,
                "folded": section.is_folded,
                "hides": hides.map(|hidden| json!({"state": hidden.state, "says": hidden.says})),
                "rows": rows,
            })
        })
        .collect();
    let asks_to_archive = questions::before_archiving_each(index);
    let icons = Icons::of(index);
    let is_hidden = |id: &ThreadId| {
        let listed = index.threads.get(id);
        listed.is_some_and(|listed| spaces::is_hidden(index, listed.target))
    };
    let can_open: BTreeSet<_> = index.state.once_for_each_key().map(|(id, _)| *id).collect();
    let can_create_space = can_operate && spaces::can_create(index);
    let threads: serde_json::Map<String, Value> = index
        .threads
        .iter()
        .filter(|(id, _)| !is_hidden(id))
        .map(|(id, listed)| {
            let summary = &listed.summary;
            let profile = index.state.profiles.get(&summary.profile);
            let device = index.device(listed.worker);
            let its = index.profile(summary.profile, now);
            let room = its.room_with(&summary.choice.model);
            let room = match room.has_reset(now) {
                true => &Room::Unknown,
                false => room,
            };
            let listed_as = profiles::listed_as(&index.state, summary.profile);
            let opens = profile.filter(|_| can_open.contains(&listed_as));
            let of_profile = profile.map(|it| usage::beside_its_name(&it.name, room, now));
            let low = opens.and_then(|it| limits::thread_notice(&it.name, room, now));
            (
                id.to_string(),
                json!({
                    "title": summary.title,
                    "project": id_across_versions(listed.target).map(|id| id.to_string()).unwrap_or_default(),
                    "project_name": project_name(index, listed.target),
                    "project_icon": meh_client::icon_within(index, *id),
                    "project_tile": icons.tile(listed.target),
                    "space": space(board, *id, last, now),
                    "worker": listed.worker,
                    "worker_name": compose::name(index, listed.worker),
                    "worker_icon": icon(index, listed.worker),
                    "worker_state": devices::in_a_word(device.is),
                    "is_there": device.is_there(),
                    "online": device.is_online(),
                    "prompt": prompt(board, *id, listed),
                    "profile": listed_as,
                    "profile_name": profile.map(|it| it.name.clone()),
                    "profile_icon": profile.map(|it| meh_client::harness::agent_icon(it.harness)),
                    "profile_says": of_profile,
                    "usage_says": low,
                    "model": summary.choice.model,
                    "model_name": crate::models::says(index, summary.profile, &summary.choice),
                    "pinned": summary.pinned,
                    "archived": summary.archived.is_some(),
                    "expired": summary.has_expired(),
                    "stoppable": can_operate && listed.status.can_stop,
                    "can_set_goal": can_operate && compose::can_set_a_goal(index, listed),
                    "can_promote": can_operate && spaces::can_promote_to_space(index, *id),
                    "marks": sidebar::Marks::of(listed).map(marks),
                    "asks_to_archive": asks_to_archive.get(id),
                    "pr": Together::of(summary),
                    "in_another_project": meh_client::target_elsewhere(index, *id).is_some(),
                    "parent": summary.parent.filter(|parent| !is_hidden(parent)),
                    "parent_title": meh_client::parent(index, *id).map(|(_, title)| title),
                    "top": sidebar::top_of(index, showing, *id),
                    "last_active_ms": summary.last_active_ms,
                }),
            )
        })
        .collect();
    let projects = index.state.projects.iter();
    let projects = projects.map(|(id, project)| (*id, project.name.clone()));
    let chats = index.state.chats.iter();
    let chats = chats.map(|(id, chat)| (id.as_project(), chat.name()));
    let projects: BTreeMap<_, _> = chats.chain(projects).collect();
    let projects = projects.into_iter();
    let projects: Vec<_> = projects
        .map(|(id, name)| json!({"id": id, "name": name}))
        .collect();
    let manages = own_may(Scope::Manage);
    let profiles = profiles::list(index);
    let groups = placement::groups(&index.state);
    let agent_choices = profiles::agent_choices(&index.state);
    let todos = todos::view(index, own, in_browser, history, now);
    let gateway = board.link.as_ref().map(|link| link.paired().gateway);
    let devices = crate::devices::list(index, own, gateway, now);
    let was_here = last.left().is_some() && board.knows_a_list();
    let last = was_here.then(|| {
        let thread = last.thread().filter(|its| {
            index
                .threads
                .get(its)
                .is_some_and(|listed| !is_hidden(its) && !automations::is_unpromoted_run(listed))
        });
        json!({"thread": thread, "covered": last.is_covered()})
    });
    let automation_findings: Vec<Value> = automations::all_findings(index)
        .into_iter()
        .map(|finding| {
            let is_error = finding.status.is_failure() || finding.status == RunStatus::SkippedDrift;
            let summary = automations::finding_body(finding);
            let owner_name = automations::owner_name(index, finding.owner);
            let when = formatting::age(automations::finding_timestamp_ms(finding), now);
            let aloud = [
                finding.automation_name.as_str(),
                owner_name.as_str(),
                summary.as_str(),
                when.as_str(),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
            json!({
                "id": finding.id,
                "automation_id": finding.automation_id,
                "automation_name": finding.automation_name,
                "owner_name": owner_name,
                "thread": finding.thread_id,
                "is_error": is_error,
                "status_label": automations::describe_run_status(finding.status),
                "summary": summary,
                "when": when,
                "can_dismiss": can_operate,
                "aloud": aloud,
            })
        })
        .collect();
    let [profiles, todos, devices] = [json!(profiles), todos, json!(devices)]
        .map(|all| if manages { all } else { only_to_read(all) });
    let stale = as_of.is_some() || !board.is_up_to_date();
    let connectors = settings::connectors(index, in_browser, manages, stale);
    let skill_sources = settings::skill_sources(index, manages, stale, now);
    let extensions = settings::extensions(index, in_browser, manages, stale);
    let settings_summary = settings::summary(settings::SummaryInputs {
        devices: devices.as_array().map_or(&[], Vec::as_slice),
        profiles: profiles.as_array().map_or(&[], Vec::as_slice),
        connectors: &connectors,
        skill_sources: &skill_sources,
        extensions: &extensions,
        manages,
        stale,
        notify_finished,
    });
    let mut words: Vec<_> = index.state.words.iter().collect();
    words.sort_by_key(|(word, _)| word.to_lowercase());
    let words: Vec<Value> = words
        .into_iter()
        .map(|(word, of)| json!({"word": word, "heard_as": of.heard_as}))
        .collect();
    let mut pinned_artifacts: Vec<_> = index
        .state
        .artifacts_pinned
        .iter()
        .filter(|(_, pinned)| **pinned)
        .filter_map(|(id, _)| index.artifacts.get(id))
        .filter(|summary| summary.archived_at_ms.is_none())
        .collect();
    pinned_artifacts.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    let pinned_artifacts: Vec<Value> = pinned_artifacts
        .into_iter()
        .map(|summary| {
            let thread = match summary.scope {
                meh_proto::artifact::ArtifactScope::Thread(t) if index.threads.contains_key(&t) => {
                    Some(t)
                }
                _ => None,
            };
            json!({
                "id": summary.id,
                "name": summary.name,
                "icon": summary.icon.as_deref().unwrap_or("layout-grid"),
                "thread": thread,
            })
        })
        .collect();
    let global_artifacts: Vec<Value> = meh_client::artifact_store::global_artifacts(index, false)
        .into_iter()
        .map(|summary| {
            json!({
                "id": summary.id,
                "name": summary.name,
                "icon": summary.icon.as_deref().unwrap_or("layout-grid"),
                "version": summary.latest_version,
                "pinned": index.state.artifacts_pinned.get(&summary.id) == Some(&true),
            })
        })
        .collect();
    let history_json = history.map(|all| {
        let days = all.days(index, now);
        let can_clear = days
            .iter()
            .any(|day| notifications::can_be_cleared(&day.lines));
        let has_todos = todos.as_array().is_some_and(|rows| !rows.is_empty());
        let has_findings = !all.is_security() && !automation_findings.is_empty();
        let is_empty = days.is_empty() && !has_todos && !has_findings;
        let not_yet = board.has_no_list_yet().filter(|_| is_empty);
        let ends_with = not_yet.or_else(|| all.ends_with(is_empty));
        let days = days.into_iter();
        let days = days.map(|day| json!({"name": day.name, "lines": lines(index, day.lines)}));
        let days: Vec<_> = days.collect();
        json!({
            "is_security": all.is_security(),
            "days": days,
            "complete": all.is_complete(),
            "can_clear": can_clear && !all.is_security(),
            "ends_with": ends_with,
        })
    });
    let mut view = json!({
        "heard": "view",
        "synced": synced,
        "greeting": say(Moment::NewThread, now_ms()),
        "all_quiet": say(Moment::AllQuiet, now_ms()),
        "workers": index.workers.len(),
        "pages": pages,
        "pinned_artifacts": pinned_artifacts,
        "global_artifacts": global_artifacts,
        "page_groups": page_groups,
        "unpinned_pages_unread": unpinned_pages_unread,
        "sections": sections,
        "can_reorder_threads": board.can_reorder_threads(),
        "waiting": sidebar::waiting(index),
        "last": last,
        "threads": threads,
        "projects": projects,
        "devices": devices,
        "devices_say": as_of.clone().unwrap_or_else(|| crate::devices::online(index)),
        "devices_are_old": as_of.is_some(),
        "manages": manages,
        "can_operate": can_operate,
        "can_create_space": can_create_space,
        "words": words,
        "profiles": profiles,
        "todos": todos,
        "sign_ins": meh_client::sign_ins::wanted(index)
            .filter(|_| manages)
            .map(sign_ins::id)
            .collect::<Vec<_>>(),
        "groups": groups,
        "agent_choices": agent_choices,
        "ways_to_pay": profiles::ways_to_pay(&index.state),
        "news": notifications::news(index, own),
        "updates": updates(index, &underway),
        "updating": active_updates::mark(&underway).map(mark),
        "unread": lines(index, notifications::unread(index, now)),
        "automation_findings": automation_findings,
        "push_relay": !index.state.no_push_relay,
        "new_needs_project": board.drafts().needs_project(),
        "history": history_json,
    });
    if let Some(map) = view.as_object_mut() {
        map.insert("connectors".into(), json!(connectors));
        map.insert("skill_sources".into(), json!(skill_sources));
        map.insert("extensions".into(), json!(extensions));
        map.insert("settings".into(), settings_summary);
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;
    use meh_client::{client_state::Stores, tabs::SpacePanel};
    use meh_link::api::{DerivedStates, Listed, WorkerInfo, profiles::ProfileState, views::Inside};
    use meh_proto::{
        event::PrStatus,
        extension::{InstalledExtension, Package},
        id::{ProjectId, ThreadId},
        profile::Harness,
    };
    use meh_testing::PatchSummary as _;
    use std::collections::BTreeMap;

    fn board(index: &Index) -> ClientState {
        let (mut board, _) = ClientState::new(Stores::memory());
        board.index.beneath(|its| its.clone_from(index));
        board
    }

    #[test]
    fn it_finds_only_what_a_phone_can_open() {
        let index = Index::default();
        let titles = |typed| {
            let found = found(&index, typed, &search::Looking::default(), 0, true, true);
            let groups = found.as_array().unwrap().iter();
            let rows = groups.flat_map(|group| group["found"].as_array().unwrap());
            let titles = rows.map(|row| row["title"].as_str().unwrap().to_owned());
            titles.collect::<Vec<_>>()
        };
        assert_eq!(titles("notifications"), ["Inbox"]);
        assert_eq!(titles("activity"), [""; 0]);
        assert_eq!(titles(""), ["New thread", "Inbox"]);
        assert_eq!(titles("add a device"), [""; 0]);
        let settings = [
            "Connectors settings",
            "Devices settings",
            "General settings",
            "Profiles settings",
            "Skills settings",
        ];
        let mut found = titles("settings");
        found.sort();
        assert_eq!(found, settings);
        assert_eq!(titles("extensions"), ["Extensions settings"]);
    }

    fn thread(project: ProjectId, title: &str, parent: Option<ThreadId>, running: bool) -> Listed {
        let summary = json!({
            "seq": 1, "title": title, "profile": meh_proto::id::ProfileId::made_at(1),
            "choice": {"model": "opus", "effort": null}, "parent": parent, "running": running,
            "question": null, "waiting_since_ms": null, "paused_until_ms": null,
            "auto_resume": false, "failed": false, "pr": null,
            "usage": meh_proto::event::Usage::default(), "last_active_ms": 0,
        });
        Listed::new(
            DeviceId::made_at(1),
            project,
            serde_json::from_value(summary).expect("a summary"),
        )
    }

    #[test]
    fn a_row_says_what_the_desktop_draws_from() {
        let mut index = Index::default();
        let project = ProjectId::made_at(1);
        let (parent, child) = (ThreadId::made_at(1), ThreadId::made_at(2));
        index
            .threads
            .insert(parent, thread(project, "Above", None, false));
        index
            .threads
            .insert(child, thread(project, "Below", Some(parent), true));
        index
            .state
            .projects
            .insert(project, meh_link::shared::Project::default());
        let profile_id = index.threads[&child].summary.profile;
        index.state.profiles.insert(
            profile_id,
            meh_link::shared::Profile {
                name: "Work Claude".into(),
                harness: Harness::ClaudeCode,
                account: meh_proto::profile::Account::Subscription {
                    email: None,
                    plan: None,
                    organization: None,
                },
                group: None,
            },
        );
        let showing = sidebar::Showing {
            open: Some(child),
            ..sidebar::Showing::default()
        };
        let last = Last::default();
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: None,
                last_project: None,
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );
        let rows = &view["sections"][0]["rows"];
        assert_eq!(rows.as_array().map(Vec::len), Some(1));
        assert_eq!(rows[0]["thread"], json!(parent));
        assert_eq!(rows[0]["working"], true);
        assert_eq!(rows[0]["state"], "working");
        assert_eq!(view["threads"][parent.to_string()]["top"], json!(parent));
        assert_eq!(view["threads"][child.to_string()]["top"], json!(parent));
        assert_eq!(view["threads"][parent.to_string()]["stoppable"], false);
        assert_eq!(view["threads"][child.to_string()]["stoppable"], true);
        let asks = |thread: ThreadId| &view["threads"][thread.to_string()]["asks_to_archive"];
        assert_eq!(asks(parent)["text"], "1 subthread is running.");
        assert_eq!(asks(child)["text"], "It's running.");
        let child_info = &view["threads"][child.to_string()];
        assert_eq!(child_info["in_another_project"], false);
        assert_eq!(child_info["profile"], json!(profile_id));
        assert_eq!(child_info["profile_name"], "Work Claude");
        assert_eq!(child_info["profile_says"], "Work Claude");
        assert_eq!(child_info["usage_says"], Value::Null);

        let mut says = |resets_at_ms: u64| {
            let room = Room::Left {
                percent: 9.0,
                window: "5-hour".into(),
                as_of_ms: now_ms(),
                resets_at_ms: Some(resets_at_ms),
            };
            let its = ProfileState {
                room,
                ..ProfileState::default()
            };
            let said_by_the_gateway = DerivedStates {
                profiles: [(profile_id, its)].into(),
                ..DerivedStates::default()
            };
            index.states = Some(said_by_the_gateway);
            let (own, showing, last) = (
                DeviceId::made_at(9),
                sidebar::Showing::default(),
                Last::default(),
            );
            let view = build(
                &board(&index),
                &Context {
                    own,
                    showing: &showing,
                    page_project: None,
                    last_project: None,
                    history: None,
                    in_browser: None,
                    synced: true,
                    disconnected: false,
                    notify_finished: true,
                    last: &last,
                },
            );
            let its = &view["threads"][child.to_string()];
            ["profile_says", "usage_says"].map(|what| its[what].clone())
        };
        let low = [json!("Work Claude, 9% left"), json!("9% of 5-hour left")];
        assert_eq!(says(now_ms() + 3_600_000), low);
        assert_eq!(says(now_ms() - 1), [json!("Work Claude"), Value::Null]);
        assert_eq!(child_info["profile_icon"], "agent-claude");
        assert_eq!(child_info["model_name"], "Opus");
    }

    #[test]
    fn a_device_that_updates_isnt_away() {
        let (mut index, id) = (Index::default(), ThreadId::made_at(1));
        let listed = thread(ProjectId::made_at(1), "Fix it", None, true);
        let worker = listed.worker;
        index.threads.insert(id, listed);
        index.workers.insert(worker, WorkerInfo::default());
        let its = |index: &Index| {
            let (showing, last) = (sidebar::Showing::default(), Last::default());
            let view = build(
                &board(index),
                &Context {
                    own: DeviceId::made_at(9),
                    showing: &showing,
                    page_project: None,
                    last_project: None,
                    history: None,
                    in_browser: None,
                    synced: true,
                    disconnected: false,
                    notify_finished: true,
                    last: &last,
                },
            );
            let thread = &view["threads"][id.to_string()];
            ["is_there", "worker_state"].map(|what| thread[what].clone())
        };
        assert_eq!(its(&index), [json!(false), json!("Offline")]);
        let info = index.workers.get_mut(&worker).expect("it's there");
        info.update.is_restarting = true;
        assert_eq!(its(&index), [json!(true), json!("Updating")]);
    }

    #[test]
    fn a_message_goes_out_at_a_time_only_when_its_limit_says_when() {
        let goes_out = |change: fn(&mut meh_proto::thread::Summary)| {
            let (mut index, id) = (Index::default(), ThreadId::made_at(1));
            let mut listed = thread(ProjectId::made_at(1), "Fix it", None, false);
            listed.changes(|summary| {
                summary.patch("paused_until_ms", 9);
                summary.patch("auto_resume", true);
                change(summary);
            });
            index.threads.insert(id, listed);
            let (showing, last) = (sidebar::Showing::default(), Last::default());
            let view = build(
                &board(&index),
                &Context {
                    own: DeviceId::made_at(9),
                    showing: &showing,
                    page_project: None,
                    last_project: None,
                    history: None,
                    in_browser: None,
                    synced: true,
                    disconnected: false,
                    notify_finished: true,
                    last: &last,
                },
            );
            view["threads"][id.to_string()]["prompt"].clone()
        };
        let waits = format!(
            "Reply. It'll go out at {}",
            meh_client::formatting::clock(9)
        );
        assert_eq!(goes_out(|_| {}), json!(waits));
        assert_eq!(goes_out(|s| s.patch("auto_resume", false)), json!("Reply"));
    }

    #[test]
    fn an_archived_thread_that_was_found_has_its_icon_and_its_age() {
        let project = ProjectId::made_at(1);
        let mut index = Index::default();
        let mut old = thread(project, "Fix the token", None, false);
        old.summary.archived = Some(meh_proto::event::Archived::ByHand);
        old.summary.last_active_ms = 0;
        let id = ThreadId::made_at(1);
        index.threads.insert(id, old);
        let day = 24 * 60 * 60 * 1000;
        let view = found(
            &index,
            "token",
            &search::Looking::default(),
            3 * day,
            true,
            true,
        );
        assert_eq!(view[0]["name"], "Threads");
        let its = &view[0]["found"][0];
        assert_eq!(its["place"]["thread"], json!(id));
        assert_eq!(
            (&its["icon"], &its["age"]),
            (&json!("archive"), &json!("3d"))
        );
        assert_eq!(its["archived"], true);

        let running_id = ThreadId::made_at(2);
        index
            .threads
            .insert(running_id, thread(project, "Active token job", None, true));
        let online = found(
            &index,
            "Active",
            &search::Looking::default(),
            3 * day,
            true,
            true,
        );
        assert_eq!(online[0]["found"][0]["working"], true);
        let offline = found(
            &index,
            "Active",
            &search::Looking::default(),
            3 * day,
            false,
            true,
        );
        assert_eq!(offline[0]["found"][0]["working"], false);
    }

    #[test]
    fn the_phone_has_every_icon_it_is_told_to_draw() {
        let index = Index::default();
        let groups = search::groups(
            &index,
            "e",
            &search::Looking::default(),
            &Pages::default(),
            0,
        );
        let found = groups.iter().flat_map(|group| &group.found);
        let places = found.filter_map(|found| found.icon.as_deref());
        let systems = System::ALL.map(System::icon);
        let devices = [
            "smartphone",
            "terminal",
            "laptop",
            "server",
            "plug",
            "folder",
            "bell",
            "check",
            "check-check",
            "archive",
            "archive-restore",
            "circle-dot",
            "chevron-left",
            "brush-cleaning",
            "log-in",
            "message-circle-question-mark",
            "circle-alert",
            "circle-check",
            "book-open",
            "layout-grid",
            "pin",
            "pinned",
            "pin-off",
        ];
        let pull_requests = PrStatus::ALL.map(meh_proto::pr::display::icon);
        let agents: Vec<String> = Harness::IN_MEH
            .into_iter()
            .map(meh_client::harness::agent_icon)
            .collect();
        let all: Vec<&str> = places
            .chain(systems)
            .chain(devices)
            .chain(pull_requests)
            .chain(meh_link::api::spaces::GLYPHS)
            .chain(meh_link::api::permissions::ICONS)
            .chain([SpacePanel::Brief, SpacePanel::Memory, SpacePanel::Files].map(SpacePanel::icon))
            .chain(agents.iter().map(String::as_str))
            .collect();
        assert!(all.len() > systems.len() + devices.len());
        for icon in all {
            crate::tests::assert_drawing(icon);
        }
    }

    #[test]
    fn the_phone_has_the_icon_of_every_page_and_panel_we_ship() {
        let mut state = meh_link::shared::State::default();
        for name in meh_bundle::names() {
            let package = Package::new(meh_bundle::manifest(name), "");
            let kept = InstalledExtension::without_files(&package);
            state.extensions.insert(name.to_owned(), kept);
        }
        let places = state.views(&BTreeMap::new());
        let views = places
            .into_iter()
            .filter(|its| its.inside != Inside::Settings);
        let icons: Vec<_> = views.map(|its| its.icon).collect();
        assert!(!icons.is_empty());
        for icon in icons {
            crate::tests::assert_drawing(&icon);
        }
    }

    #[test]
    fn the_phone_draws_the_buttons_of_every_extension_we_ship() {
        let programs = meh_bundle::names().filter_map(|name| {
            let mut package = meh_bundle::package(name);
            package.files.remove("server.mjs")
        });
        let mut drawn = 0;
        for program in programs {
            for icon in program.split("icon: \"").skip(1) {
                let icon = icon.split('"').next().unwrap_or_default();
                crate::tests::assert_drawing(icon);
                drawn += 1;
            }
        }
        assert!(drawn > 0);
    }

    #[test]
    fn a_phone_that_doesnt_manage_sees_it_all_without_the_buttons() {
        let own = DeviceId::made_at(9);
        let shown = json!({"id": 1, "act": "update", "can_sign_in": true,
            "devices": [{"name": "gpu", "sign_in": 2, "can_sign_in_again": true}]});
        let read = json!({"id": 1, "act": null, "can_sign_in": false,
            "devices": [{"name": "gpu", "sign_in": null, "can_sign_in_again": false}]});
        assert_eq!(only_to_read(shown), read);

        let mut index = Index::default();
        let mut phone = meh_link::shared::Device::new(
            "phone".into(),
            meh_link::pairing::DeviceKind::Phone,
            meh_link::keys::DeviceKey::generate().public(),
        );
        let manages = |index: &Index| {
            let (showing, last) = (sidebar::Showing::default(), Last::default());
            let view = build(
                &board(index),
                &Context {
                    own,
                    showing: &showing,
                    page_project: None,
                    last_project: None,
                    history: None,
                    in_browser: None,
                    synced: true,
                    disconnected: false,
                    notify_finished: true,
                    last: &last,
                },
            );
            view["manages"] == true
        };
        assert!(manages(&index), "an older gateway has no switches");
        index.state.devices.insert(own, phone.clone());
        assert!(manages(&index));
        phone.turn(Scope::Manage, false);
        index.state.devices.insert(own, phone);
        assert!(!manages(&index));
    }

    #[test]
    fn pinned_extension_pages_are_listed_in_the_phone_view() {
        let mut index = Index::default();
        let project = ProjectId::made_at(1);
        index
            .state
            .projects
            .insert(project, meh_link::shared::Project::default());
        let manifest = json!({
            "extensions": {
                "tools.meh": {
                    "api": 17,
                    "page": {
                        "name": "Board",
                        "icon": "kanban"
                    }
                }
            }
        })
        .to_string();
        let kept = InstalledExtension::without_files(&Package::new(manifest, ""));
        let ext_id: meh_proto::extension::ExtensionId = "board".parse().unwrap();
        index.state.extensions.insert("board".to_owned(), kept);
        index.state.pages_pinned.insert(ext_id, true);
        index.views = Some(index.state.views(&BTreeMap::new()));

        let (showing, last) = (sidebar::Showing::default(), Last::default());
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: None,
                last_project: None,
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );
        let pages = view["pages"].as_array().expect("pages");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0]["name"], "Board");
        assert_eq!(pages[0]["icon"], "kanban");
        assert_eq!(pages[0]["unread"], Value::Null);
        assert_eq!(
            pages[0]["place"],
            json!({"page": ext_id, "project": project})
        );

        index.pages_unread.insert(
            meh_proto::ui::PageKey::Project {
                project,
                extension: ext_id,
                page: None,
            },
            PageUnread {
                tone: Some(Tone::Warn),
            },
        );
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: None,
                last_project: None,
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );
        assert_eq!(view["pages"][0]["unread"], "warn");

        let second = ProjectId::made_at(2);
        index
            .state
            .projects
            .insert(second, meh_link::shared::Project::default());
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: Some(second),
                last_project: Some(project),
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );
        let pages = view["pages"].as_array().expect("pages");
        assert_eq!(
            pages[0]["place"],
            json!({"page": ext_id, "project": second})
        );
    }

    #[test]
    fn page_groups_and_unpinned_unread_are_listed_in_the_phone_view() {
        let mut index = Index::default();
        let project = ProjectId::made_at(1);
        index.state.projects.insert(
            project,
            meh_link::shared::Project {
                name: "meh".to_owned(),
                ..meh_link::shared::Project::default()
            },
        );
        let project_manifest = json!({
            "extensions": {
                "tools.meh": {
                    "api": 17,
                    "page": {
                        "name": "Graph",
                        "icon": "network"
                    }
                }
            }
        })
        .to_string();
        let account_manifest = json!({
            "extensions": {
                "tools.meh": {
                    "api": 19,
                    "name": "Sentry",
                    "pages": {
                        "issues": {
                            "name": "Issues",
                            "icon": "bug",
                            "of": "account"
                        },
                        "traces": {
                            "name": "Traces",
                            "icon": "activity",
                            "of": "account"
                        }
                    }
                }
            }
        })
        .to_string();
        let graph_id: meh_proto::extension::ExtensionId = "graph".parse().unwrap();
        let sentry_id: meh_proto::extension::ExtensionId = "sentry".parse().unwrap();
        let issues_id: meh_proto::extension::PageId = "issues".parse().unwrap();
        let traces_id: meh_proto::extension::PageId = "traces".parse().unwrap();
        index.state.extensions.insert(
            "graph".to_owned(),
            InstalledExtension::without_files(&Package::new(project_manifest, "")),
        );
        index.state.extensions.insert(
            "sentry".to_owned(),
            InstalledExtension::without_files(&Package::new(account_manifest, "")),
        );
        index
            .state
            .accounts
            .insert(sentry_id, meh_link::shared::SignedIn::default());
        index
            .state
            .named_pages_pinned
            .entry(sentry_id)
            .or_default()
            .insert(issues_id, true);
        index.pages_unread.insert(
            meh_proto::ui::PageKey::Account {
                extension: sentry_id,
                page: Some(issues_id),
            },
            PageUnread {
                tone: Some(Tone::Bad),
            },
        );
        index.pages_unread.insert(
            meh_proto::ui::PageKey::Account {
                extension: sentry_id,
                page: Some(traces_id),
            },
            PageUnread {
                tone: Some(Tone::Warn),
            },
        );
        index.views = Some(index.state.views(&BTreeMap::new()));

        let (showing, last) = (sidebar::Showing::default(), Last::default());
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: None,
                last_project: None,
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );

        assert_eq!(view["unpinned_pages_unread"], "warn");
        let groups = view["page_groups"].as_array().expect("page_groups");
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["name"], "Across your projects");
        assert_eq!(groups[0]["pages"].as_array().map(Vec::len), Some(2));
        assert_eq!(groups[0]["pages"][0]["name"], "Issues");
        assert_eq!(groups[0]["pages"][0]["extension"], json!(sentry_id));
        assert_eq!(groups[0]["pages"][0]["page"], json!(issues_id));
        assert_eq!(groups[0]["pages"][0]["by"], "Sentry");
        assert_eq!(groups[0]["pages"][0]["pinned"], true);
        assert_eq!(groups[0]["pages"][0]["unread"], "bad");
        assert_eq!(groups[0]["pages"][1]["name"], "Traces");
        assert_eq!(groups[0]["pages"][1]["pinned"], false);
        assert_eq!(groups[0]["pages"][1]["unread"], "warn");

        assert_eq!(groups[1]["name"], "In meh");
        assert_eq!(groups[1]["pages"][0]["name"], "Graph");
        assert_eq!(groups[1]["pages"][0]["extension"], json!(graph_id));
        assert_eq!(groups[1]["pages"][0]["page"], Value::Null);
        assert_eq!(groups[1]["pages"][0]["pinned"], false);

        index
            .state
            .named_pages_pinned
            .entry(sentry_id)
            .or_default()
            .insert(traces_id, true);
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: None,
                last_project: None,
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );
        assert_eq!(view["unpinned_pages_unread"], Value::Null);
    }

    #[test]
    fn space_view_is_exposed_only_for_the_spaces_main_thread() {
        let mut index = Index::default();
        let owner = DeviceId::made_at(1);
        let project = ProjectId::made_at(1);
        let space = SpaceId::made_at(1);
        let main_thread = ThreadId::made_at(1);
        let subthread = ThreadId::made_at(2);
        let project_thread = ThreadId::made_at(3);

        index.spaces.insert(
            space,
            meh_link::api::SpaceSummary {
                thread_id: main_thread,
                owner_device_id: owner,
                name: "Meh Spaces".into(),
                group: None,
                icon: None,
                linked_projects: BTreeSet::new(),
                inputs_rev: 0,
                has_begun: true,
                unavailable: false,
                deleting: false,
                memory_hash: None,
                files_rev: 0,
            },
        );
        let mut main = thread(project, "Meh Spaces", None, false);
        main.target = ThreadTarget::Space(space);
        index.threads.insert(main_thread, main);

        let mut sub = thread(project, "Subthread", Some(main_thread), false);
        sub.target = ThreadTarget::Space(space);
        index.threads.insert(subthread, sub);

        index.threads.insert(
            project_thread,
            thread(project, "Project thread", None, false),
        );

        let showing = sidebar::Showing::default();
        let mut last = Last::default();
        let built = |last: &Last| {
            build(
                &board(&index),
                &Context {
                    own: DeviceId::made_at(9),
                    showing: &showing,
                    page_project: None,
                    last_project: None,
                    history: None,
                    in_browser: None,
                    synced: true,
                    disconnected: false,
                    notify_finished: true,
                    last,
                },
            )
        };

        let summary_view = built(&last);
        assert_eq!(
            summary_view["threads"][main_thread.to_string()]["space"]["view"],
            "summary"
        );
        assert_eq!(
            summary_view["threads"][subthread.to_string()]["space"]["view"],
            Value::Null
        );
        assert_eq!(
            summary_view["threads"][project_thread.to_string()]["space"],
            Value::Null
        );

        last.set_space_transcript(true);
        let transcript_view = built(&last);
        assert_eq!(
            transcript_view["threads"][main_thread.to_string()]["space"]["view"],
            "transcript"
        );
        assert_eq!(
            transcript_view["threads"][subthread.to_string()]["space"]["view"],
            Value::Null
        );
    }

    #[test]
    fn space_sidebar_artifacts_report_direct_pin_eligibility() {
        let mut index = Index::default();
        let project = ProjectId::made_at(1);
        let space = SpaceId::made_at(1);
        let space_thread = ThreadId::made_at(1);
        let device = DeviceId::made_at(1);
        index.spaces.insert(
            space,
            meh_link::api::SpaceSummary {
                thread_id: space_thread,
                owner_device_id: device,
                name: "Demo Space".into(),
                group: None,
                icon: None,
                linked_projects: BTreeSet::new(),
                inputs_rev: 0,
                has_begun: true,
                unavailable: false,
                deleting: false,
                memory_hash: None,
                files_rev: 0,
            },
        );
        let mut main = thread(project, "Demo Space", None, false);
        main.target = ThreadTarget::Space(space);
        index.threads.insert(space_thread, main);

        let space_art = meh_proto::id::ArtifactId::made_at(10);
        let thread_art = meh_proto::id::ArtifactId::made_at(11);
        let mk = |id, name: &str, scope| meh_proto::artifact::ArtifactSummary {
            id,
            name: name.into(),
            kind: meh_proto::artifact::ArtifactKind::Widget,
            scope,
            state_schema_version: 1,
            latest_version: 1,
            state_rev: 1,
            is_sandboxed: false,
            icon: None,
            has_errors: false,
            archived_at_ms: None,
            created_at_ms: 1,
            updated_at_ms: 1,
        };
        index.artifacts.insert(
            space_art,
            mk(
                space_art,
                "Space Artifact",
                meh_proto::artifact::ArtifactScope::Space(space),
            ),
        );
        index.artifacts.insert(
            thread_art,
            mk(
                thread_art,
                "Thread Artifact",
                meh_proto::artifact::ArtifactScope::Thread(space_thread),
            ),
        );

        let showing = sidebar::Showing::default();
        let last = Last::default();
        let view = build(
            &board(&index),
            &Context {
                own: DeviceId::made_at(9),
                showing: &showing,
                page_project: None,
                last_project: None,
                history: None,
                in_browser: None,
                synced: true,
                disconnected: false,
                notify_finished: true,
                last: &last,
            },
        );
        let rows = view["sections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["rows"].as_array().unwrap())
            .collect::<Vec<_>>();
        let space_row = rows
            .iter()
            .find(|r| r["thread"] == space_thread.to_string())
            .expect("space row");
        let artifacts = space_row["artifacts"].as_array().unwrap();
        let space_entry = artifacts
            .iter()
            .find(|a| a["id"] == space_art.to_string())
            .expect("space-scoped artifact");
        let thread_entry = artifacts
            .iter()
            .find(|a| a["id"] == thread_art.to_string())
            .expect("thread-scoped artifact");
        assert_eq!(space_entry["can_pin"], true);
        assert_eq!(thread_entry["can_pin"], false);
    }
}
