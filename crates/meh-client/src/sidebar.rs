mod drop_targets;
pub(crate) use drop_targets::drop_targets;
pub use drop_targets::{DropAction, DropTarget};

use crate::{
    formatting,
    project_icon::{self, ProjectIcon},
    project_name,
    pull_request::Together,
    space_icon::{self, SpaceIcon},
    subthreads,
    system::{System, device_icon},
};
use meh_link::{
    api::{Index, Listed, OrderedSection, ancestors, archived_along, thread_order::ReorderThread},
    shared::SourceHash,
};
use meh_proto::{
    extension::ExtensionId,
    id::{ArtifactId, ConnectorId, DeviceId, ProfileId, ProjectId, SpaceId, ThreadId},
    thread::{Does, State, Status, ThreadTarget, Went},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    iter::once,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Spaces,
    Pinned,
    Recent,
    Other,
}

impl Group {
    pub fn id(self) -> &'static str {
        match self {
            Self::Spaces => "spaces",
            Self::Pinned => "pinned",
            Self::Recent => "recent",
            Self::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "spaces" => Some(Self::Spaces),
            "pinned" => Some(Self::Pinned),
            "recent" => Some(Self::Recent),
            "other" => Some(Self::Other),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Spaces => "Spaces",
            Self::Pinned => "Pinned",
            Self::Recent => "Recent",
            Self::Other => "Older",
        }
    }

    pub fn ordered(self) -> Option<OrderedSection> {
        match self {
            Self::Spaces => Some(OrderedSection::Spaces),
            Self::Pinned => Some(OrderedSection::Pinned),
            Self::Recent | Self::Other => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub group: Group,
    pub name: String,
    pub rows: Vec<Row>,
    pub is_folded: bool,
    pub hides: Option<Hidden>,
    pub hidden_count: usize,
}

impl Section {
    fn new(group: Group, rows: Vec<Row>) -> Self {
        Self {
            group,
            name: group.name().to_owned(),
            rows,
            is_folded: false,
            hides: None,
            hidden_count: 0,
        }
    }

    fn folded(mut self, open: Option<ThreadId>) -> Self {
        let (kept, hidden): (Vec<_>, Vec<_>) = self
            .rows
            .into_iter()
            .partition(|row| open == Some(row.thread));
        self.rows = kept;
        self.is_folded = true;
        self.hidden_count = hidden.len();
        self.hides = Hidden::most_urgent(&hidden);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hidden {
    pub state: State,
    pub says: &'static str,
}

impl Hidden {
    fn most_urgent(rows: &[Row]) -> Option<Self> {
        let marked = rows.iter().filter(|row| row.state != State::Quiet);
        let row = marked.min_by_key(|row| row.state)?;
        Some(Self {
            state: row.state,
            says: row.says,
        })
    }
}

pub const MAX_SIDEBAR_ARTIFACTS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarArtifact {
    pub id: meh_proto::id::ArtifactId,
    pub name: String,
    pub icon: String,
    pub has_errors: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpaceRow {
    pub id: SpaceId,
    pub icon: SpaceIcon,
    pub artifacts: Vec<SidebarArtifact>,
    pub total_artifacts: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub thread: ThreadId,
    pub target: ThreadTarget,
    pub space: Option<SpaceRow>,
    pub project_name: String,
    pub project_icon: ProjectIcon,
    pub title: String,
    pub state: State,
    pub says: &'static str,
    pub asks: Option<String>,
    pub detail: String,
    pub pr: Option<Together>,
}

#[derive(Clone, Debug, Default)]
pub struct Showing {
    pub open: Option<ThreadId>,
    pub open_artifact: Option<meh_proto::id::ArtifactId>,
    pub other_expanded: bool,
    pub folded_groups: BTreeSet<Group>,
    pub expanded_spaces: BTreeSet<SpaceId>,
    pub collapsed_spaces: BTreeSet<SpaceId>,
    pub unsent: BTreeSet<ThreadId>,
}

impl Showing {
    pub fn is_space_active(&self, index: &Index, space: SpaceId, space_thread: ThreadId) -> bool {
        let open_top = self.open.and_then(|id| top_of(index, self, id));
        if open_top == Some(space_thread) {
            return true;
        }
        self.open_artifact
            .and_then(|id| space_of_artifact(index, id))
            == Some(space)
    }

    pub fn is_space_expanded(&self, space: SpaceId, is_active: bool) -> bool {
        if is_active {
            !self.collapsed_spaces.contains(&space)
        } else {
            self.expanded_spaces.contains(&space)
        }
    }

    pub fn toggle_space_expanded(&mut self, space: SpaceId, is_active: bool) {
        if is_active {
            if !self.collapsed_spaces.remove(&space) {
                self.collapsed_spaces.insert(space);
            }
        } else if !self.expanded_spaces.remove(&space) {
            self.expanded_spaces.insert(space);
        }
    }
    pub fn state(&self, thread: ThreadId, listed: &Listed) -> State {
        match listed.status.state() {
            State::NeedsYou => State::NeedsYou,
            _ if self.unsent.contains(&thread) => State::Failed,
            state => state,
        }
    }

    fn is_put_away(&self, thread: ThreadId, listed: &Listed) -> bool {
        listed.summary.archived.is_some() && !self.unsent.contains(&thread)
    }
}

pub fn space_of_artifact(index: &Index, artifact: meh_proto::id::ArtifactId) -> Option<SpaceId> {
    let summary = index.artifacts.get(&artifact)?;
    match summary.scope {
        meh_proto::artifact::ArtifactScope::Space(sid) => Some(sid),
        meh_proto::artifact::ArtifactScope::Thread(tid) => index
            .spaces
            .iter()
            .find(|(_, space)| space.thread_id == tid)
            .map(|(&sid, _)| sid),
        meh_proto::artifact::ArtifactScope::Project(_)
        | meh_proto::artifact::ArtifactScope::Global => None,
    }
}

pub fn top_of(index: &Index, showing: &Showing, thread: ThreadId) -> Option<ThreadId> {
    if index
        .threads
        .get(&thread)
        .is_some_and(crate::automations::is_unpromoted_run)
    {
        return None;
    }
    let parent = |id| index.threads.get(&id)?.summary.parent;
    let shows = |id: &ThreadId| {
        let listed = index.threads.get(id);
        listed.is_some_and(|listed| {
            !showing.is_put_away(*id, listed)
                && !crate::automations::is_unpromoted_run(listed)
                && crate::spaces::is_shown(index, listed.target)
        })
    };
    once(thread)
        .chain(ancestors(thread, parent))
        .filter(shows)
        .last()
}

const UNAVAILABLE: &str = "unavailable";

struct Icons {
    projects: BTreeMap<ProjectId, ProjectIcon>,
    spaces: BTreeMap<SpaceId, SpaceIcon>,
    space_artifacts: BTreeMap<SpaceId, (Vec<SidebarArtifact>, usize)>,
}

impl Icons {
    fn of(index: &Index) -> Self {
        let mut by_thread: BTreeMap<ThreadId, SpaceId> = BTreeMap::new();
        for (&sid, space) in &index.spaces {
            by_thread.insert(space.thread_id, sid);
        }
        let mut grouped: BTreeMap<SpaceId, Vec<&meh_proto::artifact::ArtifactSummary>> =
            BTreeMap::new();
        for summary in index.artifacts.values() {
            if summary.archived_at_ms.is_some() {
                continue;
            }
            let space_id = match summary.scope {
                meh_proto::artifact::ArtifactScope::Space(sid) => Some(sid),
                meh_proto::artifact::ArtifactScope::Thread(tid) => by_thread.get(&tid).copied(),
                meh_proto::artifact::ArtifactScope::Project(_)
                | meh_proto::artifact::ArtifactScope::Global => None,
            };
            if let Some(sid) = space_id {
                grouped.entry(sid).or_default().push(summary);
            }
        }
        let mut space_artifacts = BTreeMap::new();
        for (sid, mut all) in grouped {
            all.sort_by(|a, b| {
                b.updated_at_ms
                    .cmp(&a.updated_at_ms)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let total = all.len();
            let capped = all
                .into_iter()
                .take(MAX_SIDEBAR_ARTIFACTS)
                .map(|summary| SidebarArtifact {
                    id: summary.id,
                    name: summary.name.clone(),
                    icon: summary
                        .icon
                        .clone()
                        .unwrap_or_else(|| "layout-grid".to_owned()),
                    has_errors: summary.has_errors,
                })
                .collect();
            space_artifacts.insert(sid, (capped, total));
        }
        Self {
            projects: project_icon::all(&index.state.projects),
            spaces: space_icon::all(&index.spaces),
            space_artifacts,
        }
    }

    fn of_project(&self, target: ThreadTarget) -> ProjectIcon {
        let project = target.project().and_then(|id| self.projects.get(&id));
        let of_space = || {
            let its = self.spaces.get(&target.space()?)?.clone();
            Some(ProjectIcon::Monogram {
                label: its.label,
                tint: its.tint,
                image: its.image,
            })
        };
        let project = project.cloned().or_else(of_space);
        project.unwrap_or(ProjectIcon::Chat)
    }

    fn of_space(&self, target: ThreadTarget) -> Option<SpaceRow> {
        let id = target.space()?;
        let icon = self.spaces.get(&id)?.clone();
        let (artifacts, total_artifacts) = self
            .space_artifacts
            .get(&id)
            .cloned()
            .unwrap_or_else(|| (Vec::new(), 0));
        Some(SpaceRow {
            id,
            icon,
            artifacts,
            total_artifacts,
        })
    }
}

pub fn sections(index: &Index, showing: &Showing, now: u64) -> Vec<Section> {
    let families = families(index, showing);
    let icons = Icons::of(index);
    let selected = showing.open.and_then(|id| top_of(index, showing, id));
    let hide_after_ms = index.state.advanced.hide_read_after_ms();
    let mut spaces = vec![];
    let mut pinned = vec![];
    let mut recent = vec![];
    let mut other = vec![];

    for (&top, below) in families.iter().rev() {
        let listed = &index.threads[&top];
        let row = family_row(index, showing, top, below, &icons, now);
        match OrderedSection::of(listed) {
            Some(OrderedSection::Spaces) => {
                spaces.push(row);
                continue;
            }
            Some(OrderedSection::Pinned) => {
                pinned.push(row);
                continue;
            }
            None => {}
        }
        let stays_visible = row.state.is_for_you()
            || matches!(row.state, State::Working | State::Later)
            || listed.permission.is_some_and(|its| its.was_allowed());
        let in_other =
            !stays_visible && is_family_older(index, showing, top, below, now, hide_after_ms);
        if in_other {
            other.push(row);
        } else {
            recent.push(row);
        }
    }

    let mut sections = vec![];
    if !spaces.is_empty() {
        in_order(&mut spaces, &index.threads_in(OrderedSection::Spaces));
        let section = Section::new(Group::Spaces, spaces);
        sections.push(match showing.folded_groups.contains(&Group::Spaces) {
            true => section.folded(selected),
            false => section,
        });
    }
    if !pinned.is_empty() {
        in_order(&mut pinned, &index.threads_in(OrderedSection::Pinned));
        let section = Section::new(Group::Pinned, pinned);
        sections.push(match showing.folded_groups.contains(&Group::Pinned) {
            true => section.folded(selected),
            false => section,
        });
    }
    if !recent.is_empty() {
        let section = Section::new(Group::Recent, recent);
        sections.push(match showing.folded_groups.contains(&Group::Recent) {
            true => section.folded(selected),
            false => section,
        });
    }
    if !other.is_empty() {
        let section = Section::new(Group::Other, other);
        sections.push(match showing.other_expanded {
            true => section,
            false => section.folded(selected),
        });
    }
    sections
}

fn in_order(rows: &mut [Row], threads: &[ThreadId]) {
    let places: BTreeMap<_, usize> = threads.iter().copied().zip(0..).collect();
    rows.sort_by_key(|row| places.get(&row.thread));
}

fn is_family_older(
    index: &Index,
    showing: &Showing,
    top: ThreadId,
    below: &[ThreadId],
    now: u64,
    hide_after_ms: Option<u64>,
) -> bool {
    let Some(after) = hide_after_ms.filter(|_| now > 0) else {
        return false;
    };
    let mut since = 0u64;
    for id in once(top).chain(below.iter().copied()) {
        let Some(listed) = index.threads.get(&id) else {
            continue;
        };
        if showing.is_put_away(id, listed) {
            continue;
        }
        if listed.summary.pinned
            || (id != top
                && (showing.state(id, listed) == State::NeedsYou || showing.unsent.contains(&id)))
        {
            return false;
        }
        let member_since = listed
            .summary
            .last_active_ms
            .max(listed.read_at_ms.unwrap_or(0));
        since = since.max(member_since);
    }
    since > 0 && now.saturating_sub(since) >= after
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

pub fn next(
    sections: &[Section],
    open: Option<ThreadId>,
    direction: Direction,
) -> Option<ThreadId> {
    let rows: Vec<_> = sections.iter().flat_map(|section| &section.rows).collect();
    let here = rows.iter().position(|row| open == Some(row.thread));
    let (above, below) = match here {
        Some(here) => (&rows[..here], &rows[here + 1..]),
        None => (&rows[..0], &rows[..0]),
    };
    let found = match direction {
        Direction::Up => above.last().or_else(|| rows.last()),
        Direction::Down => below.first().or_else(|| rows.first()),
    };
    found.map(|row| row.thread)
}

pub fn rows_in(index: &Index, showing: &Showing, section: OrderedSection) -> Vec<ThreadId> {
    let mut threads = index.threads_in(section);
    threads.retain(|id| top_of(index, showing, *id) == Some(*id));
    threads
}

pub(crate) fn move_by_one(
    index: &Index,
    showing: &Showing,
    thread: ThreadId,
    direction: Direction,
) -> Option<ReorderThread> {
    index.thread_order.as_ref()?;
    let section = OrderedSection::of(index.threads.get(&thread)?)?;
    let rows = rows_in(index, showing, section);
    let at = rows.iter().position(|id| *id == thread)?;
    let before = match direction {
        Direction::Up => Some(rows[at.checked_sub(1)?]),
        Direction::Down => {
            rows.get(at + 1)?;
            rows.get(at + 2).copied()
        }
    };
    Some(ReorderThread {
        thread,
        before,
        pin: false,
    })
}

fn families(index: &Index, showing: &Showing) -> BTreeMap<ThreadId, Vec<ThreadId>> {
    let mut families: BTreeMap<ThreadId, Vec<ThreadId>> = BTreeMap::new();
    for &thread in index.threads.keys() {
        let Some(top) = top_of(index, showing, thread) else {
            continue;
        };
        let family = families.entry(top).or_default();
        if top != thread {
            family.push(thread);
        }
    }
    families
}

struct Promoted {
    state: State,
    says: &'static str,
    asks: Option<String>,
}

fn promoted(index: &Index, showing: &Showing, thread: ThreadId) -> Option<Promoted> {
    let listed = index.threads.get(&thread)?;
    if showing.is_put_away(thread, listed) || crate::automations::is_unpromoted_run(listed) {
        return None;
    }
    let state = listed.status.state();
    if state == State::NeedsYou {
        return Some(Promoted {
            state: State::NeedsYou,
            says: says(&listed.status),
            asks: subthreads::asks(index, thread, listed),
        });
    }
    if showing.unsent.contains(&thread) {
        return Some(Promoted {
            state: State::Failed,
            says: "message not sent",
            asks: None,
        });
    }
    match state {
        State::Working => Some(Promoted {
            state: State::Working,
            says: says(&listed.status),
            asks: None,
        }),
        State::Later => Some(Promoted {
            state: State::Later,
            says: says(&listed.status),
            asks: None,
        }),
        State::NeedsYou | State::Failed | State::Unread | State::Quiet => None,
    }
}

fn family_row(
    index: &Index,
    showing: &Showing,
    top: ThreadId,
    below: &[ThreadId],
    icons: &Icons,
    now: u64,
) -> Row {
    let mut first = row(index, showing, top, icons, now);
    let hidden = below
        .iter()
        .filter_map(|id| promoted(index, showing, *id))
        .min_by_key(|it| it.state);
    if let Some(hidden) = hidden.filter(|it| it.state < first.state) {
        (first.state, first.says) = (hidden.state, hidden.says);
        if first.state == State::NeedsYou && first.asks.is_none() {
            first.asks = hidden.asks;
        }
        if first.state == State::Working
            && more_urgent_than_its_pr(&index.threads[&top].status).is_none()
            && !is_unavailable(index, first.target)
        {
            first.detail.clear();
        }
    }
    if first.state != State::NeedsYou {
        first.asks = None;
    }
    first
}

fn is_unavailable(index: &Index, target: ThreadTarget) -> bool {
    let space = target.space().and_then(|id| index.spaces.get(&id));
    space.is_some_and(|its| its.unavailable)
}

fn row(index: &Index, showing: &Showing, thread: ThreadId, icons: &Icons, now: u64) -> Row {
    let listed = &index.threads[&thread];
    let summary = &listed.summary;
    let state = showing.state(thread, listed);
    let pr = Together::of(summary);
    let age = || {
        (state != State::Working && summary.last_active_ms > 0)
            .then(|| formatting::age(summary.last_active_ms, now))
    };
    let is_unavailable = is_unavailable(index, listed.target);
    let detail = match is_unavailable {
        true => Some(UNAVAILABLE.to_owned()),
        false => more_urgent_than_its_pr(&listed.status).or_else(age),
    };
    let asks = (state == State::NeedsYou)
        .then(|| subthreads::asks(index, thread, listed))
        .flatten();
    Row {
        thread,
        target: listed.target,
        space: icons.of_space(listed.target),
        project_name: project_name(index, listed.target),
        project_icon: icons.of_project(listed.target),
        title: summary.title.clone(),
        state,
        says: match showing.unsent.contains(&thread) {
            true => "message not sent",
            false if is_unavailable => UNAVAILABLE,
            false => says(&listed.status),
        },
        asks,
        detail: detail.unwrap_or_default(),
        pr,
    }
}

pub const RING_SIZE: f32 = 9.0;
pub const RING_DIAMETER: f32 = 7.4;
pub const RING_STROKE: f32 = 1.3;
pub const RING_REST_OPACITY: f32 = 0.55;
pub const RING_REST_SCALE: f32 = 0.9;
pub const RING_PEAK_SCALE: f32 = 1.12;
pub const RING_TURN_MS: u64 = 2100;
pub const RING_STEP_MS: u64 = 850;
pub const RING_MIN_ROUND_MS: u64 = 4600;
const RING_PEAK_AT: f32 = 0.42;

pub fn ring_round_ms(count: usize) -> u64 {
    (count as u64 * RING_STEP_MS).max(RING_MIN_ROUND_MS)
}

pub fn ring_turn(elapsed_ms: u64, index: usize, count: usize) -> (f32, f32) {
    if count == 0 {
        return (RING_REST_SCALE, RING_REST_OPACITY);
    }
    let round = ring_round_ms(count);
    let offset = (index as u64 * RING_STEP_MS) % round;
    let phase = (elapsed_ms + round - offset) % round;
    if phase >= RING_TURN_MS {
        return (RING_REST_SCALE, RING_REST_OPACITY);
    }
    let frac = phase as f32 / RING_TURN_MS as f32;
    let raw = if frac < RING_PEAK_AT {
        frac / RING_PEAK_AT
    } else {
        1.0 - (frac - RING_PEAK_AT) / (1.0 - RING_PEAK_AT)
    };
    let eased = 0.5 - 0.5 * (std::f32::consts::PI * raw.clamp(0.0, 1.0)).cos();
    let scale = RING_REST_SCALE + (RING_PEAK_SCALE - RING_REST_SCALE) * eased;
    let opacity = RING_REST_OPACITY + (1.0 - RING_REST_OPACITY) * eased;
    (scale, opacity)
}

pub(crate) fn says(status: &Status) -> &'static str {
    match (status.state(), status.does, status.went) {
        (State::NeedsYou, ..) if status.works() && !status.is_away => "needs you, still running",
        (State::NeedsYou, ..) => "needs you",
        _ if status.is_away => "offline",
        (_, Does::Starting, _) => "about to start",
        (_, Does::Background, _) => "running in the background",
        (_, Does::Turn, _) => "running",
        (_, Does::InLine, _) => "waiting for another thread",
        (_, Does::Paused | Does::CutOff, _) => "paused",
        (_, _, Went::Failed) if status.is_unread => "failed, unread",
        (_, _, Went::Failed) => "failed",
        (_, Does::Waits | Does::HeldUp, _) => "waiting",
        (_, _, Went::NeedsAFix) if status.is_unread => "pull request needs a fix, unread",
        (_, _, Went::NeedsAFix) => "pull request needs a fix",
        _ if status.is_unread => "unread",
        (_, _, Went::Merged) => "merged",
        (_, _, Went::Fine) => "",
    }
}

fn more_urgent_than_its_pr(status: &Status) -> Option<String> {
    let at = || status.goes_on_ms.map(formatting::clock);
    match status.does {
        Does::Archived => Some("archived".into()),
        _ if status.is_away => Some("offline".into()),
        Does::InLine => Some("queued".into()),
        Does::Paused => Some(at().unwrap_or_else(|| "paused".into())),
        Does::CutOff if status.goes_on_ms.is_none() => Some("paused".into()),
        Does::Waits if status.state() == State::Later => at(),
        _ => None,
    }
}

pub fn waiting(index: &Index) -> Vec<ThreadId> {
    let threads = index.threads.iter();
    let mut waiting: Vec<_> = threads
        .filter(|(_, listed)| {
            !crate::automations::is_unpromoted_run(listed)
                && crate::spaces::is_shown(index, listed.target)
        })
        .filter_map(|(&id, listed)| Some((listed.status.needs_since_ms?, id)))
        .collect();
    waiting.sort();
    waiting.into_iter().map(|(_, id)| id).collect()
}

pub fn unread(index: &Index) -> Vec<ThreadId> {
    let threads = index.threads.iter();
    let mut unread: Vec<_> = threads
        .filter(|(_, listed)| {
            !crate::automations::is_unpromoted_run(listed)
                && crate::spaces::is_shown(index, listed.target)
        })
        .filter(|(_, listed)| {
            listed.summary.parent.is_none()
                && listed.summary.archived.is_none()
                && listed.status.is_unread
        })
        .map(|(&id, listed)| (listed.summary.last_active_ms, id))
        .collect();
    unread.sort();
    unread.into_iter().map(|(_, id)| id).collect()
}

pub fn need_you(index: &Index, besides: Option<ThreadId>) -> Option<String> {
    let waiting = waiting(index);
    let others = waiting.iter().filter(|it| Some(**it) != besides).count();
    let more = if others < waiting.len() { " more" } else { "" };
    match others {
        0 => None,
        1 => Some(format!("1{more} needs you")),
        _ => Some(format!("{others}{more} need you")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marks {
    Read,
    Unread,
}

impl Marks {
    pub fn of(listed: &Listed) -> Option<Self> {
        let summary = &listed.summary;
        if summary.parent.is_some() {
            return None;
        }
        if summary.unread.is_some() {
            return Some(Self::Read);
        }
        let is_quiet = listed.status.state() == State::Quiet && summary.archived.is_none();
        is_quiet.then_some(Self::Unread)
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Read => "Mark as read",
            Self::Unread => "Mark as unread",
        }
    }
}

pub fn is_archived(index: &Index, thread: ThreadId) -> bool {
    let listed = index.threads.get(&thread);
    listed.is_some_and(|listed| listed.summary.archived.is_some())
}

pub fn target_left(index: &Index, open: ThreadId, away: ThreadId) -> Option<ThreadTarget> {
    let goes_too = open == away || archived_along(&index.threads, away).contains(&open);
    let listed = index.threads.get(&open).filter(|_| goes_too)?;
    Some(listed.target).filter(|its| its.space().is_none())
}

pub fn archiving_stops(index: &Index, thread: ThreadId) -> Option<String> {
    let stops = |id: &ThreadId| {
        let listed = index.threads.get(id);
        listed.is_some_and(|listed| listed.status.is_busy())
    };
    let below = archived_along(&index.threads, thread);
    let below = below.iter().filter(|id| stops(id)).count() as u64;
    let subthreads = formatting::count(below, "subthread");
    let are = if below == 1 { "is" } else { "are" };
    let its = index.threads.get(&thread);
    let starts = its.is_some_and(|listed| !listed.status.is_running);
    match (stops(&thread), below) {
        (false, 0) => None,
        (true, 0) if starts => Some("It's about to start.".into()),
        (true, 0) => Some("It's running.".into()),
        (true, _) if starts => Some(format!(
            "It's about to start, and {subthreads} {are} running."
        )),
        (true, _) => Some(format!("It's running, and so {are} {subthreads}.")),
        (false, _) => Some(format!("{subthreads} {are} running.")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Thread(ThreadId),
    Project(ProjectId),
    NewThread,
    NewChat,
    NewSpace,
    Notifications,
    Automations,
    Activity,
    AddProject,
    NewProject,
    AddComputer,
    Keys,
    Settings(Page),
    Profile(ProfileId),
    Connector(ConnectorId),
    Skills(SourceHash),
    Device(DeviceId),
    ProjectSettings(ProjectId),
    Extension(ProjectId, ExtensionId, Option<meh_proto::extension::PageId>),
    PageOfAccount(ExtensionId, Option<meh_proto::extension::PageId>),
    Artifact(ArtifactId),
}

impl Place {
    pub fn icon(self, index: &Index) -> Option<&'static str> {
        Some(match self {
            Self::Thread(_) | Self::Extension(..) | Self::PageOfAccount(..) | Self::Artifact(_) => {
                return None;
            }
            Self::Project(_) => crate::icons::PROJECT,
            Self::NewThread => "square-pen",
            Self::NewChat => crate::icons::CHAT,
            Self::NewSpace => crate::icons::SPACE,
            Self::Notifications => crate::icons::NOTIFICATIONS,
            Self::Automations => crate::icons::AUTOMATIONS,
            Self::Activity => crate::icons::ACTIVITY,
            Self::AddProject => "folder-plus",
            Self::NewProject => "plus",
            Self::AddComputer => crate::icons::DEVICE,
            Self::Keys => "keyboard",
            Self::Connector(_) => crate::icons::CONNECTOR,
            Self::Skills(_) => crate::icons::SKILL,
            Self::Device(id) => device_icon(index, id, System::of(index, id)),
            Self::Settings(_) | Self::Profile(_) | Self::ProjectSettings(_) => {
                crate::icons::SETTINGS
            }
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Devices,
    Profiles,
    Projects,
    Connectors,
    Skills,
    Extensions,
    Advanced,
}

impl Page {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Devices,
        Self::Profiles,
        Self::Projects,
        Self::Connectors,
        Self::Skills,
        Self::Extensions,
        Self::Advanced,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Devices => "Devices",
            Self::Profiles => "Profiles",
            Self::Projects => "Projects",
            Self::Connectors => "Connectors",
            Self::Skills => "Skills",
            Self::Extensions => "Extensions",
            Self::Advanced => "Advanced",
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::space_icon::tests::space;
    use meh_link::{
        api::{
            Line, News, SpaceSummary, ThreadOrder, WorkerInfo,
            permissions::{PermissionRequest, PermissionState},
        },
        shared::{ChatRoom, Project},
    };
    use meh_proto::pr::display::Tone;
    use meh_proto::{
        event::{
            Archived, Awaited, BackgroundTask, Checks, CutOff, PrState, PrStatus, PullRequest,
            Wait, WakeUp,
        },
        extension::{InstalledExtension, Package},
        id::{ChatId, DeviceId, PermissionId, ProfileId, QuestionId, WaitId},
        profile::Harness,
        thread::Summary,
    };
    use meh_testing::PatchSummary as _;
    use serde_json::json;

    pub fn summary(title: &str) -> Summary {
        meh_testing::thread_summary(title, ProfileId::made_at(1), 0)
    }

    pub struct Bench {
        pub index: Index,
        pub worker: DeviceId,
        pub project: ProjectId,
        next: u64,
    }

    impl Bench {
        pub fn new() -> Self {
            let (worker, project) = (DeviceId::made_at(1), ProjectId::made_at(1));
            let mut index = Index::default();
            index.workers.insert(
                worker,
                WorkerInfo {
                    online: true,
                    ..WorkerInfo::default()
                },
            );
            let shared = Project {
                name: "api-server".into(),
                ..Project::default()
            };
            index.state.projects.insert(project, shared);
            Self {
                index,
                worker,
                project,
                next: 1,
            }
        }

        pub fn turn_off(&mut self, agent: Harness) {
            let its =
                json!({"api": 11, "agent": {"in_meh": agent.slug(), "speaks": ["responses"]}});
            let manifest = json!({"extensions": {"tools.meh": its}}).to_string();
            let kept = InstalledExtension::without_files(&Package::new(manifest, ""));
            let state = &mut self.index.state;
            state.extensions.insert(agent.slug().to_owned(), kept);
            state.extensions_off.insert(agent.slug().to_owned());
        }

        pub fn another_project(&mut self, name: &str) -> ProjectId {
            self.next += 1;
            let id = ProjectId::made_at(self.next);
            let shared = Project {
                name: name.into(),
                ..Project::default()
            };
            self.index.state.projects.insert(id, shared);
            id
        }

        pub fn chats_in(&mut self, group: Option<&str>) -> ChatId {
            self.next += 1;
            let id = ChatId::made_at(self.next);
            let room = ChatRoom {
                group: group.map(str::to_owned),
                ..ChatRoom::default()
            };
            self.index.state.chats.insert(id, room);
            id
        }

        pub fn space(&mut self, name: &str) -> (SpaceId, ThreadId) {
            self.next += 1;
            let (n, id) = (self.next, SpaceId::made_at(self.next));
            let its = SpaceSummary {
                owner_device_id: self.worker,
                has_begun: true,
                ..space(n, name)
            };
            let thread = its.thread_id;
            let listed = Listed::new(self.worker, id, summary(name));
            self.index.threads.insert(thread, listed);
            self.index.spaces.insert(id, its);
            (id, thread)
        }

        pub fn chat(&mut self, chats: ChatId, title: &str) -> ThreadId {
            let id = self.thread(title, |_| {});
            self.index.threads.get_mut(&id).unwrap().target = chats.into();
            id
        }

        pub fn device_is(&mut self, change: impl FnOnce(&mut WorkerInfo)) {
            let info = self.index.workers.get_mut(&self.worker).unwrap();
            change(info);
            for (thread, listed) in &mut self.index.threads {
                if listed.worker == self.worker {
                    *listed = listed.clone().on(*thread, Some(info));
                }
            }
        }

        pub fn thread(&mut self, title: &str, change: impl FnOnce(&mut Summary)) -> ThreadId {
            self.next += 1;
            let id = ThreadId::made_at(self.next);
            let mut summary = summary(title);
            change(&mut summary);
            let listed = Listed::new(self.worker, self.project, summary);
            self.index.threads.insert(id, listed);
            id
        }
    }

    #[test]
    fn a_thread_with_a_message_that_wasnt_sent_stands_out_even_archived() {
        let mut bench = Bench::new();
        let quiet = bench.thread("Fix the race", |_| {});
        let archived = bench.thread("Fix the login", |summary| {
            summary.archived = Some(Archived::Merged);
        });
        let mut showing = Showing::default();
        let rows = |showing: &Showing| sections(&bench.index, showing, 0).remove(0).rows;
        assert_eq!(rows(&showing).len(), 1);
        showing.unsent = BTreeSet::from([quiet, archived]);
        for row in rows(&showing) {
            assert_eq!((row.state, row.says), (State::Failed, "message not sent"));
        }
        assert_eq!(rows(&showing).len(), 2);
    }

    #[test]
    fn only_putting_away_the_open_thread_or_one_above_it_leaves_it() {
        let mut bench = Bench::new();
        let above = bench.thread("Fix the race", |_| {});
        let open = bench.thread("Write the test", |s| s.parent = Some(above));
        let below = bench.thread("Find the file", |s| s.parent = Some(open));
        let other = bench.thread("Bump the version", |_| {});
        let left = |away| target_left(&bench.index, open, away);
        assert_eq!(left(open), Some(bench.project.into()));
        assert_eq!(left(above), Some(bench.project.into()));
        assert_eq!(left(below), None);
        assert_eq!(left(other), None);
    }

    fn single_row(index: &Index, showing: &Showing, thread: ThreadId, now: u64) -> Row {
        let icons = Icons::of(index);
        row(index, showing, thread, &icons, now)
    }

    fn lines(sections: &[Section]) -> Vec<String> {
        let mut lines = vec![];
        for section in sections {
            let folded = if section.is_folded { " (folded)" } else { "" };
            lines.push(format!("{}{folded}", section.group.id()));
            for row in &section.rows {
                lines.push(
                    format!("  {} {}", row.title, row.detail)
                        .trim_end()
                        .to_owned(),
                );
            }
        }
        lines
    }

    fn pr(number: u64) -> PullRequest {
        let (state, checks) = (PrState::Open, Checks::Passing);
        PullRequest {
            node: String::new(),
            title: String::new(),
            number,
            url: String::new(),
            state,
            checks,
            changes_requested: false,
            status: PrStatus::of(state, checks, false),
        }
    }

    #[test]
    fn threads_are_unclustered_across_projects_without_subthreads() {
        let mut bench = Bench::new();
        bench.thread("Retry on 502s", |s| s.pr = Some(pr(479)));
        bench.thread("Bump sqlx", |s| s.question = Some(QuestionId::made_at(1)));
        bench.thread("Old", |s| s.archived = Some(Archived::Merged));
        let top = bench.thread("Fix race", |s| s.pr = Some(pr(482)));
        let child = bench.thread("Write test", |s| {
            s.parent = Some(top);
            s.patch("running", true);
        });
        bench.thread("Find callers", |s| s.parent = Some(top));
        for open in [None, Some(top), Some(child)] {
            let showing = Showing {
                open,
                other_expanded: true,
                ..Showing::default()
            };
            let sections = sections(&bench.index, &showing, 0);
            assert_eq!(
                lines(&sections),
                ["recent", "  Fix race", "  Bump sqlx", "  Retry on 502s"],
            );
            let working = &sections[0].rows[0];
            assert_eq!(working.state, State::Working);
            assert_eq!(working.pr.as_ref().map(|pr| pr.each[0].number), Some(482));
        }
        assert_eq!(top_of(&bench.index, &Showing::default(), child), Some(top));
    }

    #[test]
    fn chats_and_projects_share_the_flat_list_with_project_icons() {
        let mut bench = Bench::new();
        let (own, work) = (bench.chats_in(None), bench.chats_in(Some("Work")));
        bench.thread("Fix race", |_| {});
        let showing = Showing::default();
        assert_eq!(
            lines(&sections(&bench.index, &showing, 0)),
            ["recent", "  Fix race"]
        );

        bench.chat(own, "Compare phones");
        let trip = bench.chat(work, "Plan a trip");
        let list = sections(&bench.index, &showing, 0);
        assert_eq!(
            lines(&list),
            ["recent", "  Plan a trip", "  Compare phones", "  Fix race"]
        );
        assert_eq!(list[0].rows[0].project_icon, ProjectIcon::Chat);
        assert_eq!(list[0].rows[0].project_name, "Chats in Work");
        assert!(matches!(
            list[0].rows[2].project_icon,
            ProjectIcon::Monogram { .. }
        ));
        assert_eq!(list[0].rows[2].project_name, "api-server");

        bench.index.threads.get_mut(&trip).unwrap().summary.pinned = true;
        assert_eq!(
            lines(&sections(&bench.index, &showing, 0)),
            [
                "pinned",
                "  Plan a trip",
                "recent",
                "  Compare phones",
                "  Fix race"
            ]
        );
    }

    #[test]
    fn spaces_come_first_in_the_order_they_were_made_and_nothing_changes_without_one() {
        let mut bench = Bench::new();
        bench.thread("Pinned", |s| s.pinned = true);
        bench.thread("Fix race", |_| {});
        let showing = Showing::default();
        let before = sections(&bench.index, &showing, 0);
        let (home, thread) = bench.space("Home");
        let (_, music) = bench.space("Music");
        let pinned = bench.index.threads.get_mut(&music).unwrap();
        pinned.summary.pinned = true;

        let list = sections(&bench.index, &showing, 0);
        assert_eq!(lines(&list)[..3], ["spaces", "  Home", "  Music"]);
        assert_eq!(list[0].name, "Spaces");
        assert_eq!(list[1..], before);
        let row = &list[0].rows[0];
        let its = row.space.as_ref().unwrap();
        assert_eq!((its.id, row.thread), (home, thread));
        assert_eq!(its.icon.label, "H");

        for listed in [thread, music] {
            let listed = bench.index.threads.get_mut(&listed).unwrap();
            listed.summary.archived = Some(Archived::ByHand);
        }
        assert_eq!(sections(&bench.index, &showing, 0), before);
    }

    #[test]
    fn a_space_shows_what_waits_below_it_but_not_what_a_child_finished() {
        let mut bench = Bench::new();
        let (space, thread) = bench.space("Home");
        let child = bench.thread("Fix race", |s| {
            s.parent = Some(thread);
            s.unread = Some(1);
        });
        let of = |bench: &Bench| {
            let list = sections(&bench.index, &Showing::default(), 0);
            assert_eq!(list.len(), 1, "its thread isn't in another list");
            list[0].rows[0].clone()
        };
        assert_eq!(of(&bench).state, State::Quiet);

        let its = bench.index.threads.get_mut(&child).unwrap();
        its.changes(|s| s.question = Some(QuestionId::made_at(1)));
        assert_eq!(of(&bench).state, State::NeedsYou);

        bench.index.spaces.get_mut(&space).unwrap().unavailable = true;
        assert_eq!(of(&bench).detail, "unavailable");
        assert_eq!(of(&bench).state, State::NeedsYou, "that still needs you");

        bench.index.spaces.get_mut(&space).unwrap().deleting = true;
        let list = sections(&bench.index, &Showing::default(), 0);
        assert_eq!(lines(&list), ["recent", "  Fix race"]);
    }

    #[test]
    fn a_space_isnt_older_and_says_when_its_device_is_offline() {
        let mut bench = Bench::new();
        let (_, thread) = bench.space("Home");
        let its = bench.index.threads.get_mut(&thread).unwrap();
        its.changes(|s| s.last_active_ms = 1);
        its.status.is_away = true;
        let list = sections(&bench.index, &Showing::default(), u64::MAX / 2);
        assert_eq!(lines(&list), ["spaces", "  Home offline"]);
        assert_eq!(next(&list, None, Direction::Down), Some(thread));
    }

    #[test]
    fn what_needs_you_says_whether_its_still_running() {
        let mut bench = Bench::new();
        let asks = |s: &mut Summary| s.question = Some(QuestionId::made_at(1));
        bench.thread("Over", asks);
        bench.thread("Works on", |s| {
            asks(s);
            s.patch("running", true);
        });
        bench.thread("Held up", |s| {
            asks(s);
            s.patch("running", true);
            s.patch("blocked", true);
        });
        bench.thread("About to start", |s| s.patch("due", true));
        let showing = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        let sections = sections(&bench.index, &showing, 0);
        let row = |title: &str| {
            let row = sections
                .iter()
                .flat_map(|s| &s.rows)
                .find(|row| row.title == title);
            row.map(|row| (row.state, row.says)).unwrap()
        };
        assert_eq!(row("Over"), (State::NeedsYou, "needs you"));
        let still = "needs you, still running";
        assert_eq!(row("Works on"), (State::NeedsYou, still));
        assert_eq!(row("Held up"), (State::NeedsYou, "needs you"));
        assert_eq!(row("About to start"), (State::Working, "about to start"));
    }

    #[test]
    fn a_thread_can_be_marked_as_what_it_isnt() {
        let mut bench = Bench::new();
        let mut marks = |change: fn(&mut Summary)| {
            let thread = bench.thread("Fix the race", change);
            Marks::of(&bench.index.threads[&thread])
        };
        assert_eq!(marks(|_| {}), Some(Marks::Unread));
        assert_eq!(marks(|s| s.unread = Some(1)), Some(Marks::Read));
        assert_eq!(marks(|s| s.patch("running", true)), None);
        assert_eq!(marks(|s| s.archived = Some(Archived::ByHand)), None);
    }

    #[test]
    fn archiving_asks_only_when_it_would_stop_something() {
        let mut bench = Bench::new();
        let top = bench.thread("Top", |_| {});
        assert_eq!(archiving_stops(&bench.index, top), None);
        let starting = bench.thread("About to start", |s| s.patch("due", true));
        let asks = archiving_stops(&bench.index, starting);
        assert_eq!(asks.unwrap(), "It's about to start.");
        bench.thread("Below it", |s| {
            s.parent = Some(starting);
            s.patch("running", true);
        });
        let asks = archiving_stops(&bench.index, starting).unwrap();
        assert_eq!(asks, "It's about to start, and 1 subthread is running.");

        let child = bench.thread("Child", |s| s.parent = Some(top));
        bench.thread("Grandchild", |s| {
            s.parent = Some(child);
            s.patch("running", true);
        });
        bench.thread("Another", |s| s.patch("running", true));
        let (_, home) = bench.space("Home");
        bench.thread("Its own", |s| {
            s.parent = Some(home);
            s.patch("running", true);
        });
        assert_eq!(archiving_stops(&bench.index, home), None, "it goes on");
        let stops = |bench: &Bench| archiving_stops(&bench.index, top).unwrap();
        assert_eq!(stops(&bench), "1 subthread is running.");

        let mut change = |thread, change: fn(&mut Summary)| {
            bench
                .index
                .threads
                .get_mut(&thread)
                .unwrap()
                .changes(change);
        };
        change(top, |s| {
            s.background = vec![BackgroundTask {
                id: "b1".into(),
                subject: "Run the tests".into(),
                since_ms: None,
                is_left: false,
                helper: None,
            }]
        });
        assert_eq!(stops(&bench), "It's running, and so is 1 subthread.");
        bench
            .index
            .threads
            .get_mut(&child)
            .unwrap()
            .changes(|s| s.patch("running", true));
        assert_eq!(stops(&bench), "It's running, and so are 2 subthreads.");
    }

    #[test]
    fn a_subthread_never_shows_in_the_sidebar_even_when_open() {
        let mut bench = Bench::new();
        let top = bench.thread("Top", |_| {});
        let child = bench.thread("Child", |s| {
            s.parent = Some(top);
            s.patch("running", true);
        });
        let below = bench.thread("Grandchild", |s| {
            s.parent = Some(child);
            s.question = Some(QuestionId::made_at(1));
        });
        for open in [None, Some(top), Some(child), Some(below)] {
            let showing = Showing {
                open,
                ..Showing::default()
            };
            assert_eq!(
                lines(&sections(&bench.index, &showing, 0)),
                ["recent", "  Top"]
            );
            assert_eq!(top_of(&bench.index, &showing, below), Some(top));
        }
    }

    #[test]
    fn going_up_and_down_goes_around_top_level_threads() {
        let mut bench = Bench::new();
        let last = bench.thread("Last", |_| {});
        let middle = bench.thread("Middle", |_| {});
        bench.thread("Under middle", |s| {
            s.parent = Some(middle);
            s.patch("running", true);
        });
        let first = bench.thread("First", |_| {});
        let pinned = bench.thread("Pinned", |s| s.pinned = true);
        let away = bench.thread("Away", |s| s.archived = Some(Archived::ByHand));
        let showing = Showing {
            open: Some(middle),
            ..Showing::default()
        };
        let sections = sections(&bench.index, &showing, 0);
        let top = |open, direction| next(&sections, open, direction).unwrap();
        assert_eq!(top(Some(first), Direction::Down), middle);
        assert_eq!(top(Some(middle), Direction::Down), last);
        assert_eq!(top(Some(last), Direction::Up), middle);
        assert_eq!(top(Some(last), Direction::Down), pinned);
        assert_eq!(top(Some(pinned), Direction::Up), last);
        for not_listed in [None, Some(away)] {
            assert_eq!(top(not_listed, Direction::Down), pinned);
            assert_eq!(top(not_listed, Direction::Up), last);
        }
        assert_eq!(next(&[], Some(first), Direction::Down), None);
    }

    #[test]
    fn subthreads_promote_needs_you_unsent_and_working_but_never_unread_or_failed() {
        let mut bench = Bench::new();
        let now = 10 * 60_000;
        let top = bench.thread("Top", |s| s.last_active_ms = now - 5 * 60_000);
        let child = bench.thread("Child", |s| {
            s.parent = Some(top);
            s.patch("running", true);
        });
        let below = bench.thread("Grandchild", |s| {
            s.parent = Some(child);
            s.question = Some(QuestionId::made_at(1));
            s.said = Some("Ship the migration?".into());
        });
        let unread_child = bench.thread("Unread child", |s| {
            s.parent = Some(top);
            s.unread = Some(1);
        });
        let failed_child = bench.thread("Failed child", |s| {
            s.parent = Some(top);
            s.patch("failed", true);
            s.unread = Some(1);
        });

        let row_of = |bench: &Bench, showing: &Showing| {
            let mut showing = showing.clone();
            showing.other_expanded = true;
            sections(&bench.index, &showing, now)
                .remove(0)
                .rows
                .remove(0)
        };
        let row = row_of(&bench, &Showing::default());
        assert_eq!(
            (row.state, row.detail.as_str(), row.asks.as_deref()),
            (State::NeedsYou, "5m", Some("Ship the migration?"))
        );

        bench.index.threads.get_mut(&below).unwrap().changes(|s| {
            s.question = None;
            s.said = None;
        });
        let row = row_of(&bench, &Showing::default());
        assert_eq!(
            (row.state, row.detail.as_str(), row.asks.as_deref()),
            (State::Working, "", None)
        );

        bench
            .index
            .threads
            .get_mut(&child)
            .unwrap()
            .changes(|s| s.patch("running", false));
        let row = row_of(&bench, &Showing::default());
        assert_eq!(
            row.state,
            State::Quiet,
            "unread and failed subthreads leave main row quiet"
        );

        let unsent = Showing {
            unsent: [failed_child].into(),
            ..Showing::default()
        };
        let row = row_of(&bench, &unsent);
        assert_eq!((row.state, row.says), (State::Failed, "message not sent"));

        bench
            .index
            .threads
            .get_mut(&top)
            .unwrap()
            .changes(|s| s.unread = Some(1));
        bench
            .index
            .threads
            .get_mut(&child)
            .unwrap()
            .changes(|s| s.patch("running", true));
        let row = row_of(&bench, &Showing::default());
        assert_eq!(
            row.state,
            State::Unread,
            "main thread keeps its own more urgent mark"
        );
        let _ = unread_child;
    }

    #[test]
    fn an_unread_or_failed_subthread_leaves_its_parent_unmarked() {
        let mut bench = Bench::new();
        let top = bench.thread("Top", |_| {});
        bench.thread("Child", |s| (s.parent, s.unread) = (Some(top), Some(1)));
        bench.thread("Failed", |s| {
            s.parent = Some(top);
            s.patch("failed", true);
            s.unread = Some(1);
        });
        let rows = sections(&bench.index, &Showing::default(), 0)
            .remove(0)
            .rows;
        let top_row = rows.iter().find(|row| row.thread == top).unwrap();
        assert_eq!(top_row.state, State::Quiet);
    }

    #[test]
    fn empty_blocks_are_omitted_and_archived_stays_hidden() {
        let mut bench = Bench::new();
        let quiet = bench.another_project("quiet");
        bench.thread("Fix race", |_| {});
        let old = bench.thread("Old", |s| s.archived = Some(Archived::Merged));
        bench.index.threads.get_mut(&old).unwrap().target = quiet.into();
        let mut showing = Showing::default();
        assert_eq!(
            lines(&sections(&bench.index, &showing, 0)),
            ["recent", "  Fix race"]
        );
        showing.open = Some(old);
        assert_eq!(
            lines(&sections(&bench.index, &showing, 0)),
            ["recent", "  Fix race"],
            "reading an archived thread does not bring it back"
        );
    }

    #[test]
    fn older_holds_only_aged_read_threads_while_working_stays_in_place() {
        let mut bench = Bench::new();
        let day = 24 * 60 * 60 * 1000;
        let now = 20 * day;
        let older = bench.thread("Older", |s| {
            s.last_active_ms = now - day - 60_000;
        });
        let working = bench.thread("Working", |s| {
            s.last_active_ms = now - 60_000;
            s.patch("running", true);
        });
        let fresh = bench.thread("Fresh", |s| {
            s.last_active_ms = now - 60_000;
        });
        let pinned_working = bench.thread("Pinned working", |s| {
            s.pinned = true;
            s.last_active_ms = now - 60_000;
            s.patch("running", true);
        });
        let _ = (working, fresh, pinned_working);

        let folded = sections(&bench.index, &Showing::default(), now);
        assert_eq!(
            lines(&folded),
            [
                "pinned",
                "  Pinned working",
                "recent",
                "  Fresh 1m",
                "  Working",
                "other (folded)",
            ]
        );
        assert_eq!(folded[2].name, "Older");
        assert_eq!(folded[2].hidden_count, 1);
        assert_eq!(folded[2].hides, None);

        let open_older = Showing {
            open: Some(older),
            ..Showing::default()
        };
        let older_age = formatting::age(now - day - 60_000, now);
        let with_open = sections(&bench.index, &open_older, now);
        assert_eq!(
            lines(&with_open),
            [
                "pinned",
                "  Pinned working",
                "recent",
                "  Fresh 1m",
                "  Working",
                "other (folded)",
                &format!("  Older {older_age}"),
            ]
        );
        assert_eq!(with_open[2].hidden_count, 0);

        let expanded = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        assert_eq!(
            lines(&sections(&bench.index, &expanded, now)),
            [
                "pinned",
                "  Pinned working",
                "recent",
                "  Fresh 1m",
                "  Working",
                "other",
                &format!("  Older {older_age}"),
            ]
        );
    }

    #[test]
    fn read_aging_counts_from_when_read_and_respects_advanced_limit() {
        let hour = 60 * 60 * 1000;
        let day = 24 * hour;
        let now = 20 * day;
        let mut bench = Bench::new();

        let unread = bench.thread("Old unread", |s| {
            s.last_active_ms = now - 5 * day;
            s.unread = Some(1);
        });
        let failed = bench.thread("Old failed", |s| {
            s.last_active_ms = now - 5 * day;
            s.patch("failed", true);
            s.unread = Some(1);
        });
        let asks = bench.thread("Old asks", |s| {
            s.last_active_ms = now - 5 * day;
            s.question = Some(QuestionId::made_at(1));
        });
        let pinned = bench.thread("Old pinned", |s| {
            s.pinned = true;
            s.last_active_ms = now - 5 * day;
        });
        let read_recently = bench.thread("Read recently", |s| {
            s.last_active_ms = now - 3 * day;
        });
        bench
            .index
            .threads
            .get_mut(&read_recently)
            .unwrap()
            .read_at_ms = Some(now - 23 * hour);

        let read_exact = bench.thread("Read 24h ago", |s| {
            s.last_active_ms = now - 3 * day;
        });
        bench.index.threads.get_mut(&read_exact).unwrap().read_at_ms = Some(now - day);

        let restored = bench.thread("Restored", |s| {
            s.last_active_ms = now - 2 * hour;
        });
        bench.index.threads.get_mut(&restored).unwrap().read_at_ms = Some(now - 5 * day);

        let _ = (unread, failed, asks, pinned);
        let showing = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        assert_eq!(
            lines(&sections(&bench.index, &showing, now)),
            [
                "pinned",
                "  Old pinned 5d",
                "recent",
                "  Restored 2h",
                "  Read recently 3d",
                "  Old asks 5d",
                "  Old failed 5d",
                "  Old unread 5d",
                "other",
                "  Read 24h ago 3d",
            ]
        );

        bench.index.state.advanced.hide_read_hours = Some(12);
        assert_eq!(
            lines(&sections(&bench.index, &showing, now)),
            [
                "pinned",
                "  Old pinned 5d",
                "recent",
                "  Restored 2h",
                "  Old asks 5d",
                "  Old failed 5d",
                "  Old unread 5d",
                "other",
                "  Read 24h ago 3d",
                "  Read recently 3d",
            ]
        );

        bench.index.state.advanced.hide_read_hours = None;
        assert_eq!(
            lines(&sections(&bench.index, &showing, now)),
            [
                "pinned",
                "  Old pinned 5d",
                "recent",
                "  Restored 2h",
                "  Read 24h ago 3d",
                "  Read recently 3d",
                "  Old asks 5d",
                "  Old failed 5d",
                "  Old unread 5d",
            ]
        );
    }

    #[test]
    fn family_stays_in_recent_for_recently_read_or_pinned_subthread_but_not_stale_unread() {
        let hour = 60 * 60 * 1000;
        let day = 24 * hour;
        let now = 20 * day;
        let mut bench = Bench::new();

        let stale_unread_parent = bench.thread("Has stale unread child", |s| {
            s.last_active_ms = now - 3 * day;
        });
        bench.thread("Stale unread child", |s| {
            s.parent = Some(stale_unread_parent);
            s.last_active_ms = now - 3 * day;
            s.unread = Some(1);
        });

        let fresh_child_parent = bench.thread("Has freshly read child", |s| {
            s.last_active_ms = now - 3 * day;
        });
        let fresh_child = bench.thread("Fresh child", |s| {
            s.parent = Some(fresh_child_parent);
            s.last_active_ms = now - 3 * day;
        });
        bench
            .index
            .threads
            .get_mut(&fresh_child)
            .unwrap()
            .read_at_ms = Some(now - 2 * hour);

        let pinned_child_parent = bench.thread("Has pinned child", |s| {
            s.last_active_ms = now - 3 * day;
        });
        bench.thread("Pinned child", |s| {
            s.parent = Some(pinned_child_parent);
            s.last_active_ms = now - 3 * day;
            s.pinned = true;
        });

        let archived_child_parent = bench.thread("Has archived child", |s| {
            s.last_active_ms = now - 3 * day;
        });
        let archived_child = bench.thread("Archived child", |s| {
            s.parent = Some(archived_child_parent);
            s.last_active_ms = now - hour;
            s.archived = Some(Archived::ByHand);
        });
        let _ = archived_child;

        let showing = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        let shown = sections(&bench.index, &showing, now);
        assert_eq!(
            lines(&shown),
            [
                "recent",
                "  Has pinned child 3d",
                "  Has freshly read child 3d",
                "other",
                "  Has archived child 3d",
                "  Has stale unread child 3d",
            ]
        );
        let stale_row = shown[1]
            .rows
            .iter()
            .find(|row| row.thread == stale_unread_parent)
            .unwrap();
        assert_eq!(stale_row.state, State::Quiet);
    }

    #[test]
    fn folding_other_keeps_parent_visible_when_its_subthread_is_open() {
        let day = 24 * 60 * 60 * 1000;
        let now = 20 * day;
        let mut bench = Bench::new();
        let top = bench.thread("Top", |s| s.last_active_ms = now - 3 * day);
        let open = bench.thread("Open", |s| {
            s.parent = Some(top);
            s.last_active_ms = now - 3 * day;
        });
        let showing = Showing {
            open: Some(open),
            ..Showing::default()
        };
        assert_eq!(
            lines(&sections(&bench.index, &showing, now)),
            ["other (folded)", "  Top 3d"]
        );
    }

    #[test]
    fn pinned_threads_come_first_and_keep_working_threads_visible() {
        let mut bench = Bench::new();
        bench.thread("Hunt", |s| {
            s.pinned = true;
            s.patch("failed", true);
        });
        bench.thread("Notes", |s| (s.pinned, s.pr) = (true, Some(pr(7))));
        bench.thread("Build", |s| {
            s.pinned = true;
            s.patch("running", true);
        });
        bench.thread("Other", |_| {});
        assert_eq!(
            lines(&sections(&bench.index, &Showing::default(), 0)),
            [
                "pinned", "  Build", "  Notes", "  Hunt", "recent", "  Other",
            ]
        );
    }

    #[test]
    fn pinned_threads_and_spaces_are_in_the_order_someone_chose() {
        let mut bench = Bench::new();
        let hunt = bench.thread("Hunt", |s| s.pinned = true);
        let notes = bench.thread("Notes", |s| s.pinned = true);
        bench.thread("Other", |_| {});
        let (_, launch) = bench.space("Launch");
        let (_, home) = bench.space("Home");
        let shown = |bench: &Bench| lines(&sections(&bench.index, &Showing::default(), 0));
        let usual = [
            "spaces", "  Launch", "  Home", "pinned", "  Notes", "  Hunt", "recent", "  Other",
        ];
        assert_eq!(shown(&bench), usual);
        let order = ThreadOrder::default();
        bench.index.apply(News::ThreadOrder { order });
        assert_eq!(shown(&bench), usual);
        let order = ThreadOrder {
            pinned: vec![hunt, notes],
            spaces: vec![home, launch],
        };
        bench.index.apply(News::ThreadOrder { order });
        bench.thread("New", |s| s.pinned = true);
        bench.space("Newer");
        assert_eq!(
            shown(&bench),
            [
                "spaces", "  Home", "  Launch", "  Newer", "pinned", "  New", "  Hunt", "  Notes",
                "recent", "  Other",
            ]
        );
    }

    #[test]
    fn a_row_moves_past_the_next_one_shown_until_its_at_the_end() {
        let mut bench = Bench::new();
        let order = ThreadOrder::default();
        let (_, launch) = bench.space("Launch");
        let (_, home) = bench.space("Home");
        let last = bench.thread("Last", |s| s.pinned = true);
        let hidden = bench.thread("Archived", |s| {
            (s.pinned, s.archived) = (true, Some(Archived::ByHand));
        });
        let middle = bench.thread("Middle", |s| s.pinned = true);
        let first = bench.thread("First", |s| s.pinned = true);
        let below = bench.thread("Below", |s| {
            (s.pinned, s.parent) = (true, Some(first));
        });
        let recent = bench.thread("Recent", |_| {});
        let moves = |bench: &Bench, thread| {
            let showing = Showing {
                folded_groups: [Group::Pinned, Group::Spaces].into(),
                ..Showing::default()
            };
            [Direction::Up, Direction::Down].map(|direction| {
                let asked = move_by_one(&bench.index, &showing, thread, direction)?;
                assert_eq!(asked.thread, thread);
                Some(asked.before)
            })
        };
        assert_eq!(moves(&bench, middle), [None; 2], "an older gateway can't");
        bench.index.apply(News::ThreadOrder { order });
        assert_eq!(moves(&bench, first), [None, Some(Some(last))]);
        assert_eq!(moves(&bench, middle), [Some(Some(first)), Some(None)]);
        assert_eq!(moves(&bench, last), [Some(Some(middle)), None]);
        assert_eq!(moves(&bench, launch), [None, Some(None)]);
        assert_eq!(moves(&bench, home), [Some(Some(launch)), None]);
        for elsewhere in [hidden, below, recent] {
            assert_eq!(moves(&bench, elsewhere), [None; 2]);
        }
        let pinned = rows_in(&bench.index, &Showing::default(), OrderedSection::Pinned);
        assert_eq!(pinned, [first, middle, last]);
    }

    #[test]
    fn ring_turns_stagger_on_screen_and_rest_between_rounds() {
        assert_eq!(ring_turn(0, 0, 0), (RING_REST_SCALE, RING_REST_OPACITY));
        let (scale0, op0) = ring_turn(0, 0, 3);
        assert!((scale0 - RING_REST_SCALE).abs() < 1e-4);
        assert!((op0 - RING_REST_OPACITY).abs() < 1e-4);
        let peak_ms = (RING_TURN_MS as f32 * RING_PEAK_AT).round() as u64;
        let (scale_peak, op_peak) = ring_turn(peak_ms, 0, 3);
        assert!((scale_peak - RING_PEAK_SCALE).abs() < 1e-3);
        assert!((op_peak - 1.0).abs() < 1e-3);
        let (scale_next, op_next) = ring_turn(peak_ms + RING_STEP_MS, 1, 3);
        assert!((scale_next - RING_PEAK_SCALE).abs() < 1e-3);
        assert!((op_next - 1.0).abs() < 1e-3);
        let (scale_rest, op_rest) = ring_turn(RING_TURN_MS + 100, 0, 3);
        assert_eq!((scale_rest, op_rest), (RING_REST_SCALE, RING_REST_OPACITY));
    }

    #[test]
    fn an_open_subthread_below_an_archived_thread_still_shows() {
        let mut bench = Bench::new();
        let archived = |parent| {
            move |s: &mut Summary| {
                s.parent = parent;
                s.archived = Some(Archived::ByHand);
            }
        };
        let top = bench.thread("Top", archived(None));
        let middle = bench.thread("Middle", archived(Some(top)));
        let restored = bench.thread("Restored", |s| s.parent = Some(top));
        bench.thread("Its own", |s| {
            s.parent = Some(restored);
            s.patch("running", true);
        });
        let unsent = bench.thread("Not sent", archived(Some(middle)));
        let mut showing = Showing {
            open: Some(restored),
            ..Showing::default()
        };
        let titles = |showing: &Showing| lines(&sections(&bench.index, showing, 0));
        let expected = ["recent", "  Restored"];
        assert_eq!(titles(&showing), expected);
        showing.unsent = [unsent].into();
        let expected = ["recent", "  Not sent archived", "  Restored"];
        assert_eq!(titles(&showing), expected);
    }

    #[test]
    fn a_thread_without_its_parent_still_shows() {
        let mut bench = Bench::new();
        bench.thread("Orphan", |s| s.parent = Some(ThreadId::made_at(999)));
        assert_eq!(
            lines(&sections(&bench.index, &Showing::default(), 0)),
            ["recent", "  Orphan"]
        );
    }

    #[test]
    fn running_on_a_lost_computer_says_so() {
        let mut bench = Bench::new();
        bench.thread("Working", |s| s.patch("running", true));
        bench.device_is(|info| info.online = false);
        assert_eq!(
            lines(&sections(&bench.index, &Showing::default(), 0)),
            ["recent", "  Working offline"]
        );
    }

    #[test]
    fn active_threads_stay_in_one_newest_first_list_without_jumping() {
        let mut bench = Bench::new();
        let other = bench.another_project("web-app");
        let ask = |at| {
            move |s: &mut Summary| {
                (s.question, s.waiting_since_ms) = (Some(QuestionId::made_at(1)), Some(at));
            }
        };
        bench.thread("Early", ask(10));
        bench.thread("Late", ask(20));
        bench.thread("Testing", |s| {
            s.background = vec![BackgroundTask {
                id: "b1".into(),
                subject: "Run the tests".into(),
                since_ms: None,
                is_left: false,
                helper: None,
            }];
        });
        bench.thread("Talking", |s| {
            s.patch("running", true);
        });
        bench.thread("Answered", |s| s.unread = Some(2));
        bench.thread("Red", |s| {
            let checks = Checks::Failing;
            s.pr = Some(PullRequest { checks, ..pr(91) });
            s.unread = Some(2);
        });
        bench.thread("Seen", |s| s.patch("failed", true));
        let elsewhere = bench.thread("Elsewhere", ask(5));
        bench.index.threads.get_mut(&elsewhere).unwrap().target = other.into();
        bench.thread("Quiet", |_| {});
        bench.thread("Gone", |s| {
            s.patch("failed", true);
            s.archived = Some(Archived::ByHand);
        });
        assert_eq!(
            lines(&sections(&bench.index, &Showing::default(), 0)),
            [
                "recent",
                "  Quiet",
                "  Elsewhere",
                "  Seen",
                "  Red",
                "  Answered",
                "  Talking",
                "  Testing",
                "  Late",
                "  Early",
            ]
        );
    }

    #[test]
    fn background_work_is_working_while_left_behind_tasks_are_quiet() {
        let mut bench = Bench::new();
        let mut shown = |is_left: bool, change: fn(&mut Summary)| {
            let thread = bench.thread("t", |s| {
                s.background = vec![BackgroundTask {
                    id: "b1".into(),
                    subject: "Run the tests".into(),
                    since_ms: Some(60_000),
                    is_left,
                    helper: None,
                }];
                change(s);
            });
            let row = single_row(&bench.index, &Showing::default(), thread, 0);
            (row.state, row.detail)
        };
        assert_eq!(shown(false, |_| {}), (State::Working, String::new()));
        assert_eq!(shown(true, |_| {}), (State::Quiet, String::new()));
        assert_eq!(
            shown(false, |s| s.patch("running", true)),
            (State::Working, String::new())
        );
        assert_eq!(
            shown(false, |s| s.question = Some(QuestionId::made_at(1))),
            (State::NeedsYou, String::new())
        );
    }

    #[test]
    fn a_row_keeps_its_pull_requests_and_shows_age_unless_working_or_urgent() {
        let mut bench = Bench::new();
        let now = 20 * 60_000;
        let mut shown = |change: &dyn Fn(&mut Summary)| {
            let thread = bench.thread("t", |s| {
                s.pr = Some(pr(239));
                s.last_active_ms = now - 5 * 60_000;
                change(s);
            });
            let row = single_row(&bench.index, &Showing::default(), thread, now);
            (row.pr.map(|pr| pr.each[0].number), row.detail)
        };
        let waits = |what: Awaited| {
            move |s: &mut Summary| {
                s.waits = vec![Wait {
                    id: WaitId::made_at(1),
                    what: what.clone(),
                    text: String::new(),
                    until_ms: 9,
                    has_deadline: false,
                    is_automatic: false,
                    auto_track: Default::default(),
                }];
            }
        };
        assert_eq!(shown(&|_| {}), (Some(239), "5m".to_owned()));
        assert_eq!(
            shown(&|s| s.patch("running", true)),
            (Some(239), String::new())
        );
        assert_eq!(
            shown(&waits(Awaited::Checks { pr: None })),
            (Some(239), "5m".to_owned())
        );
        assert_eq!(
            shown(&waits(Awaited::Review { pr: None })),
            (Some(239), "5m".to_owned())
        );
        assert_eq!(
            shown(&waits(Awaited::Threads { threads: vec![] })),
            (Some(239), "5m".to_owned())
        );
        let tries_again = |s: &mut Summary| {
            s.patch("paused_until_ms", 9);
            s.patch("auto_resume", true);
            s.patch("cut_off", CutOff::Meh);
        };
        assert_eq!(shown(&tries_again), (Some(239), "5m".to_owned()));
        assert_eq!(
            shown(&waits(Awaited::Time)),
            (Some(239), formatting::clock(9))
        );
        let had_another = |s: &mut Summary| s.other_prs = vec![pr(7)];
        assert_eq!(shown(&had_another), (Some(239), "5m".to_owned()));
    }

    #[test]
    fn a_pull_request_that_needs_a_fix_is_red_and_its_thread_didnt_fail() {
        let mut bench = Bench::new();
        let mut shown = |is_unread: bool| {
            let red = bench.thread("Red", |s| {
                let status = PrStatus::ChecksFail;
                s.pr = Some(PullRequest { status, ..pr(91) });
                s.unread = is_unread.then_some(2);
            });
            let row = single_row(&bench.index, &Showing::default(), red, 0);
            (row.state, row.pr.unwrap().tone, row.says)
        };
        let (failed, says) = (Tone::Failed, "pull request needs a fix");
        assert_eq!(shown(false), (State::Quiet, failed, says));
        let says = "pull request needs a fix, unread";
        assert_eq!(shown(true), (State::Unread, failed, says));
    }

    #[test]
    fn a_subthread_that_needs_you_marks_its_parent_in_place() {
        let mut bench = Bench::new();
        let top = bench.thread("Top", |_| {});
        bench.thread("Other", |_| {});
        bench.thread("Child", |s| {
            (s.parent, s.question) = (Some(top), Some(QuestionId::made_at(1)));
        });
        let showing = Showing {
            open: Some(top),
            ..Showing::default()
        };
        let shown = sections(&bench.index, &showing, 0);
        assert_eq!(lines(&shown), ["recent", "  Other", "  Top"]);
        assert_eq!(shown[0].rows[1].state, State::NeedsYou);
    }

    #[test]
    fn a_thread_stays_put_through_every_state_transition() {
        let mut bench = Bench::new();
        bench.thread("Older", |_| {});
        let turn = bench.thread("Turn", |_| {});
        bench.thread("Newer", |_| {});
        let changes: [fn(&mut Summary); 5] = [
            |s| s.patch("running", true),
            |s| s.question = Some(QuestionId::made_at(1)),
            |s| {
                s.patch("running", false);
                (s.question, s.unread) = (None, Some(1));
            },
            |s| s.patch("failed", true),
            |s| s.unread = None,
        ];
        for change in changes {
            bench.index.threads.get_mut(&turn).unwrap().changes(change);
            assert_eq!(
                lines(&sections(&bench.index, &Showing::default(), 0)),
                ["recent", "  Newer", "  Turn", "  Older"]
            );
        }
    }

    #[test]
    fn a_pinned_thread_stays_put_through_a_turn() {
        let mut bench = Bench::new();
        bench.thread("Older", |s| s.pinned = true);
        let turn = bench.thread("Turn", |s| s.pinned = true);
        bench.thread("Newer", |s| s.pinned = true);
        let changes: [fn(&mut Summary); 5] = [
            |s| s.patch("running", true),
            |s| s.question = Some(QuestionId::made_at(1)),
            |s| {
                s.patch("running", false);
                (s.question, s.unread) = (None, Some(1));
            },
            |s| s.patch("failed", true),
            |s| s.unread = None,
        ];
        for change in changes {
            bench.index.threads.get_mut(&turn).unwrap().changes(change);
            assert_eq!(
                lines(&sections(&bench.index, &Showing::default(), 0)),
                ["pinned", "  Newer", "  Turn", "  Older"]
            );
        }
    }

    #[test]
    fn a_thread_keeps_its_place_while_what_you_allowed_is_done() {
        let mut bench = Bench::new();
        let asks = bench.thread("Asks", |_| {});
        bench.thread("Works", |s| s.patch("running", true));
        let permission = PermissionId::made_at(1);
        let mut shown = |state: PermissionState| {
            let request = PermissionRequest {
                thread: asks,
                state,
                scopes: Default::default(),
                format: 1,
                title: "Add Toy".into(),
                says: String::new(),
                trouble: None,
                where_to_answer: String::new(),
                asked_ms: 1,
            };
            bench.index.apply(News::Permission {
                permission,
                request: Some(Box::new(request)),
            });
            let open = bench.index.open_permission(asks);
            let listed = bench.index.threads.get_mut(&asks).unwrap();
            listed.asks_permission(open);
            let sections = sections(&bench.index, &Showing::default(), 0);
            let row = sections
                .iter()
                .flat_map(|its| its.rows.iter().map(move |row| (its.group, row)))
                .find(|(_, row)| row.thread == asks)?;
            Some((row.0, row.1.state))
        };
        let waits = Some((Group::Recent, State::NeedsYou));
        assert_eq!(shown(PermissionState::Waiting), waits);
        let is_done = Some((Group::Recent, State::Later));
        assert_eq!(shown(PermissionState::Approved), is_done);
        assert_eq!(shown(PermissionState::Done), is_done);
        assert_eq!(shown(PermissionState::Declined), is_done);
    }

    #[test]
    fn a_thread_that_goes_on_by_itself_says_when_if_that_is_known() {
        let mut bench = Bench::new();
        let mut says = |at_ms| {
            let thread = bench.thread("t", |s| {
                s.wake_ups = vec![WakeUp {
                    id: "c".into(),
                    text: String::new(),
                    at_ms,
                }];
            });
            let row = single_row(&bench.index, &Showing::default(), thread, 0);
            (row.says, row.state, row.detail)
        };
        assert_eq!(
            says(Some(9)),
            ("waiting", State::Later, formatting::clock(9))
        );
        assert_eq!(says(None), ("waiting", State::Later, String::new()));
    }

    #[test]
    fn a_thread_that_cant_start_yet_waits_and_says_for_what() {
        let mut bench = Bench::new();
        let mut shown = |online, is_restarting| {
            let thread = bench.thread("t", |s| {
                s.patch("due", true);
                s.background = vec![BackgroundTask {
                    id: "b".into(),
                    subject: "./dev test".into(),
                    since_ms: Some(1),
                    is_left: false,
                    helper: None,
                }];
            });
            bench.device_is(|info| {
                (info.online, info.update.is_restarting) = (online, is_restarting);
                info.threads.line = Some(Line {
                    most: 1,
                    threads: vec![thread],
                });
            });
            let row = single_row(&bench.index, &Showing::default(), thread, 0);
            (row.state, row.says, row.detail)
        };
        let queued = "waiting for another thread";
        let later = |says, detail: &str| (State::Later, says, detail.to_owned());
        assert_eq!(shown(true, false), later(queued, "queued"));
        assert_eq!(shown(true, true), later(queued, "queued"));
        assert_eq!(shown(false, true), later(queued, "queued"));
        assert_eq!(shown(false, false), later("offline", "offline"));
    }

    #[test]
    fn a_subthread_that_hasnt_started_isnt_finished() {
        let mut bench = Bench::new();
        let top = bench.thread("Top", |_| {});
        bench.thread("Child", |s| {
            s.parent = Some(top);
            s.patch("due", true);
        });
        let showing = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        let sections = sections(&bench.index, &showing, 0);
        assert_eq!(lines(&sections), ["recent", "  Top"]);
        assert_eq!(sections[0].rows[0].state, State::Working);
    }

    #[test]
    fn whoever_waited_longest_is_first() {
        let mut bench = Bench::new();
        let ask = |at| {
            move |s: &mut Summary| {
                (s.question, s.waiting_since_ms) = (Some(QuestionId::made_at(1)), Some(at))
            }
        };
        let late = bench.thread("late", ask(20));
        let early = bench.thread("early", ask(10));
        assert_eq!(waiting(&bench.index), [early, late]);
        let say = |besides| need_you(&bench.index, besides);
        assert_eq!(say(None).unwrap(), "2 need you");
        assert_eq!(say(Some(late)).unwrap(), "1 more needs you");
        bench.index.threads.remove(&early);
        let say = |besides| need_you(&bench.index, besides);
        assert_eq!(say(None).unwrap(), "1 needs you");
        assert_eq!(say(Some(late)), None);
    }

    #[test]
    fn an_adopted_chat_nests_under_its_space_and_returns_top_level_when_detached() {
        let mut bench = Bench::new();
        let (_space_id, space_thread) = bench.space("Launch");
        let chat_room = bench.chats_in(None);
        let chat_thread = bench.chat(chat_room, "songs-of-syx");
        bench
            .index
            .threads
            .get_mut(&chat_thread)
            .unwrap()
            .summary
            .patch("running", true);
        let info = bench.index.workers[&bench.worker].clone();
        let updated = bench.index.threads[&chat_thread]
            .clone()
            .on(chat_thread, Some(&info));
        bench.index.threads.insert(chat_thread, updated);

        let showing = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        assert_eq!(
            lines(&sections(&bench.index, &showing, 0)),
            ["spaces", "  Launch", "recent", "  songs-of-syx"]
        );

        bench
            .index
            .threads
            .get_mut(&chat_thread)
            .unwrap()
            .summary
            .parent = Some(space_thread);
        let nested = sections(&bench.index, &showing, 0);
        assert_eq!(lines(&nested), ["spaces", "  Launch"]);
        assert_eq!(nested[0].rows[0].state, State::Working);
        let children = subthreads::of(&bench.index, space_thread);
        assert_eq!(children[&chat_thread].title, "songs-of-syx");
        assert_eq!(
            children[&chat_thread].project,
            Some(subthreads::SubthreadProject {
                name: "Chats".into(),
                icon: ProjectIcon::Chat,
            })
        );
        assert_eq!(
            subthreads::section(&bench.index, space_thread, &BTreeSet::new(), 0)
                .unwrap()
                .total,
            1
        );

        bench
            .index
            .threads
            .get_mut(&chat_thread)
            .unwrap()
            .summary
            .parent = None;
        assert_eq!(
            lines(&sections(&bench.index, &showing, 0)),
            ["spaces", "  Launch", "recent", "  songs-of-syx"]
        );
    }

    #[test]
    fn subthreads_never_offer_mark_as_unread() {
        let mut bench = Bench::new();
        let parent = bench.thread("Parent", |_| {});
        let child = bench.thread("Child", |s| s.parent = Some(parent));
        assert_eq!(
            Marks::of(&bench.index.threads[&parent]),
            Some(Marks::Unread)
        );
        assert_eq!(Marks::of(&bench.index.threads[&child]), None);

        let older_gateway_child = bench.index.threads.get_mut(&child).unwrap();
        older_gateway_child.summary.unread = Some(1);
        older_gateway_child.status.is_unread = true;
        older_gateway_child.status.is = State::Unread;
        assert_eq!(unread(&bench.index), []);
        let day = 24 * 60 * 60 * 1000;
        let now = 20 * day;
        bench
            .index
            .threads
            .get_mut(&parent)
            .unwrap()
            .summary
            .last_active_ms = now - 3 * day;
        bench
            .index
            .threads
            .get_mut(&child)
            .unwrap()
            .summary
            .last_active_ms = now - 3 * day;
        let showing = Showing {
            other_expanded: true,
            ..Showing::default()
        };
        assert_eq!(
            lines(&sections(&bench.index, &showing, now)),
            ["other", "  Parent 3d"]
        );
    }

    #[test]
    fn folding_groups_keeps_open_row_and_reports_hidden_urgent() {
        let mut bench = Bench::new();
        let (_space_id, _space_thread) = bench.space("Launch");
        let _pinned = bench.thread("Pinned work", |s| {
            s.pinned = true;
            s.question = Some(QuestionId::made_at(1));
        });
        let recent_open = bench.thread("Open recent", |_| {});
        let _recent_other = bench.thread("Hidden recent", |_| {});

        let mut showing = Showing {
            open: Some(recent_open),
            ..Showing::default()
        };
        showing.folded_groups.insert(Group::Spaces);
        showing.folded_groups.insert(Group::Pinned);
        showing.folded_groups.insert(Group::Recent);

        let list = sections(&bench.index, &showing, 0);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].group, Group::Spaces);
        assert_eq!(list[0].name, "Spaces");
        assert!(list[0].is_folded);
        assert!(list[0].rows.is_empty());
        assert_eq!(list[0].hidden_count, 1);
        assert_eq!(list[0].hides, None);

        assert_eq!(list[1].group, Group::Pinned);
        assert_eq!(list[1].name, "Pinned");
        assert!(list[1].is_folded);
        assert!(list[1].rows.is_empty());
        assert_eq!(list[1].hidden_count, 1);
        assert_eq!(list[1].hides.map(|h| h.state), Some(State::NeedsYou));

        assert_eq!(list[2].group, Group::Recent);
        assert_eq!(list[2].name, "Recent");
        assert!(list[2].is_folded);
        assert_eq!(list[2].rows.len(), 1);
        assert_eq!(list[2].rows[0].thread, recent_open);
        assert_eq!(list[2].hidden_count, 1);
        assert_eq!(list[2].hides, None);
    }

    #[test]
    fn space_rows_carry_capped_non_archived_artifacts_and_expand_when_active() {
        let mut bench = Bench::new();
        let (space_id, space_thread) = bench.space("Songs of Syx");
        for i in 0..7u64 {
            let id = meh_proto::id::ArtifactId::made_at(100 + i);
            bench.index.artifacts.insert(
                id,
                meh_proto::artifact::ArtifactSummary {
                    id,
                    kind: meh_proto::artifact::ArtifactKind::Widget,
                    scope: meh_proto::artifact::ArtifactScope::Space(space_id),
                    name: format!("Map {i}"),
                    icon: Some("map".into()),
                    latest_version: 1,
                    state_schema_version: 1,
                    state_rev: 0,
                    has_errors: i == 6,
                    is_sandboxed: false,
                    created_at_ms: i,
                    updated_at_ms: 1000 + i,
                    archived_at_ms: (i == 0).then_some(500),
                },
            );
        }
        let mut showing = Showing::default();
        let list = sections(&bench.index, &showing, 0);
        let space_row = list[0].rows[0].space.as_ref().unwrap();
        assert_eq!(list[0].rows[0].thread, space_thread);
        assert_eq!(space_row.total_artifacts, 6);
        assert_eq!(space_row.artifacts.len(), MAX_SIDEBAR_ARTIFACTS);
        assert_eq!(space_row.artifacts[0].name, "Map 6");
        assert!(space_row.artifacts[0].has_errors);

        assert!(showing.is_space_expanded(space_id, true));
        assert!(!showing.is_space_expanded(space_id, false));
        showing.toggle_space_expanded(space_id, true);
        assert!(!showing.is_space_expanded(space_id, true));
        showing.toggle_space_expanded(space_id, true);
        assert!(showing.is_space_expanded(space_id, true));
        assert!(!showing.is_space_expanded(space_id, false));
        showing.toggle_space_expanded(space_id, false);
        assert!(showing.is_space_expanded(space_id, false));
        showing.toggle_space_expanded(space_id, false);
        assert!(!showing.is_space_expanded(space_id, false));
        assert!(showing.is_space_expanded(space_id, true));

        let oldest_active_id = bench
            .index
            .artifacts
            .values()
            .find(|a| a.name == "Map 1")
            .unwrap()
            .id;
        assert!(!space_row.artifacts.iter().any(|a| a.id == oldest_active_id));
        assert_eq!(
            space_of_artifact(&bench.index, oldest_active_id),
            Some(space_id)
        );
    }
}
