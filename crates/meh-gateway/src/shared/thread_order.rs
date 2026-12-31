use crate::{
    Result, Step,
    base::{
        db::Stored,
        stored_values::{ValueKind, load_all, set},
    },
};
use meh_link::api::{News, OrderedSection, ThreadOrder};
use meh_proto::id::ThreadId;
use rusqlite::Connection;
use std::collections::BTreeMap;

fn row_id(section: OrderedSection) -> &'static str {
    match section {
        OrderedSection::Pinned => "pinned",
        OrderedSection::Spaces => "spaces",
    }
}

pub fn load(db: &Connection) -> Stored<ThreadOrder> {
    let mut stored: BTreeMap<String, Vec<ThreadId>> = load_all(db, ValueKind::ThreadOrder)?;
    let mut section = |section| stored.remove(row_id(section)).unwrap_or_default();
    Ok(ThreadOrder {
        pinned: section(OrderedSection::Pinned),
        spaces: section(OrderedSection::Spaces),
    })
}

fn current(step: &Step) -> ThreadOrder {
    let staged = step.staged::<ThreadOrder>();
    let order = staged.or(step.index().thread_order.as_ref());
    order.cloned().unwrap_or_default()
}

fn store(step: &Step, order: &ThreadOrder) -> Result<()> {
    let stored = load(step.tx())?;
    for section in OrderedSection::ALL {
        let threads = order.section(section);
        if threads != stored.section(section) {
            let threads = Some(&threads).filter(|threads| !threads.is_empty());
            set(step.tx(), ValueKind::ThreadOrder, &row_id(section), threads)?;
        }
    }
    Ok(())
}

pub fn set_order(step: &mut Step, order: ThreadOrder) -> Result<()> {
    if order == current(step) {
        return Ok(());
    }
    store(step, &order)?;
    step.stage(order.clone());
    step.show(News::ThreadOrder { order });
    Ok(())
}

pub fn update_section(
    step: &mut Step,
    thread: ThreadId,
    now_in: Option<OrderedSection>,
) -> Result<()> {
    let was_in = step.index().section_of(thread);
    let mut order = current(step);
    order.update_section(thread, now_in);
    if was_in != now_in {
        store(step, &order)?;
    }
    set_order(step, order)
}

pub fn forget_thread(step: &mut Step, thread: ThreadId) -> Result<()> {
    match step.index().has_space_with(thread) {
        true => Ok(()),
        false => remove(step, thread),
    }
}

pub fn remove(step: &mut Step, thread: ThreadId) -> Result<()> {
    let mut order = current(step);
    order.update_section(thread, None);
    store(step, &order)?;
    set_order(step, order)
}
