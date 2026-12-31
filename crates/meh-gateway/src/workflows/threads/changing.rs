use super::{archiving, delivering, threads_changed, worker_reports};
use crate::{
    Core, Gateway, Keep, Result, View, While,
    base::work::Did,
    components::{
        notifications, permissions,
        threads::{self, Changed},
    },
    now_ms,
    shared::{
        access::Caller,
        api::{isnt_expired, may_go_on, tells, where_it_runs},
        thread_order,
    },
};
use meh_daemon_common::thread_validation::{ThreadValidationError, validate_goal};
use meh_link::{
    api::{
        ThreadCommand, agents,
        background_jobs::JobKind,
        gateway_rpc,
        thread_order::ReorderThread,
        thread_rpc,
        threads::{
            AsksAThread as _, CancelWait, ChooseModel, ClearGoal, DismissQuestion, DontResume,
            EditGoal, KeepNote, MarkUnread, PinThread, RenameThread, ResumeGoal, SuggestTitle,
            SuggestedTitle,
        },
    },
    placement,
    rpc::{RpcError, read},
};
use meh_proto::{
    excerpt,
    extension::may_note,
    id::{DeviceId, ThreadId},
    thread::Summary,
};
use std::time::Duration;

const CHANGES_WITHIN: Duration = Duration::from_secs(2 * 60);

pub async fn pin_thread(gateway: Gateway, caller: Caller, asked: PinThread) -> Result<()> {
    let is_a_space =
        gateway.with(|core| archiving::is_a_space(&core.view().index().threads, asked.thread));
    if asked.pinned && is_a_space {
        return Err(RpcError::from("a space is always at the top, so it can't be pinned").into());
    }
    let thread = asked.thread;
    let pinned = asked.pinned;
    let device = caller.device();
    changes(gateway.clone(), caller, thread, asked.command()).await?;
    if pinned {
        gateway.with(|core| {
            super::reparent::promote_automation_if_needed(core, device, thread, true)
        })?;
    }
    Ok(())
}

pub async fn reorder_thread(gateway: Gateway, caller: Caller, asked: ReorderThread) -> Result<()> {
    let thread = asked.thread;
    gateway.with(|core| {
        let view = core.view();
        let index = view.index();
        if index.section_of(thread).is_none() {
            where_it_runs(&view, thread)?;
        }
        let order = asked.order_after(index).map_err(RpcError::from)?;
        let is_new_pin = asked.is_pinned_by(index);
        let listed = index.threads.get(&thread);
        let pinned_on = listed.map(|its| its.worker).filter(|_| is_new_pin);
        let mut spaces = index.spaces.values();
        let space = spaces.find(|its| its.thread_id == thread);
        let title = listed.map(|its| &its.summary.title);
        let title = title.or(space.map(|its| &its.name));
        let title = title.cloned().unwrap_or_default();
        let turned = core.act(&caller, Keep::ForSure, |step| {
            thread_order::set_order(step, order)?;
            let turned = match is_new_pin {
                true => {
                    let to = ThreadCommand::Pin { pinned: true };
                    let at_ms = step.now_ms();
                    threads::changes(step, thread, Changed { to, at_ms })?
                }
                false => None,
            };
            threads_changed(step, turned.as_slice())?;
            let did = if is_new_pin { "pinned" } else { "reordered" };
            step.log(format!("{did} thread {thread} \"{title}\""));
            Ok(turned)
        })?;
        worker_reports::have_changed(core, turned.as_slice());
        if let Some(device) = pinned_on {
            changes_there(&mut core.view(), device);
        }
        super::reparent::promote_automation_if_needed(core, caller.device(), thread, true)
    })
}

pub async fn rename_thread(gateway: Gateway, caller: Caller, asked: RenameThread) -> Result<()> {
    if excerpt::given(&asked.title).is_none() {
        return Err(RpcError::from(ThreadValidationError::EmptyMessage).into());
    }
    gateway.with(|core| {
        let view = core.view();
        if archiving::is_a_space(&view.index().threads, asked.thread) {
            return Err(RpcError::from("rename the space instead").into());
        }
        let title = asked.title.trim();
        isnt_decided_since(&view, asked.thread, "renamed", |now| {
            let is_new = asked.was.as_ref().is_some_and(|was| *was != now.title);
            is_new && now.title != title
        })
    })?;
    changes(gateway, caller, asked.thread, asked.command()).await
}

pub async fn suggest_title(
    gateway: Gateway,
    caller: Caller,
    asked: SuggestTitle,
) -> Result<SuggestedTitle> {
    let device = gateway.with(|core| {
        let view = core.view();
        if archiving::is_a_space(&view.index().threads, asked.thread) {
            return Err(RpcError::from("rename the space instead").into());
        }
        may_go_on(&view, asked.thread)?;
        where_it_runs(&view, asked.thread)
    })?;
    let what = gateway_rpc::Thread::new(asked.thread, asked.command()).into();
    let told = tells(&gateway, &caller, device, what, CHANGES_WITHIN).await?;
    Ok(read::<thread_rpc::SuggestTitle>(told)?)
}

pub async fn choose_model(gateway: Gateway, caller: Caller, asked: ChooseModel) -> Result<()> {
    let ChooseModel {
        thread,
        choice,
        was,
    } = asked;
    let choice = gateway.with(|core| {
        let view = core.view();
        let index = view.index();
        let device = where_it_runs(&view, thread)?;
        let profile = index.threads[&thread].summary.profile;
        placement::takes_model(index, device, profile, &choice.model).map_err(RpcError::from)?;
        let choice = agents::resolved(index, device, profile, choice);
        isnt_decided_since(&view, thread, "given another model", |now| {
            let is_new = was.as_ref().is_some_and(|was| *was != now.choice);
            is_new && now.choice != choice
        })?;
        Result::Ok(choice)
    })?;
    changes(gateway, caller, thread, ThreadCommand::Choose { choice }).await
}

pub(super) fn isnt_decided_since(
    view: &View,
    thread: ThreadId,
    what: &str,
    is_new: impl FnOnce(&Summary) -> bool,
) -> Result<()> {
    let listed = view.index().threads.get(&thread);
    match listed.is_some_and(|listed| is_new(&listed.summary)) {
        true => Err(RpcError::from(format!("it was {what} since")).into()),
        false => Ok(()),
    }
}

pub async fn mark_unread(gateway: Gateway, caller: Caller, asked: MarkUnread) -> Result<()> {
    let thread = asked.thread;
    let is_done = gateway.with(|core| {
        let view = core.view();
        let device = where_it_runs(&view, thread)?;
        isnt_expired(&view, thread)?;
        let summary = &view.index().threads[&thread].summary;
        if summary.parent.is_some() {
            return Ok(true);
        }
        let is_archived = summary.archived.is_some();
        if !is_archived && !view.is_linked(device) {
            return Ok(false);
        }
        core.save(While::ItsTheGateway, Keep::Soon, |step| {
            threads::owes_no_read(step, thread)?;
            notifications::put_back(step, thread)
        })
    })?;
    match is_done {
        true => Ok(()),
        false => changes(gateway, caller, thread, asked.command()).await,
    }
}

pub async fn cancel_wait(gateway: Gateway, caller: Caller, asked: CancelWait) -> Result<()> {
    changes(gateway, caller, asked.thread, asked.command()).await
}

pub async fn edit_goal(gateway: Gateway, caller: Caller, asked: EditGoal) -> Result<()> {
    validate_goal(&asked.text).map_err(RpcError::from)?;
    changes(gateway, caller, asked.thread, asked.command()).await
}

pub async fn resume_goal(gateway: Gateway, caller: Caller, asked: ResumeGoal) -> Result<()> {
    changes(gateway, caller, asked.thread, asked.command()).await
}

pub async fn clear_goal(gateway: Gateway, caller: Caller, asked: ClearGoal) -> Result<()> {
    changes(gateway, caller, asked.thread, asked.command()).await
}

pub async fn dismiss_question(
    gateway: Gateway,
    caller: Caller,
    asked: DismissQuestion,
) -> Result<()> {
    changes(gateway, caller, asked.thread, asked.command()).await
}

pub async fn dont_resume(gateway: Gateway, caller: Caller, asked: DontResume) -> Result<()> {
    let (to, is_too_late) = gateway.with(|core| {
        let view = core.view();
        where_it_runs(&view, asked.thread)?;
        let summary = &view.index().threads[&asked.thread].summary;
        let to = asked.seen_in(summary).command();
        let is_too_late = to.is_too_late(summary);
        Result::Ok((to, is_too_late))
    })?;
    match is_too_late {
        true => Ok(()),
        false => changes(gateway, caller, asked.thread, to).await,
    }
}

pub async fn keep_note(gateway: Gateway, caller: Caller, asked: KeepNote) -> Result<()> {
    gateway.with(|core| {
        let view = core.view();
        where_it_runs(&view, asked.thread)?;
        let notes = &view.index().threads[&asked.thread].summary.notes;
        may_note(notes, &asked.by, &asked.note).map_err(RpcError::from)?;
        Result::Ok(())
    })?;
    let thread = asked.thread;
    changes(gateway, caller, thread, asked.command()).await
}

async fn changes(
    gateway: Gateway,
    caller: Caller,
    thread: ThreadId,
    to: ThreadCommand,
) -> Result<()> {
    let at_ms = now_ms();
    let changed = Changed { to, at_ms };
    let device = gateway.with(|core| {
        let device = where_it_runs(&core.view(), thread)?;
        if !matches!(
            changed.to,
            ThreadCommand::Rename { .. } | ThreadCommand::Pin { .. }
        ) {
            isnt_expired(&core.view(), thread)?;
        }
        if threads::waits_with(&core.view(), thread, &changed) {
            waits(core, thread, changed.clone())?;
        }
        Result::Ok(device)
    })?;
    let what = gateway_rpc::Thread::new(thread, changed.to.clone()).into();
    let told = tells(&gateway, &caller, device, what, CHANGES_WITHIN).await;
    gateway.with(|core| match told {
        Err(error) if error.is_off() => waits(core, thread, changed),
        told => {
            told?;
            did_change(core, thread, &changed)
        }
    })
}

pub(super) fn waits(core: &mut Core, thread: ThreadId, changed: Changed) -> Result<()> {
    let turned = core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        let is_unread = changed.to == ThreadCommand::Unread;
        let is_detached = changed.to == ThreadCommand::SetParent { parent: None };
        let turned = threads::changes(step, thread, changed)?;
        if is_unread && turned.is_some() {
            threads::owes_no_read(step, thread)?;
            notifications::is_marked_unread(step, turned.as_slice())?;
        } else {
            threads_changed(step, turned.as_slice())?;
        }
        if is_detached {
            permissions::set_subthread(step, thread, false)?;
        }
        Ok(turned)
    })?;
    worker_reports::have_changed(core, turned.as_slice());
    let device = where_it_runs(&core.view(), thread)?;
    changes_there(&mut core.view(), device);
    Ok(())
}

fn did_change(core: &mut Core, thread: ThreadId, changed: &Changed) -> Result<()> {
    if !threads::still_changes(&core.view(), thread, changed) {
        return Ok(());
    }
    core.save(While::ItsTheGateway, Keep::ForSure, |step| {
        threads::did_change(step, thread, changed)
    })?;
    delivering::delivers(&mut core.view(), thread);
    Ok(())
}

pub fn changes_there(view: &mut View, on: DeviceId) {
    if !threads::changes_on(view, on).is_empty() {
        threads::schedule_device_job_after_hello(view, JobKind::Changes, on, does_whats_changed);
    }
}

async fn does_whats_changed(gateway: Gateway, on: DeviceId) -> Did {
    let pending = gateway.with(|core| threads::changes_on(&core.view(), on));
    let order = |thread, changed: &Changed| {
        gateway.with(|core| {
            let view = core.view();
            if !threads::still_changes(&view, thread, changed) {
                return Ok(None);
            }
            if threads::is_too_late(&view, thread, changed) {
                did_change(core, thread, changed)?;
                return Ok(None);
            }
            let what = gateway_rpc::Thread::new(thread, changed.to.clone()).into();
            Ok(Some((what, CHANGES_WITHIN)))
        })
    };
    let did = |thread, changed: &Changed| gateway.with(|core| did_change(core, thread, changed));
    let told = threads::dispatch_each(&gateway, (None, on), pending, order, did).await;
    gateway.with(|core| archiving::archives_there(&mut core.view(), on));
    told
}
