//! A parent's status follows its subtasks.
//!
//! - **Start:** when a push moves a subtask into work (`in_progress`,
//!   `feedback` or `review`) and its parent is `open`, the parent becomes
//!   `in_progress`.
//! - **Finish:** when a push closes a subtask (`done` or `dropped`) and with
//!   it the last open one of its parent, and at least one live subtask is
//!   `done`, a parent that is `open` or `in_progress` becomes `done`. Only
//!   dropped subtasks decide nothing: whether the parent is dropped too or
//!   still holds work of its own stays with the owner.
//!
//! The rules react to status changes of existing subtasks only: a subtask
//! created (or restored) by the push changes nothing, so an import or a
//! subtask added as already done leaves its parent as it is. And a status a
//! person chose stays: a parent that is `blocked`, waits on an answer
//! (`feedback`), sits in `review` or is already closed is left alone, a
//! reopened subtask does not reopen a closed parent, and a push that writes
//! the parent's status itself decides that status. Each rule climbs one
//! level; the server's own push that applies it runs the rules again, so a
//! grandparent follows its parent (and a recurring parent that gets closed
//! gets its next instance).
//!
//! Only the server applies these rules (after each stored push, as its own
//! push), so offline clients and every write path agree.

use std::collections::{BTreeMap, BTreeSet};

use crate::ids::Id;
use crate::model::{fields, TaskStatus};
use crate::op::{EntityKind, Op};
use crate::state::State;

/// The subtasks whose status a push writes, with their status before.
/// Capture it on the state before applying the push, then ask
/// [`RollupBefore::status_changes`] on the state after.
#[derive(Debug, Default)]
pub struct RollupBefore {
    /// Tasks whose `status` the push writes, with the status they had while
    /// live before the push (`None` for new or restored tasks).
    written: BTreeMap<Id, Option<TaskStatus>>,
}

impl RollupBefore {
    /// Captures every task whose `status` `ops` write.
    pub fn capture(state: &State, ops: &[Op]) -> Self {
        let written = ops
            .iter()
            .filter(|op| op.entity == EntityKind::Task && op.field == fields::task::STATUS)
            .map(|op| op.entity_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|id| {
                let status = state
                    .live_entity(EntityKind::Task, id)
                    .map(|e| e.task_status());
                (id, status)
            })
            .collect();
        Self { written }
    }

    /// Status changes of parents the push calls for, as `(task, new status)`
    /// ordered by task ID; `state` is the state after the push.
    pub fn status_changes(&self, state: &State) -> Vec<(Id, TaskStatus)> {
        let mut out: BTreeMap<Id, TaskStatus> = BTreeMap::new();
        for (&id, &before) in &self.written {
            let Some(child) = state.live_entity(EntityKind::Task, id) else {
                continue;
            };
            let status = child.task_status();
            let Some(before) = before else {
                continue; // new or restored: no change of an existing subtask
            };
            if before == status {
                continue; // written, but not changed
            }
            let Some(parent_id) = child.parent_id() else {
                continue;
            };
            if self.written.contains_key(&parent_id) || out.contains_key(&parent_id) {
                continue; // the push decides the parent's status itself
            }
            let Some(parent) = state.live_entity(EntityKind::Task, parent_id) else {
                continue;
            };
            let parent_status = parent.task_status();
            if is_active(status) && parent_status == TaskStatus::Open {
                out.insert(parent_id, TaskStatus::InProgress);
            } else if status.is_closed()
                && matches!(parent_status, TaskStatus::Open | TaskStatus::InProgress)
                && all_closed_some_done(state, parent_id)
            {
                out.insert(parent_id, TaskStatus::Done);
            }
        }
        out.into_iter().collect()
    }
}

/// Work has started on a task: in progress, waiting on an answer or in review.
fn is_active(status: TaskStatus) -> bool {
    matches!(
        status,
        TaskStatus::InProgress | TaskStatus::Feedback | TaskStatus::Review
    )
}

/// Every live direct subtask is closed and at least one of them is done.
fn all_closed_some_done(state: &State, parent_id: Id) -> bool {
    let mut any_done = false;
    for id in state.children(parent_id) {
        let Some(child) = state.live_entity(EntityKind::Task, id) else {
            continue;
        };
        match child.task_status() {
            TaskStatus::Done => any_done = true,
            TaskStatus::Dropped => {}
            _ => return false,
        }
    }
    any_done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builder::{NewTask, OpBatch};
    use crate::hlc::{Clock, NodeId};

    const NOW: u64 = 1_760_000_000_000;

    struct World {
        clock: Clock,
        state: State,
    }

    impl World {
        fn new() -> Self {
            Self {
                clock: Clock::new(NodeId::new("t").unwrap()),
                state: State::default(),
            }
        }

        /// Applies the operations `build` adds and returns the status changes
        /// they call for (without applying those).
        fn push(&mut self, build: impl FnOnce(&mut OpBatch<'_>)) -> Vec<(Id, TaskStatus)> {
            let mut batch = OpBatch::new(&mut self.clock, NOW);
            build(&mut batch);
            let ops = batch.into_ops();
            let before = RollupBefore::capture(&self.state, &ops);
            for op in &ops {
                self.state.apply(op);
            }
            before.status_changes(&self.state)
        }

        /// Like `push`, and applies the changes as the server would (its own
        /// pushes run the rules again, so grandparents follow).
        fn push_and_follow(&mut self, build: impl FnOnce(&mut OpBatch<'_>)) {
            let mut changes = self.push(build);
            while !changes.is_empty() {
                changes = self.push(|b| {
                    for (id, status) in &changes {
                        b.set_status(*id, *status);
                    }
                });
            }
        }

        fn task(&mut self, title: &str, status: TaskStatus, parent: Option<Id>) -> Id {
            let mut id = None;
            self.push_and_follow(|b| {
                let new = match parent {
                    Some(p) => NewTask::subtask(title, p),
                    None => NewTask::new(title),
                };
                id = Some(b.create_task(NewTask { status, ..new }));
            });
            id.unwrap()
        }

        fn status(&self, id: Id) -> TaskStatus {
            self.state.task(id).unwrap().status
        }
    }

    #[test]
    fn starting_a_subtask_starts_an_open_parent() {
        for active in [
            TaskStatus::InProgress,
            TaskStatus::Feedback,
            TaskStatus::Review,
        ] {
            let mut w = World::new();
            let p = w.task("P", TaskStatus::Open, None);
            let a = w.task("A", TaskStatus::Open, Some(p));
            let changes = w.push(|b| {
                b.set_status(a, active);
            });
            assert_eq!(changes, vec![(p, TaskStatus::InProgress)], "{active:?}");
        }
    }

    #[test]
    fn new_subtasks_change_nothing() {
        // As an import writes a tree push by push: open, then a done leaf.
        let mut w = World::new();
        let p = w.task("P", TaskStatus::InProgress, None);
        let q = w.task("Q", TaskStatus::Open, Some(p));
        w.task("A", TaskStatus::Done, Some(q));
        assert_eq!(w.status(q), TaskStatus::Open);
        assert_eq!(w.status(p), TaskStatus::InProgress);
        let r = w.task("R", TaskStatus::Open, None);
        w.task("B", TaskStatus::InProgress, Some(r));
        assert_eq!(w.status(r), TaskStatus::Open);
    }

    #[test]
    fn a_held_or_closed_parent_is_not_started() {
        for status in [
            TaskStatus::InProgress,
            TaskStatus::Feedback,
            TaskStatus::Review,
            TaskStatus::Blocked,
            TaskStatus::Done,
            TaskStatus::Dropped,
        ] {
            let mut w = World::new();
            let p = w.task("P", status, None);
            let a = w.task("A", TaskStatus::Open, Some(p));
            let changes = w.push(|b| {
                b.set_status(a, TaskStatus::InProgress);
            });
            assert!(changes.is_empty(), "{status:?}");
        }
    }

    #[test]
    fn closing_the_last_subtask_completes_the_parent() {
        let mut w = World::new();
        let p = w.task("P", TaskStatus::InProgress, None);
        let a = w.task("A", TaskStatus::InProgress, Some(p));
        let b = w.task("B", TaskStatus::Open, Some(p));
        let c = w.task("C", TaskStatus::Open, Some(p));
        // Not the last one yet.
        assert!(w
            .push(|batch| {
                batch.set_status(a, TaskStatus::Done);
            })
            .is_empty());
        assert!(w
            .push(|batch| {
                batch.set_status(b, TaskStatus::Dropped);
            })
            .is_empty());
        // The last one, dropped: one done is enough.
        let changes = w.push(|batch| {
            batch.set_status(c, TaskStatus::Dropped);
        });
        assert_eq!(changes, vec![(p, TaskStatus::Done)]);
    }

    #[test]
    fn only_dropped_subtasks_decide_nothing() {
        let mut w = World::new();
        let p = w.task("P", TaskStatus::InProgress, None);
        let a = w.task("A", TaskStatus::Open, Some(p));
        let changes = w.push(|b| {
            b.set_status(a, TaskStatus::Dropped);
        });
        assert!(changes.is_empty());
    }

    #[test]
    fn a_parent_in_review_or_waiting_is_not_completed() {
        for status in [
            TaskStatus::Feedback,
            TaskStatus::Review,
            TaskStatus::Blocked,
        ] {
            let mut w = World::new();
            let p = w.task("P", status, None);
            let a = w.task("A", TaskStatus::InProgress, Some(p));
            let changes = w.push(|b| {
                b.set_status(a, TaskStatus::Done);
            });
            assert!(changes.is_empty(), "{status:?}");
        }
    }

    #[test]
    fn a_status_the_push_sets_on_the_parent_wins() {
        let mut w = World::new();
        let p = w.task("P", TaskStatus::Open, None);
        let a = w.task("A", TaskStatus::Open, Some(p));
        let changes = w.push(|b| {
            b.set_status(a, TaskStatus::InProgress);
            b.set_status(p, TaskStatus::Blocked);
        });
        assert!(changes.is_empty());
        // Closing parent and child together: no second write.
        let changes = w.push(|b| {
            b.set_status(a, TaskStatus::Done);
            b.set_status(p, TaskStatus::Done);
        });
        assert!(changes.is_empty());
    }

    #[test]
    fn a_rewritten_status_is_no_change() {
        let mut w = World::new();
        let p = w.task("P", TaskStatus::Open, None);
        let a = w.task("A", TaskStatus::InProgress, Some(p));
        w.push_and_follow(|b| {
            b.set_status(p, TaskStatus::Open);
        });
        let changes = w.push(|b| {
            b.set_status(a, TaskStatus::InProgress);
        });
        assert!(changes.is_empty());
    }

    #[test]
    fn grandparents_follow() {
        let mut w = World::new();
        let g = w.task("G", TaskStatus::Open, None);
        let p = w.task("P", TaskStatus::Open, Some(g));
        let a = w.task("A", TaskStatus::Open, Some(p));
        w.push_and_follow(|b| {
            b.set_status(a, TaskStatus::InProgress);
        });
        assert_eq!(w.status(p), TaskStatus::InProgress);
        assert_eq!(w.status(g), TaskStatus::InProgress);
        w.push_and_follow(|b| {
            b.set_status(a, TaskStatus::Done);
        });
        assert_eq!(w.status(p), TaskStatus::Done);
        assert_eq!(w.status(g), TaskStatus::Done);
    }

    #[test]
    fn reopening_a_subtask_leaves_a_closed_parent() {
        let mut w = World::new();
        let p = w.task("P", TaskStatus::Open, None);
        let a = w.task("A", TaskStatus::Open, Some(p));
        w.push_and_follow(|b| {
            b.set_status(a, TaskStatus::Done);
        });
        assert_eq!(w.status(p), TaskStatus::Done);
        let changes = w.push(|b| {
            b.set_status(a, TaskStatus::InProgress);
        });
        assert!(changes.is_empty());
    }
}
