use meh_link::api::{Index, Listed, News};
use meh_proto::{
    artifact::ArtifactScope,
    id::{AutomationId, AutomationRunId, ThreadId},
};
use std::collections::BTreeSet;

#[derive(Default)]
pub struct HiddenSpaces {
    threads: BTreeSet<ThreadId>,
    automations: BTreeSet<AutomationId>,
    findings: BTreeSet<AutomationRunId>,
}

impl HiddenSpaces {
    pub fn remove_from(&mut self, index: &mut Index) {
        let spaces = std::mem::take(&mut index.spaces);
        self.threads
            .extend(spaces.values().map(|its| its.thread_id));
        let threads = index.threads.iter();
        let theirs = threads.filter(|(_, its)| {
            its.target.space().is_some()
                || its
                    .automation
                    .is_some_and(|auto| auto.owner.space().is_some())
        });
        self.threads.extend(theirs.map(|(thread, _)| *thread));
        self.automations.extend(
            index
                .automations
                .iter()
                .filter(|(_, its)| its.owner.space().is_some())
                .map(|(id, _)| *id),
        );
        self.findings.extend(
            index
                .automation_findings
                .iter()
                .filter(|(_, its)| its.owner.space().is_some())
                .map(|(id, _)| *id),
        );
        index.state.spaces.clear();
        if let Some(order) = &mut index.thread_order {
            order.spaces.clear();
        }
        let is_shown = |thread: &ThreadId| !self.threads.contains(thread);
        index.threads.retain(|thread, _| is_shown(thread));
        index.held_messages.retain(|thread, _| is_shown(thread));
        index.held_answers.retain(|thread, _| is_shown(thread));
        index.starting.retain(|thread, _| is_shown(thread));
        index.permissions.retain(|_, its| is_shown(&its.thread));
        index.awaited_sign_ins.retain(|thread, _| is_shown(thread));
        let unread = &mut index.notifications.unread;
        unread.retain(|thread, _| is_shown(thread));
        index.last_here = index.last_here.take().filter(|its| is_shown(&its.thread));
        index.artifacts.retain(|_, its| match its.scope {
            ArtifactScope::Space(_) => false,
            ArtifactScope::Thread(thread) => is_shown(&thread),
            ArtifactScope::Project(_) | ArtifactScope::Global => true,
        });
        index
            .automations
            .retain(|id, _| !self.automations.contains(id));
        index
            .automation_findings
            .retain(|id, _| !self.findings.contains(id));
    }

    fn hides_listed(&mut self, thread: ThreadId, listed: Option<&Listed>) -> bool {
        if listed.is_some_and(|listed| {
            listed.target.space().is_some()
                || listed
                    .automation
                    .is_some_and(|auto| auto.owner.space().is_some())
        }) {
            self.threads.insert(thread);
        }
        self.threads.contains(&thread)
    }

    pub fn shown(&mut self, mut news: News) -> Option<News> {
        let is_hidden = match &mut news {
            News::All { index } => {
                self.remove_from(index);
                false
            }
            News::State { state, .. } => {
                state.spaces.clear();
                false
            }
            News::ThreadOrder { order } => {
                order.spaces.clear();
                false
            }
            News::Space { summary, .. } => {
                self.threads
                    .extend(summary.as_ref().map(|its| its.thread_id));
                true
            }
            News::Thread { thread, listed } => self.hides_listed(*thread, Some(listed)),
            News::NotOnTheList { thread, listed } => self.hides_listed(*thread, listed.as_deref()),
            News::LeftTheList { threads } => {
                threads.retain(|thread| !self.threads.contains(thread));
                threads.is_empty()
            }
            News::Alert {
                thread, threads, ..
            } => {
                threads.retain(|thread| !self.threads.contains(thread));
                self.threads.contains(thread)
            }
            News::LastHere { last_here } => {
                *last_here = last_here
                    .take()
                    .filter(|its| !self.threads.contains(&its.thread));
                false
            }
            News::ThreadGone { thread }
            | News::HeldMessages { thread, .. }
            | News::HeldAnswers { thread, .. }
            | News::AwaitedSignIns { thread, .. }
            | News::Starting { thread, .. }
            | News::Notified { thread, .. } => self.threads.contains(thread),
            News::Permission {
                request: Some(request),
                ..
            } => self.threads.contains(&request.thread),
            News::Artifact {
                summary: Some(summary),
                ..
            } => match summary.scope {
                ArtifactScope::Space(_) => true,
                ArtifactScope::Thread(thread) => self.threads.contains(&thread),
                ArtifactScope::Project(_) | ArtifactScope::Global => false,
            },
            News::Automation {
                automation,
                summary: Some(summary),
            } => {
                if summary.owner.space().is_some() {
                    self.automations.insert(*automation);
                    true
                } else {
                    false
                }
            }
            News::Automation {
                automation,
                summary: None,
            } => self.automations.remove(automation),
            News::AutomationFinding {
                run,
                finding: Some(finding),
            } => {
                if finding.owner.space().is_some() {
                    self.findings.insert(*run);
                    true
                } else {
                    false
                }
            }
            News::AutomationFinding { run, finding: None } => self.findings.remove(run),
            News::Artifact { summary: None, .. }
            | News::Permission { request: None, .. }
            | News::Worker { .. }
            | News::App { .. }
            | News::Load { .. }
            | News::Quota { .. }
            | News::Models { .. }
            | News::AgentSignIn { .. }
            | News::SignIns { .. }
            | News::DeviceIs { .. }
            | News::ProfileIs { .. }
            | News::ExtensionIs { .. }
            | News::TagIs { .. }
            | News::Icons { .. }
            | News::ConnectorTools { .. }
            | News::Connector { .. }
            | News::Service { .. }
            | News::Todos { .. }
            | News::Pr { .. }
            | News::GitHub { .. }
            | News::SkillSources { .. }
            | News::ExtensionCatalogs { .. }
            | News::Work { .. }
            | News::Waiting { .. }
            | News::Updates { .. }
            | News::NewestAgents { .. }
            | News::NewestCommands { .. }
            | News::SignInAlert { .. }
            | News::DeviceAlert { .. }
            | News::DoorAlert { .. }
            | News::NotificationsSeen { .. }
            | News::NotificationsCleared { .. }
            | News::UpdatesFinished { .. }
            | News::Flags { .. }
            | News::SlowMove { .. }
            | News::PanelsOpened { .. }
            | News::PagesUnread { .. }
            | News::Moved { .. } => false,
        };
        (!is_hidden).then_some(news)
    }
}
