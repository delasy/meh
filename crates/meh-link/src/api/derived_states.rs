use super::{
    Index, News,
    devices::{DeviceState, TagState},
    extensions::{self, ExtensionOn, ExtensionState},
    profiles::ProfileState,
};
use crate::shared::State;
use meh_proto::id::{DeviceId, ProfileId, ThreadId};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DerivedStates {
    pub devices: BTreeMap<DeviceId, DeviceState>,
    pub profiles: BTreeMap<ProfileId, ProfileState>,
    pub extensions: BTreeMap<String, ExtensionState>,
    pub tags: Option<BTreeMap<String, TagState>>,
}

pub(super) fn keep<K: Ord, V>(all: &mut BTreeMap<K, V>, id: K, state: Option<V>) {
    match state {
        Some(state) => drop(all.insert(id, state)),
        None => drop(all.remove(&id)),
    }
}

fn differing<K: Ord + Clone, V: PartialEq>(
    was: &BTreeMap<K, V>,
    is: BTreeMap<K, V>,
) -> Vec<(K, Option<V>)> {
    let gone = was.keys().filter(|id| !is.contains_key(id));
    let gone: Vec<_> = gone.map(|id| (id.clone(), None)).collect();
    let changed = is.into_iter().filter(|(id, now)| was.get(id) != Some(now));
    let changed = changed.map(|(id, now)| (id, Some(now)));
    gone.into_iter().chain(changed).collect()
}

fn could_change_any(news: &News) -> bool {
    match news {
        News::All { .. }
        | News::State { .. }
        | News::Worker { .. }
        | News::App { .. }
        | News::Load { .. }
        | News::Quota { .. }
        | News::Models { .. }
        | News::GitHub { .. }
        | News::Updates { .. }
        | News::NewestAgents { .. }
        | News::NewestCommands { .. }
        | News::Service { .. } => true,
        News::DeviceIs { .. }
        | News::ProfileIs { .. }
        | News::ExtensionIs { .. }
        | News::TagIs { .. }
        | News::Thread { .. }
        | News::ThreadGone { .. }
        | News::Space { .. }
        | News::Artifact { .. }
        | News::HeldMessages { .. }
        | News::HeldAnswers { .. }
        | News::Permission { .. }
        | News::AwaitedSignIns { .. }
        | News::Starting { .. }
        | News::LeftTheList { .. }
        | News::NotOnTheList { .. }
        | News::SignIns { .. }
        | News::AgentSignIn { .. }
        | News::Icons { .. }
        | News::ConnectorTools { .. }
        | News::Connector { .. }
        | News::Todos { .. }
        | News::Pr { .. }
        | News::SkillSources { .. }
        | News::ExtensionCatalogs { .. }
        | News::Work { .. }
        | News::Waiting { .. }
        | News::Alert { .. }
        | News::SignInAlert { .. }
        | News::DeviceAlert { .. }
        | News::DoorAlert { .. }
        | News::Notified { .. }
        | News::NotificationsSeen { .. }
        | News::NotificationsCleared { .. }
        | News::UpdatesFinished { .. }
        | News::Flags { .. }
        | News::LastHere { .. }
        | News::SlowMove { .. }
        | News::PanelsOpened { .. }
        | News::ThreadOrder { .. }
        | News::PagesUnread { .. }
        | News::Automation { .. }
        | News::AutomationFinding { .. }
        | News::Moved { .. } => false,
    }
}

fn could_change_a_mark(news: &News) -> bool {
    !matches!(
        news,
        News::Load { .. } | News::Quota { .. } | News::NewestAgents { .. }
    )
}

impl DerivedStates {
    pub fn of(index: &Index, now_ms: u64) -> Self {
        let devices = index.state.devices.keys().chain(index.workers.keys());
        let devices = devices.filter_map(|id| Some((*id, DeviceState::of(index, *id)?)));
        let profiles = index.state.profiles.keys();
        let profiles = profiles.filter_map(|id| Some((*id, ProfileState::of(index, *id, now_ms)?)));
        let extensions = index.state.extension_ids();
        let extensions = extensions.map(|id| (id.clone(), ExtensionState::of(index, id)));
        Self {
            devices: devices.collect(),
            profiles: profiles.collect(),
            extensions: extensions.collect(),
            tags: Some(TagState::all(index)),
        }
    }

    pub fn said_by_the_gateway(index: &Index, now_ms: u64) -> Self {
        let mut all = Self::of(index, now_ms);
        index.mark_extensions(&mut all);
        all
    }

    fn with_marks_of(mut self, told: &Index) -> Self {
        for (id, its) in &mut self.extensions {
            its.mark.clone_from(&told.extension(id).mark);
        }
        self
    }

    fn becomes(&self, now: Self) -> Vec<News> {
        let devices = differing(&self.devices, now.devices).into_iter();
        let devices = devices.map(|(device, state)| News::DeviceIs {
            device,
            state: state.map(Box::new),
        });
        let profiles = differing(&self.profiles, now.profiles).into_iter();
        let profiles = profiles.map(|(profile, state)| News::ProfileIs {
            profile,
            state: state.map(Box::new),
        });
        let extensions = differing(&self.extensions, now.extensions).into_iter();
        let extensions =
            extensions.map(|(extension, state)| News::ExtensionIs { extension, state });
        let none = BTreeMap::new();
        let tags = self.tags.as_ref().unwrap_or(&none);
        let tags = differing(tags, now.tags.unwrap_or_default()).into_iter();
        let tags = tags.map(|(tag, state)| News::TagIs { tag, state });
        let states = devices.chain(profiles).chain(extensions);
        states.chain(tags).collect()
    }
}

impl Index {
    pub(super) fn said(&mut self) -> &mut DerivedStates {
        self.states.get_or_insert_default()
    }

    pub fn expect(&mut self, state: State, now_ms: u64) {
        let is_told = self.states.is_some();
        let kept_switches: BTreeMap<_, _> = self
            .states
            .as_ref()
            .into_iter()
            .flat_map(|all| &all.devices)
            .map(|(id, state)| (*id, state.switches.keys().copied().collect::<Vec<_>>()))
            .collect();
        let now = |index: &Self| {
            let mut states = DerivedStates::of(index, now_ms).with_marks_of(index);
            for (id, allowed) in &kept_switches {
                if let Some(device) = states.devices.get_mut(id) {
                    device.switches.retain(|scope, _| allowed.contains(scope));
                }
            }
            states
        };
        let before = is_told.then(|| now(self));
        self.state = state;
        let changes = before.map(|before| before.becomes(now(self)));
        for change in changes.into_iter().flatten() {
            self.apply(change);
        }
    }

    pub fn states_after(&self, news: &[News], now_ms: u64) -> Vec<News> {
        let could_change =
            |its: &News| could_change_any(its) || extensions::could_change(self, its);
        match news.iter().any(could_change) {
            true if news.iter().any(could_change_a_mark) => self.states_that_changed(now_ms),
            true => self.that_differ_from(DerivedStates::of(self, now_ms).with_marks_of(self)),
            false => vec![],
        }
    }

    pub fn states_that_changed(&self, now_ms: u64) -> Vec<News> {
        self.that_differ_from(DerivedStates::said_by_the_gateway(self, now_ms))
    }

    fn that_differ_from(&self, now: DerivedStates) -> Vec<News> {
        self.states
            .as_ref()
            .unwrap_or(&DerivedStates::default())
            .becomes(now)
    }

    pub fn device(&self, id: DeviceId) -> Cow<'_, DeviceState> {
        said_or(self.states.as_ref().map(|all| all.devices.get(&id)), || {
            DeviceState::of(self, id)
        })
    }

    pub fn profile(&self, id: ProfileId, now_ms: u64) -> Cow<'_, ProfileState> {
        said_or(
            self.states.as_ref().map(|all| all.profiles.get(&id)),
            || ProfileState::of(self, id, now_ms),
        )
    }

    pub fn extension(&self, id: &str) -> Cow<'_, ExtensionState> {
        said_or(
            self.states.as_ref().map(|all| all.extensions.get(id)),
            || Some(ExtensionState::of(self, id)),
        )
    }

    pub fn what_a_screen_lacks(&self, thread: ThreadId, by: &str) -> Option<String> {
        let device = self.threads.get(&thread)?.worker;
        match self.extension(by).is_on(device) {
            ExtensionOn::Ready { but } => but.as_ref().map(|but| but.what.clone()),
            _ => None,
        }
    }

    pub fn tags(&self) -> Cow<'_, BTreeMap<String, TagState>> {
        match self.states.as_ref().and_then(|all| all.tags.as_ref()) {
            Some(said) => Cow::Borrowed(said),
            None => Cow::Owned(TagState::all(self)),
        }
    }

    pub fn tags_of(&self, device: DeviceId) -> BTreeSet<String> {
        self.tags_where(|its| its.on.contains(&device))
    }

    pub fn tags_by_itself(&self, device: DeviceId) -> BTreeSet<String> {
        self.tags_where(|its| its.by_itself.contains(&device))
    }

    pub fn tags_where(&self, is: impl Fn(&TagState) -> bool) -> BTreeSet<String> {
        let said = self.tags();
        let those = said.iter().filter(|(_, its)| is(its));
        those.map(|(tag, _)| tag.clone()).collect()
    }

    pub fn tag(&self, tag: &str) -> TagState {
        let its = self.tags().get(tag).cloned();
        its.unwrap_or_else(|| TagState::named(self, tag))
    }
}

fn said_or<T: Clone + Default>(
    said: Option<Option<&T>>,
    by_an_older_gateway: impl FnOnce() -> Option<T>,
) -> Cow<'_, T> {
    match said {
        Some(Some(said)) => Cow::Borrowed(said),
        Some(None) => Cow::default(),
        None => Cow::Owned(by_an_older_gateway().unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::{
            agents::{AgentUpdate, Presence},
            devices::DeviceIs,
            profiles::Room,
        },
        system_load::ResourcePressure,
    };
    use meh_proto::profile::Harness;
    use serde_json::json;

    #[test]
    fn what_a_newer_gateway_says_is_read_as_far_as_its_known() {
        let (device, profile) = (DeviceId::made_at(1), ProfileId::made_at(2));
        let said = json!({
            "devices": { device.to_string(): {
                "is": "asleep",
                "short_of": ["disk", "patience"],
                "agents": { "Codex": {
                    "is": "borrowed",
                    "behind": { "step": "thinks_about_it", "for_ms": 3 },
                } },
            } },
            "profiles": { profile.to_string(): {
                "room": { "is": "shared", "with": 3 },
                "models": { "opus": { "is": "shared" } },
            } },
            "moods": [],
        });
        let states: DerivedStates = serde_json::from_value(said).unwrap();
        let its = &states.devices[&device];
        assert_eq!(
            (its.is, &its.short_of[..]),
            (DeviceIs::Unknown, &[ResourcePressure::Disk][..])
        );
        let agent = its.agent(Harness::Codex).unwrap();
        assert_eq!(agent.is, Presence::Unknown);
        assert_eq!(agent.behind, Some(AgentUpdate::Unknown));
        let profile = &states.profiles[&profile];
        assert_eq!(
            (&profile.room, profile.room_of("opus")),
            (&Room::Unknown, Room::Unknown)
        );
    }
}
