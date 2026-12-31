use super::{
    Mock, World,
    fixtures::{self, MINUTE, ThreadLog},
    no_thread, parse, reply,
};
use meh_client::link::Told;
use meh_link::{
    api::{
        Endpoint, ErrorCode, Index, News, OrderedSection, SpaceSummary,
        spaces::{
            CreateSpace, DeleteSpace, DeleteSpaceFile, GetSpaceBrief, GetSpaceFiles,
            GetSpaceMemory, PutSpaceBrief, PutSpaceFile, PutSpaceMemory, SendToSpace, SentToSpace,
            SetSpaceIcon, SpaceBrief, SpaceChange, SpaceEntry, SpaceFiles, SpaceIconOverride,
            SpaceMemory, UpdateSpace,
        },
    },
    client::ClientError,
    icons::{Icon, sum_of},
    pairing::Bytes,
    shared::ProjectIconOverride,
};
use meh_proto::{
    content::Block,
    event::{EventKind, ModelChoice, TurnEnd, Usage},
    id::{DeviceId, MessageId, ProfileId, ProjectId, SpaceId, ThreadId},
};
use serde_json::Value;
use std::collections::BTreeMap;

const HANDLED: [&str; 12] = [
    CreateSpace::NAME,
    UpdateSpace::NAME,
    DeleteSpace::NAME,
    SetSpaceIcon::NAME,
    GetSpaceBrief::NAME,
    PutSpaceBrief::NAME,
    GetSpaceMemory::NAME,
    PutSpaceMemory::NAME,
    GetSpaceFiles::NAME,
    SendToSpace::NAME,
    PutSpaceFile::NAME,
    DeleteSpaceFile::NAME,
];

pub fn handles(name: &str) -> bool {
    HANDLED.contains(&name)
}

#[derive(Default)]
pub struct SpaceContents {
    briefs: BTreeMap<SpaceId, String>,
    memories: BTreeMap<SpaceId, (String, u64)>,
    icons: BTreeMap<SpaceId, (String, Vec<u8>)>,
    files: BTreeMap<(SpaceId, String), (Vec<u8>, u64)>,
}

impl SpaceContents {
    pub(super) fn icon(&self, sum: &str) -> Option<Vec<u8>> {
        self.icons
            .values()
            .find(|(kept, _)| kept == sum)
            .map(|(_, bytes)| bytes.clone())
    }
}

pub struct Made {
    pub contents: SpaceContents,
    pub threads: Vec<(ThreadId, ThreadLog)>,
}

const HOME_BRIEF: &str = "Keep the house running.\n\n\
    - Ask before you buy anything.\n\
    - The heating is a Vaillant ecoTEC.";
const HOME_MEMORY: &str = "# House\n\n- Boiler serviced in October. Next one is due in a year.\n\
    - Bins: paper on Tuesdays, the rest on Fridays.";

pub fn threads(
    index: &mut Index,
    [gateway, studio, away]: [DeviceId; 3],
    [api, web]: [ProjectId; 2],
    (profile, choice): (ProfileId, &ModelChoice),
    now: u64,
) -> Made {
    for info in index.workers.values_mut() {
        info.spaces.is_supported = true;
    }
    let mut contents = SpaceContents::default();
    let mut threads = vec![];
    let space = |n: u64, name: &str, owner, glyph: Option<&str>, links: &[ProjectId]| {
        let at_ms = now.saturating_sub((100 - n) * MINUTE);
        let icon = glyph.map(|glyph| SpaceIconOverride {
            glyph: Some(glyph.to_owned()),
            base: ProjectIconOverride::default(),
        });
        let its = SpaceSummary {
            thread_id: ThreadId::made_at(at_ms),
            owner_device_id: owner,
            name: name.to_owned(),
            group: None,
            icon,
            linked_projects: links.iter().copied().collect(),
            inputs_rev: 1,
            has_begun: true,
            unavailable: false,
            deleting: false,
            memory_hash: None,
            files_rev: 0,
        };
        (SpaceId::made_at(at_ms), its)
    };
    let (home, mut its) = space(1, "Home", gateway, Some("house"), &[]);
    let (launch, launching) = space(2, "Launch", studio, Some("rocket"), &[api, web]);
    let (research, mut empty) = space(3, "Research", gateway, None, &[web]);
    empty.has_begun = false;
    let (pantry, pantry_is) = space(4, "Pantry", away, None, &[]);
    let (old, mut lost) = space(5, "Old laptop", gateway, Some("cpu"), &[]);
    lost.unavailable = true;

    contents.briefs.insert(home, HOME_BRIEF.to_owned());
    let seen = now.saturating_sub(12 * MINUTE);
    its.memory_hash = Some(sum_of(HOME_MEMORY.as_bytes()));
    contents
        .memories
        .insert(home, (HOME_MEMORY.to_owned(), seen));
    let old_memory = "- The backup drive is in the attic.\n";
    lost.memory_hash = Some(sum_of(old_memory.as_bytes()));
    contents.memories.insert(old, (old_memory.to_owned(), seen));
    contents
        .briefs
        .insert(old, "What's still on the old laptop.".to_owned());
    for space_id in [home, launch, pantry] {
        contents.files.insert(
            (space_id, "shopping.md".to_owned()),
            (b"# Shopping\n\n- Milk\n- Coffee\n".to_vec(), now),
        );
    }

    let starts = |id: SpaceId, its: &SpaceSummary, says: &str| {
        let choice = choice.clone();
        let at_ms = its.thread_id.created_ms();
        let owner = its.owner_device_id;
        let mut log = fixtures::start_log(owner, id, &its.name, profile, choice, None, at_ms);
        let message = MessageId::made_at(at_ms);
        log.push(at_ms + 1, said(message, says));
        log.push(at_ms + 2, EventKind::TurnStarted);
        let answer = EventKind::AgentMessage {
            id: MessageId::made_at(at_ms + 3),
            content: vec![Block::text("Noted.")],
        };
        log.push(at_ms + 3, answer);
        let ended = EventKind::turn_finished(TurnEnd::Finished, Usage::default());
        log.push(at_ms + 4, ended);
        log
    };
    let log = starts(home, &its, "The boiler was serviced today");
    threads.push((its.thread_id, log));
    let mut log = starts(launch, &launching, "Get the launch page ready");
    let at_ms = now.saturating_sub(MINUTE);
    log.push(at_ms, said(MessageId::made_at(at_ms), "Go on"));
    log.push(at_ms + 1, EventKind::TurnStarted);
    threads.push((launching.thread_id, log));
    let log = starts(pantry, &pantry_is, "We're out of rice");
    threads.push((pantry_is.thread_id, log));
    let log = starts(old, &lost, "Look what's on here");
    threads.push((lost.thread_id, log));

    let parent = Some(launching.thread_id);
    for (n, title) in [
        (10, "Fix the hero on Safari"),
        (11, "Speed up the first load"),
    ] {
        let at_ms = now.saturating_sub((100 - n) * MINUTE);
        let choice = choice.clone();
        let mut log = fixtures::start_log(studio, web, title, profile, choice, parent, at_ms);
        log.push(at_ms + 1, EventKind::TurnStarted);
        threads.push((ThreadId::made_at(at_ms), log));
    }
    index.spaces = [
        (home, its),
        (launch, launching),
        (research, empty),
        (pantry, pantry_is),
        (old, lost),
    ]
    .into();
    index.state.spaces = meh_link::api::spaces::refs(&index.spaces);
    Made { contents, threads }
}

fn said(id: MessageId, says: &str) -> EventKind {
    EventKind::UserMessage {
        id,
        content: vec![Block::text(says)],
        device: None,
        queued: false,
        from: None,
        artifact: None,
        reply_to: None,
    }
}

fn refused(code: ErrorCode, why: &str) -> ClientError {
    ClientError::Refused {
        code,
        message: why.to_owned(),
    }
}

impl World {
    fn says_space(&mut self, space: SpaceId, summary: Option<SpaceSummary>) {
        let now_in = summary.as_ref().map(|_| OrderedSection::Spaces);
        let its = summary.as_ref().or(self.index.spaces.get(&space));
        let thread = its.map(|its| its.thread_id);
        let summary = summary.map(Box::new);
        let news = News::Space { space, summary };
        self.index.apply(news.clone());
        self.broadcast(Told::News(news));
        if let Some(thread) = thread {
            self.update_section(thread, now_in);
        }
    }

    fn space(&self, space: SpaceId) -> Result<SpaceSummary, ClientError> {
        self.index.spaces.get(&space).cloned().ok_or_else(no_thread)
    }

    fn brief(&self, space: SpaceId) -> Result<SpaceBrief, ClientError> {
        let its = self.space(space)?;
        let text = self.spaces.briefs.get(&space).cloned().unwrap_or_default();
        Ok(SpaceBrief {
            content_hash: sum_of(text.as_bytes()),
            rendered_preview: format!(
                "# {}\n\nThis folder is a space in meh. Keep what you learn in MEMORY.md.\n\n{text}",
                its.name
            ),
            text,
        })
    }

    fn memory(&self, space: SpaceId) -> Result<SpaceMemory, ClientError> {
        let its = self.space(space)?;
        let info = self.index.workers.get(&its.owner_device_id);
        let is_live = !its.unavailable && info.is_some_and(|info| info.online);
        let known = self.spaces.memories.get(&space);
        let as_of_ms = match is_live {
            true => Some(crate::now_ms()),
            false => known.map(|(_, at_ms)| *at_ms),
        };
        let text = known.map_or_else(String::new, |(text, _)| text.clone());
        Ok(SpaceMemory {
            content_hash: sum_of(text.as_bytes()),
            text,
            is_live,
            as_of_ms,
            oversized: false,
            unavailable: its.unavailable,
        })
    }
}

impl Mock {
    pub(super) fn handle_space_ask(
        &self,
        name: &'static str,
        body: Value,
    ) -> Result<Value, ClientError> {
        let mut world = self.lock();
        match name {
            GetSpaceBrief::NAME => reply(&world.brief(parse::<GetSpaceBrief>(body)?.space)?),
            GetSpaceMemory::NAME => reply(&world.memory(parse::<GetSpaceMemory>(body)?.space)?),
            GetSpaceFiles::NAME => {
                let asked: GetSpaceFiles = parse(body)?;
                let its = world.space(asked.space)?;
                let info = world.index.workers.get(&its.owner_device_id);
                if its.unavailable || info.is_none_or(|info| !info.online) {
                    let why = "its device is offline";
                    return Err(refused(ErrorCode::Offline, why));
                }
                if asked.path.is_empty() {
                    let entries = world
                        .spaces
                        .files
                        .iter()
                        .filter(|((space, _), _)| *space == asked.space)
                        .map(|((_, name), (bytes, changed_ms))| SpaceEntry {
                            name: name.clone(),
                            is_folder: false,
                            bytes: bytes.len() as u64,
                            changed_ms: *changed_ms,
                        })
                        .collect();
                    return reply(&SpaceFiles::Folder { entries });
                }
                let Some((bytes, _)) = world.spaces.files.get(&(asked.space, asked.path.clone()))
                else {
                    return Err(refused(ErrorCode::Refused, "there's no file at that path"));
                };
                let mime = meh_proto::cards::mime_of(&asked.path)
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                reply(&SpaceFiles::File {
                    mime,
                    content_hash: sum_of(bytes),
                    bytes: Bytes(bytes.clone()),
                })
            }
            PutSpaceFile::NAME => {
                let asked: PutSpaceFile = parse(body)?;
                let mut its = world.space(asked.space)?;
                let now = world.clock_ms;
                world
                    .spaces
                    .files
                    .insert((asked.space, asked.path), (asked.bytes.0, now));
                its.files_rev += 1;
                world.says_space(asked.space, Some(its));
                reply(&())
            }
            DeleteSpaceFile::NAME => {
                let asked: DeleteSpaceFile = parse(body)?;
                let mut its = world.space(asked.space)?;
                if world
                    .spaces
                    .files
                    .remove(&(asked.space, asked.path))
                    .is_some()
                {
                    its.files_rev += 1;
                    world.says_space(asked.space, Some(its));
                }
                reply(&())
            }
            PutSpaceBrief::NAME => {
                let asked: PutSpaceBrief = parse(body)?;
                if world.brief(asked.space)?.content_hash != asked.expected_hash {
                    let why = "the brief changed since you opened it. Look at it again first";
                    return Err(refused(ErrorCode::MovedOn, why));
                }
                world.spaces.briefs.insert(asked.space, asked.text);
                let mut its = world.space(asked.space)?;
                its.inputs_rev += 1;
                world.says_space(asked.space, Some(its));
                reply(&world.brief(asked.space)?)
            }
            PutSpaceMemory::NAME => {
                let asked: PutSpaceMemory = parse(body)?;
                if world.memory(asked.space)?.content_hash != asked.expected_hash {
                    let why = "MEMORY.md changed since you opened it. Look at it again first";
                    return Err(refused(ErrorCode::MovedOn, why));
                }
                let now = crate::now_ms();
                let next_hash = sum_of(asked.text.as_bytes());
                let kept = (asked.text, now);
                world.spaces.memories.insert(asked.space, kept);
                let mut its = world.space(asked.space)?;
                if its.memory_hash.as_deref() != Some(next_hash.as_str()) {
                    its.memory_hash = Some(next_hash);
                    world.says_space(asked.space, Some(its));
                }
                reply(&world.memory(asked.space)?)
            }
            CreateSpace::NAME => {
                let asked: CreateSpace = parse(body)?;
                if let Ok(known) = world.space(asked.id) {
                    return reply(&known);
                }
                let its = SpaceSummary {
                    thread_id: ThreadId::made_at(crate::now_ms()),
                    owner_device_id: asked.owner_device_id,
                    name: asked.name,
                    group: asked.group,
                    icon: asked.icon,
                    linked_projects: asked.linked_projects,
                    inputs_rev: 1,
                    has_begun: false,
                    unavailable: false,
                    deleting: false,
                    memory_hash: None,
                    files_rev: 0,
                };
                let brief = asked.brief.unwrap_or_default();
                world.spaces.briefs.insert(asked.id, brief);
                world.says_space(asked.id, Some(its.clone()));
                reply(&its)
            }
            UpdateSpace::NAME => {
                let UpdateSpace { space, changes } = parse(body)?;
                let mut its = world.space(space)?;
                for change in changes {
                    match change {
                        SpaceChange::Name { name } => its.name = name,
                        SpaceChange::Icon { icon } => its.icon = icon,
                        SpaceChange::Group { group } => its.group = group,
                        SpaceChange::LinkedProjects { linked_projects } => {
                            its.linked_projects = linked_projects;
                        }
                    }
                }
                let has_image = its
                    .icon
                    .as_ref()
                    .is_some_and(|icon| icon.base.image.is_some());
                if !has_image {
                    world.spaces.icons.remove(&space);
                }
                its.inputs_rev += 1;
                world.says_space(space, Some(its.clone()));
                reply(&its)
            }
            SetSpaceIcon::NAME => {
                let SetSpaceIcon { space, bytes } = parse(body)?;
                let mut its = world.space(space)?;
                let sum = sum_of(&bytes.0);
                let icon = Icon {
                    sum: sum.clone(),
                    fades_on_dark: false,
                    fades_on_light: false,
                };
                world.spaces.icons.insert(space, (sum, bytes.0));
                its.icon = Some(SpaceIconOverride::from_image(icon.clone()));
                world.says_space(space, Some(its));
                reply(&icon)
            }
            DeleteSpace::NAME => {
                let asked: DeleteSpace = parse(body)?;
                let its = world.space(asked.space)?;
                let below = meh_link::api::family(&world.index.threads, its.thread_id);
                let expected = asked.expected_children.as_ref();
                let is_expected = |id| expected.is_none_or(|all| all.contains(id));
                if asked.delete_children && !below.iter().all(is_expected) {
                    let why = "it has started another thread since you looked";
                    return Err(refused(ErrorCode::MovedOn, why));
                }
                for thread in below {
                    match asked.delete_children {
                        true => world.deletes(thread),
                        false => {
                            if let Some(listed) = world.index.threads.get_mut(&thread) {
                                listed.changes(|summary| {
                                    summary.parent =
                                        summary.parent.filter(|parent| *parent != its.thread_id);
                                });
                                let listed = Box::new(listed.clone());
                                world.broadcast(Told::News(News::Thread { thread, listed }));
                            }
                        }
                    }
                }
                world.deletes(its.thread_id);
                world.spaces.icons.remove(&asked.space);
                world.says_space(asked.space, None);
                reply(&())
            }
            SendToSpace::NAME => {
                let asked: SendToSpace = parse(body)?;
                let mut its = world.space(asked.space)?;
                let thread = its.thread_id;
                if !world.threads.contains_key(&thread) {
                    let (profile, choice) = asked.profile.zip(asked.choice).ok_or_else(|| {
                        let why = "pick a profile and a model for the first message";
                        refused(ErrorCode::Refused, why)
                    })?;
                    let at_ms = self.advance_clock(&mut world);
                    let on = its.owner_device_id;
                    let log = fixtures::start_log(
                        on,
                        asked.space,
                        &its.name,
                        profile,
                        choice,
                        None,
                        at_ms,
                    );
                    let listed = Box::new(log.listed());
                    world.threads.insert(thread, log);
                    world.index.threads.insert(thread, (*listed).clone());
                    world.broadcast(Told::News(News::Thread { thread, listed }));
                    its.has_begun = true;
                    world.says_space(asked.space, Some(its));
                }
                drop(world);
                self.says(thread, asked.content, Some(asked.id), asked.reply_to);
                reply(&SentToSpace { thread })
            }
            _ => reply(&()),
        }
    }
}
