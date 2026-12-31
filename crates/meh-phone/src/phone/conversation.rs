use super::{Actor, DOESNT_MANAGE, Done, ON_YOUR_COMPUTER, ToastKind, ToastWords};
use crate::{
    commands::Does, draft_migration, menu::Pick, new_thread::Starting,
    notification_reply::FromOutside, panel::expanded_item::ShownId, sync_status::RefreshedBy,
};
use meh_client::{
    answers::Answer,
    client_state::{Changed, FilledIn, Problem},
    compose::{self, Start},
    conversation::Wants,
    drafts::{self, Brings, Of},
    files::Linked,
    id_across_versions, now_ms,
    outbox::why_cant_write_to,
    permissions::AwaitedSignInKind,
    sidebar,
    tabs::Key,
    thread_commands::ToThread,
    views::CHANGE,
    webview_inbound::{BlockRef, Opens},
};
use meh_link::{
    api::{
        ScreenRef, StartThread, Whose, archived_along,
        automations::DismissAutomationFindings,
        threads::{
            ArchiveThread, ChooseModel, DetachThread, MarkUnread, PinThread, RenameThread,
            RestoreThread, StopThread,
        },
    },
    habitat::HabitatRequirement,
    shared::Where,
};
use meh_proto::{
    extension::ExtensionMetadata,
    goal,
    id::{FileId, MessageId, ProjectId, ThreadId},
    shown_item::ShownItemRef,
    thread::ThreadTarget,
};
use serde_json::{Value, json};
use std::time::Instant;

impl Actor {
    pub(super) fn tell_drafts(&mut self) {
        let said = self.writing.starts_over(&self.board);
        self.tell(said);
    }

    pub(super) fn forgets_older_drafts(&self) {
        if self.mock.is_some() {
            return;
        }
        let _ = std::fs::remove_file(draft_migration::file(&self.home));
    }

    pub(super) fn attach(&mut self, id: Option<u64>, of: Of, name: String, brings: Brings) {
        *self.arriving.entry(of.clone()).or_default() += 1;
        let generation = self.draft_generations.get(&of).copied().unwrap_or(0);
        let (keeper, done) = (self.board.drafts().keeper(), self.done.clone());
        self.runtime.spawn(async move {
            let keeps = meh_telemetry::blocking(move || keeper.keep(&name, brings, now_ms()));
            let kept = keeps.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = done.send(Done::Attached(id, of, generation, kept));
        });
    }

    pub(super) fn attached(
        &mut self,
        id: Option<u64>,
        of: Of,
        generation: u64,
        kept: Result<drafts::Arrived, String>,
    ) {
        self.arriving.retain(|its, left| {
            *left -= usize::from(its == &of);
            *left > 0
        });
        let current = self.draft_generations.get(&of).copied().unwrap_or(0);
        if generation != current {
            if let Ok(file) = kept {
                file.discard();
            }
            self.reply(id, Ok(Value::Null));
            return;
        }
        let kept = kept.map(|file| {
            let file_id = file.file.id;
            self.board.attaches(&of, file);
            if !self.shut_out.is_shut_out() {
                self.tell(crate::drafts::attached(&self.board, &of));
            }
            json!({"id": file_id})
        });
        self.reply(id, kept);
    }

    fn put_back(&mut self, thread: ThreadId, words: &str) {
        self.board.puts_back(&Of::Thread(thread), words);
        self.tell(crate::drafts::back(&Of::Thread(thread), words));
    }

    pub(super) fn answered(&mut self, answer: &Answer) {
        let thread = answer.thread;
        self.tell(json!({"heard": "answered", "thread": thread}));
        let id = self.outside.ended(answer.question);
        self.reply(id, Ok(Value::Null));
    }

    pub(super) fn not_answered(&mut self, answer: &Answer, Problem { what, why, .. }: &Problem) {
        if let Some(words) = &answer.typed {
            self.tell(crate::drafts::back(&Of::Thread(answer.thread), words));
        }
        if let Some(id) = self.outside.ended(answer.question) {
            self.reply(Some(id), Err(format!("{what}: {why}")));
        }
        self.toast_failed(what, why);
    }

    pub(super) fn answer_from_outside(&mut self, answer: FromOutside) {
        if self.has_synced && self.news.is_some() {
            return self.send_from_outside(&answer, false);
        }
        self.wakes();
        self.put_back(answer.thread, &answer.text);
        self.outside.waits(answer);
    }

    pub(super) fn send_answered_early(&mut self) {
        for answer in self.outside.waited() {
            let of = Of::Thread(answer.thread);
            match self.board.drafts().typed(&of, &answer.text) {
                None => self.reply(answer.id, Ok(Value::Null)),
                Some(_) => self.send_from_outside(&answer, true),
            }
        }
    }

    fn send_from_outside(&mut self, answer: &FromOutside, is_in_the_composer: bool) {
        let (thread, text) = (answer.thread, &answer.text);
        let sent = self
            .outside
            .sends(&mut self.board, answer, is_in_the_composer);
        match sent {
            Ok(()) if is_in_the_composer => {
                self.tell_each(crate::drafts::taken(&self.board, &Of::Thread(thread), text));
            }
            Ok(()) => {}
            Err(why) => {
                if !is_in_the_composer {
                    self.put_back(thread, text);
                }
                if let Some(id) = answer.id {
                    self.reply(Some(id), Err(why.into()));
                }
                self.toast_words(ToastKind::Failed, ToastWords::of(why));
            }
        }
    }

    pub(super) fn page_said(&mut self, said: Value) {
        let thread = self.page.thread();
        let wants = self.page.heard(said, &mut self.board);
        if let Some((thread, wants)) = thread.zip(wants) {
            self.wants(thread, wants, None);
        }
    }

    pub(super) fn panels_page_said(&mut self, thing: ShownId, said: Value) {
        let Some(large) = self.large.as_mut().filter(|large| large.is(&thing)) else {
            return;
        };
        if let Some(wants) = large.page.heard(said, &mut self.board) {
            let thread = large.its.thread;
            self.wants(thread, wants, Some(thing));
        }
    }

    fn wants(&mut self, thread: ThreadId, wants: Wants, of: Option<ShownId>) {
        match wants {
            Wants::Unsent(changed) => self.unsent_changed(changed),
            Wants::Answers { typed, .. } => self.tell_each(crate::drafts::taken(
                &self.board,
                &Of::Thread(thread),
                &typed,
            )),
            Wants::Thread(thread) => self.go(thread),
            Wants::ThreadThing {
                thread,
                at,
                title,
                kind,
                ..
            } => {
                let at = ShownItemRef {
                    seq: at.seq,
                    index: at.index,
                };
                self.tell(json!({
                    "heard": "open_panel",
                    "thread": thread,
                    "thing": ShownId::Block(at),
                    "title": title,
                    "about": kind.word(),
                }));
            }
            Wants::Link(url) | Wants::LinkOutside(url) => {
                self.open_link(&url);
                self.sees(thread, &Key::Page(url));
            }
            Wants::Panel(Opens::Attachment, detail, _) => self.opens_shown(thread, &detail),
            Wants::Panel(Opens::Changes, detail, _) => {
                let asked = (!detail.is_empty()).then(|| json!({CHANGE: detail}));
                self.opens_panel(thread, CHANGE, None, asked.as_ref());
            }
            Wants::Panel(Opens::File, detail, _) => {
                if let Some(link) = self.board.link.clone() {
                    let path = detail;
                    self.opens_file(&link, Linked { thread, path });
                }
            }
            Wants::Panel(Opens::Resource, detail, _) => {
                if let Some((link, at)) = self.board.link.clone().zip(BlockRef::read(&detail)) {
                    self.opens_resource(&link, thread, at);
                }
            }
            Wants::Panel(Opens::Artifact, detail, _) => {
                if let Ok(id) = detail.parse::<meh_proto::id::ArtifactId>() {
                    let (name, icon) = self
                        .board
                        .index
                        .artifacts
                        .get(&id)
                        .map(|s| {
                            (
                                s.name.clone(),
                                s.icon.clone().unwrap_or_else(|| "layout-grid".to_owned()),
                            )
                        })
                        .unwrap_or_else(|| ("Artifact".to_owned(), "layout-grid".to_owned()));
                    self.tell(json!({
                        "heard": "open_panel",
                        "thread": thread,
                        "artifact": id,
                        "name": name,
                        "icon": icon,
                    }));
                }
            }
            Wants::Gallery { items, at, .. } => self.opens_gallery(thread, items, at),
            Wants::Screen(ScreenRef { by, id }, _) => {
                self.tell(json!({
                    "heard": "open_panel",
                    "thread": thread,
                    "panel": "screen",
                    "at": {"by": by, "id": id},
                }));
            }
            Wants::Panel(..) => self.toast_cant(ON_YOUR_COMPUTER),
            Wants::SignIn => {
                let index = &self.board.index;
                if let Some(listed) = index.threads.get(&thread) {
                    let (profile, device) = (listed.summary.profile, listed.worker);
                    self.asks_to_sign_in(profile, Some(device), index.thread_habitat(thread));
                }
            }
            Wants::TurnOn => {
                self.toast_cant(
                    "Extensions are managed on your computer. Open Settings, then Extensions.",
                );
            }
            Wants::ChangeLimit => {
                self.toast_cant(
                    "Devices are managed on your computer. Open Settings, then Devices.",
                );
            }
            Wants::Copy(text) => self.tell(json!({"heard": "copy", "text": text})),
            Wants::ReplyTo(reply_to, snapshot) => {
                let of_draft = Of::Thread(thread);
                match meh_client::artifact_compose::check_explicit_reply(
                    self.board.drafts(),
                    &of_draft,
                    &reply_to,
                ) {
                    meh_client::artifact_compose::ExplicitReplyCheck::Blocked(reason) => {
                        self.toast_cant(reason);
                    }
                    meh_client::artifact_compose::ExplicitReplyCheck::FocusOnly => {
                        self.tell(crate::drafts::artifact_origin(
                            &self.board,
                            &of_draft,
                            of.is_some(),
                        ));
                    }
                    meh_client::artifact_compose::ExplicitReplyCheck::Allow => {
                        self.board
                            .set_reply_to_with_snapshot(&of_draft, Some(reply_to), snapshot);
                        self.tell(crate::drafts::reply_to_from(
                            &self.board,
                            &of_draft,
                            of.is_some(),
                        ));
                    }
                }
            }
            Wants::GalleryAt(_) => {}
            Wants::CopyBlock(block) => self.copy_block(of, block),
            Wants::SaveBlock(block) => self.save_block(of, block),
            Wants::CopyFile(path) => self.copy_file(of, path),
            Wants::SaveFile(path) => {
                if let Err(why) = self.saves(Linked { thread, path }) {
                    self.toast_cant(&why);
                }
            }
            Wants::Queues => {}
            Wants::Refresh => self.refresh(Some(RefreshedBy::ConversationPage)),
            Wants::Place(_) => self.you.scrolls(Instant::now()),
            Wants::Pressed | Wants::Key { .. } => self.you.uses(),
            Wants::DiscussAutomationFinding(run) => {
                let quote = self
                    .board
                    .index
                    .automation_findings
                    .get(&run)
                    .map(meh_client::automations::discuss_quote);
                if let Some(quote) = quote {
                    let of = Of::Thread(thread);
                    let existing = self.board.drafts().text(&of).to_owned();
                    let next = if existing.trim().is_empty() {
                        quote
                    } else {
                        format!("{existing}\n\n{quote}")
                    };
                    self.board.types(&of, &next);
                    self.tell_each(crate::drafts::replaced_focused(&self.board, &of, &next));
                }
            }
            Wants::DismissAutomationFinding(run) => {
                let _ = self.board.does(DismissAutomationFindings {
                    runs: vec![run],
                    automation: None,
                });
            }
            Wants::PauseAutomation(_) | Wants::EditAutomation(_) => {
                self.toast_cant(ON_YOUR_COMPUTER);
            }
            Wants::ConnectAwaited(owner, AwaitedSignInKind::SignIn) => {
                if !self.manages() {
                    return self.toast_cant(DOESNT_MANAGE);
                }
                let page = self.sign_ins.opens_its_page(&mut self.board, owner);
                self.tell_each(page);
                self.dirty = true;
                self.page.shows(&self.board);
            }
            Wants::ConnectAwaited(owner, AwaitedSignInKind::Key) => {
                self.open_connect_key(thread, owner);
            }
            Wants::CancelAwaited(owner) => {
                let closed = self.sign_ins.stop_connector(&mut self.board, owner);
                self.tell_each(closed);
                self.dirty = true;
                self.page.shows(&self.board);
            }
            Wants::ReviewPermission(permission) => {
                self.open_permission_review(thread, permission);
            }
            Wants::Released(_) | Wants::Closable | Wants::System { .. } | Wants::Entered => {}
        }
    }

    fn unsent_changed(&mut self, changed: Changed) {
        match changed {
            Changed::Stays => {}
            Changed::NeverStarted(target) => {
                self.page.close();
                self.start_over(target);
            }
            Changed::GoesBack(unsent) => {
                self.page.close();
                self.takes_back(unsent);
            }
        }
        self.flush();
    }

    pub(super) fn jump_to_reply(&mut self, thread: ThreadId) {
        let Some(reply) = self.board.drafts().reply_to(&Of::Thread(thread)).cloned() else {
            return;
        };
        match meh_client::replies::destination(&reply) {
            meh_client::replies::ReplyDestination::Message { seq, words } => {
                self.page.find(thread, seq, words);
            }
            meh_client::replies::ReplyDestination::Block { at, .. } => {
                self.opens_shown(thread, &format!("{}/{}", at.seq, at.index));
            }
            meh_client::replies::ReplyDestination::File { path, .. } => {
                if let Some(link) = self.board.link.clone() {
                    self.opens_file(&link, Linked { thread, path });
                }
            }
            meh_client::replies::ReplyDestination::Artifact { id, .. } => {
                self.open_artifact(Some(thread), id);
            }
            meh_client::replies::ReplyDestination::None => {}
        }
    }

    fn move_by_one(&mut self, thread: ThreadId, direction: sidebar::Direction) {
        let moved = self.board.move_by_one(&self.showing(), thread, direction);
        if let Some(moved) = moved {
            self.board.reorder_thread(thread, moved.before);
        }
    }

    pub(super) fn does(&mut self, thread: ThreadId, does: Does) {
        let told: ToThread = match does {
            Does::Read => {
                self.board.read(thread);
                return;
            }
            Does::Drop { group, before } => {
                if let Some(group) = sidebar::Group::from_id(&group) {
                    let showing = self.showing();
                    self.board.drop_row(&showing, thread, group, before);
                }
                return;
            }
            Does::MoveUp => {
                self.move_by_one(thread, sidebar::Direction::Up);
                return;
            }
            Does::MoveDown => {
                self.move_by_one(thread, sidebar::Direction::Down);
                return;
            }
            Does::Unread => {
                self.you.leaves_unread(thread);
                MarkUnread { thread }.into()
            }
            Does::Archive => {
                self.leave(thread);
                ArchiveThread { thread }.into()
            }
            Does::Restore => RestoreThread { thread }.into(),
            Does::Detach => DetachThread { thread, was: None }.into(),
            Does::Stop => StopThread { thread }.into(),
            Does::Pin { pinned } => PinThread { thread, pinned }.into(),
            Does::Rename { title } => RenameThread {
                thread,
                title,
                was: None,
            }
            .into(),
        };
        self.board.tell(told);
    }

    pub(super) fn picks_in(&mut self, thread: ThreadId, pick: Pick) {
        match (self.board.space_start(thread), pick) {
            (Some((space, _)), Pick::Profile { profile }) => {
                let change = |start: &mut Start| start.pick_profile(profile);
                self.board.change_space_start(space, change);
            }
            (Some((space, _)), Pick::Model { profile, choice }) => {
                self.board.change_space_start(space, |start| {
                    start.pick_profile(profile);
                    start.pick_model(choice);
                });
            }
            (None, Pick::Model { choice, .. }) => self.board.tell(ChooseModel {
                thread,
                choice,
                was: None,
            }),
            _ => {}
        }
        self.dirty = true;
    }

    pub(super) fn leaves_a_hidden_space(&mut self) {
        let index = &self.board.index;
        let open = self.page.thread().and_then(|open| index.threads.get(&open));
        let is_hidden_space =
            open.is_some_and(|open| !meh_client::spaces::is_shown(index, open.target));
        let is_hidden_run = open.is_some_and(|open| {
            open.automation.is_some_and(|a| {
                !a.promoted && !meh_client::automations::is_shown_for_owner(index, a.owner)
            })
        });
        if !is_hidden_space && !is_hidden_run {
            return;
        }
        self.page.close();
        self.panel.overview.leaves();
        self.tell(json!({"heard": "left", "project": null}));
    }

    fn leave(&self, away: ThreadId) {
        let index = &self.board.index;
        let goes_too =
            |open: &ThreadId| *open == away || archived_along(&index.threads, away).contains(open);
        if let Some(open) = self.page.thread().filter(goes_too) {
            let project = sidebar::target_left(index, open, away).and_then(id_across_versions);
            self.tell(json!({"heard": "left", "project": project}));
        }
    }

    fn start_over(&self, target: ThreadTarget) {
        let project = id_across_versions(target);
        self.tell(json!({"heard": "start_over", "project": project}));
    }

    fn takes_back(&mut self, message: MessageId) {
        if let Some(back) = self.board.takes_back(message) {
            self.fills_in(back);
        }
    }

    pub(super) fn fills_in(&mut self, its: FilledIn) {
        self.board.clear_prompt_source(&Of::New);
        self.starting.again(its.target, its.start);
        self.dirty = true;
        self.tell(crate::drafts::back(&Of::New, &its.text));
        self.tell(crate::drafts::attached(&self.board, &Of::New));
        self.start_over(its.target);
    }

    fn can_write_to(&self, thread: ThreadId) -> Result<(), String> {
        if !self.can_operate() {
            return Err("This device can't start or answer threads.".to_owned());
        }
        why_cant_write_to(&self.board.index, thread).map_or(Ok(()), Err)
    }

    fn can_start_space(&self, thread: ThreadId) -> Result<(), String> {
        let start = self.board.space_start(thread);
        let Some((space, start)) = start.filter(|(_, start)| start.profile.is_none()) else {
            return Ok(());
        };
        let why = compose::space::notice(&self.board.index, space, &start, now_ms());
        Err(why.unwrap_or_else(|| "Add a profile on your computer first".to_owned()))
    }

    pub(super) fn send_note(&mut self, id: Option<u64>, thread: ThreadId, text: &str) {
        let (text, glass) = (text.trim(), self.screens.glass());
        let (which, things) = (glass.which().cloned(), glass.things());
        drop(glass);
        let has_all = !text.is_empty() && !things.is_empty();
        let Some(which) = which.filter(|which| which.0 == thread && has_all) else {
            return self.reply(id, Ok(Value::Null));
        };
        if let Err(why) = self.can_write_to(thread) {
            return self.reply(id, Err(why));
        }
        self.board.types(&Of::note(thread), text);
        let written = self.board.drafts().noted(thread, &things, text);
        if self.page.write(&mut self.board, thread, written).is_none() {
            return self.reply(id, Err("That thread isn't there any more".into()));
        }
        self.screens.glass().was_sent(&which);
        self.tell(json!({"heard": "glass"}));
        self.flush();
        self.reply(id, Ok(Value::Null));
    }

    pub(super) fn say(&mut self, id: Option<u64>, thread: ThreadId, text: &str, files: &[FileId]) {
        let text = text.trim();
        if text.is_empty() && files.is_empty() {
            return self.reply(id, Ok(Value::Null));
        }
        if let Err(why) = self.can_write_to(thread) {
            return self.reply(id, Err(why));
        }
        if let Err(why) = self.can_start_space(thread) {
            return self.reply(id, Err(why));
        }
        let listed = self.board.index.threads.get(&thread);
        let asks = listed.is_some_and(|listed| listed.summary.question.is_some());
        let of = Of::Thread(thread);
        let is_command =
            goal::is_command(text) || self.offers.names_a_command(&Whose::Thread { thread }, text);
        if files.is_empty() && self.board.drafts().reply_to(&of).is_none() && asks && !is_command {
            let replied = self.page.reply(&self.board, text);
            self.you.is_written_in(thread);
            return self.reply(id, replied.map(|()| Value::Null));
        }
        self.you.is_written_in(thread);
        let written = match self.board.drafts().written(&of, text, files) {
            Ok(written) => written,
            Err(why) => return self.reply(id, Err(why)),
        };
        if self.page.write(&mut self.board, thread, written).is_none() {
            return self.reply(id, Err("That thread isn't there any more".into()));
        }
        self.tell_each(crate::drafts::taken(&self.board, &of, text));
        self.flush();
        self.reply(id, Ok(Value::Null));
    }

    pub(super) fn start(
        &mut self,
        id: Option<u64>,
        project: ProjectId,
        text: &str,
        files: &[FileId],
    ) {
        if !self.can_operate() {
            return self.reply(
                id,
                Err("This device can't start or answer threads.".to_owned()),
            );
        }
        if self.board.drafts().needs_project() {
            return self.reply(id, Err("Choose a project first.".into()));
        }
        let text = text.trim();
        if text.is_empty() && files.is_empty() {
            return self.reply(id, Err("Say what it should do first".into()));
        }
        let index = &self.board.index;
        let target = index.state.resolve_target(project);
        let start = self.starting.in_target(index, target);
        let Some((profile, choice)) = start.profile.zip(start.choice(index, target)) else {
            let why = "No profile can start threads in this project. Add one under Profiles";
            return self.reply(id, Err(why.into()));
        };
        let on = start.on.unwrap_or(Where::Anywhere);
        let wanted = (target, HabitatRequirement::DEFAULT);
        let signs_in_on = compose::signs_in_on(index, wanted, profile, &choice.model, &on);
        let signs_in_on = match signs_in_on {
            Ok(signs_in_on) => signs_in_on,
            Err(why) => return self.reply(id, Err(why)),
        };
        let habitat = signs_in_on.map(|device| index.state.effective_habitat(target, device));
        let written = match self.board.drafts().written(&Of::New, text, files) {
            Ok(written) => written,
            Err(why) => return self.reply(id, Err(why)),
        };
        let artifact = self.board.drafts().artifact_origin(&Of::New).cloned();
        if artifact.is_some() && !files.is_empty() {
            return self.reply(
                id,
                Err("Artifact messages can't include attachments.".into()),
            );
        }
        let prompt_source = (!target.is_chat())
            .then(|| self.board.drafts().prompt_source(&Of::New).cloned())
            .flatten();
        let start = StartThread {
            id: ThreadId::made_at(now_ms()),
            on,
            target,
            profile,
            choice,
            content: vec![],
            parent: None,
            sender: None,
            artifact,
            title: None,
            notes: ExtensionMetadata::new(),
            message: None,
            may_wait: false,
            habitat: None,
            prompt_source,
        };
        let thread = start.id;
        self.starting = Starting::default();
        let started = self.page.start(&mut self.board, start, written);
        if started.is_some() {
            self.tell_each(crate::drafts::taken(&self.board, &Of::New, text));
            self.flush();
        }
        self.reply(id, Ok(json!(thread)));
        if signs_in_on.is_some() {
            self.asks_to_sign_in(profile, signs_in_on, habitat);
        }
    }
}
