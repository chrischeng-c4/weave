//! Mount and switch conditional branches with their own scopes.

use super::build::build_before_with_nodes;
use super::hydration::{Cursor, HydrationMismatch};
use super::{BranchMount, Mount, Ns, SharedBranch, dispose_shared_branch, push_scoped_hooks};
use crate::control::{ShowBranch, ShowView};
use crate::view::View;
use std::cell::RefCell;
use std::rc::Rc;
use web_sys::{Document, Node};

enum ShowBranchState {
    Factory {
        build: Rc<dyn Fn() -> View>,
        mounted: Option<SharedBranch>,
    },
    Static {
        view: Option<View>,
        mounted: Option<SharedBranch>,
    },
}

impl ShowBranchState {
    fn from_branch(branch: ShowBranch) -> Self {
        match branch {
            ShowBranch::Factory(build) => Self::Factory {
                build: Rc::from(build),
                mounted: None,
            },
            ShowBranch::Static(view) => Self::Static {
                view: Some(*view),
                mounted: None,
            },
        }
    }
}

struct ShowState {
    document: Document,
    ns: Ns,
    end_marker: Node,
    then_branch: ShowBranchState,
    fallback_branch: ShowBranchState,
    active: Option<bool>,
}

pub(super) fn hydrate_show(
    show: ShowView,
    cursor: &mut Cursor,
    mount: &mut Mount,
    ns: Ns,
) -> Result<(), HydrationMismatch> {
    let (start_marker, end_marker) =
        cursor.take_region("weave:s", |data| data == "weave:s", "/weave:s")?;
    let initial_cond = weave_reactive::untrack(|| (show.when)());
    let mut then_branch = ShowBranchState::from_branch(show.then);
    let mut fallback_branch = ShowBranchState::from_branch(show.fallback);

    let active_slot = if initial_cond {
        &mut then_branch
    } else {
        &mut fallback_branch
    };

    let (branch, inner_hooks) = cursor.hydrate_branch(
        &start_marker,
        &end_marker,
        &mount.document,
        ns,
        || match active_slot {
            ShowBranchState::Factory { build, .. } => build(),
            ShowBranchState::Static { view, .. } => view.take().unwrap_or(View::Empty),
        },
    )?;
    let branch_rc = Rc::new(RefCell::new(Some(branch)));
    push_scoped_hooks(&mut mount.hooks, &branch_rc, inner_hooks);

    match active_slot {
        ShowBranchState::Factory { mounted, .. } | ShowBranchState::Static { mounted, .. } => {
            *mounted = Some(branch_rc);
        }
    }

    let state = Rc::new(RefCell::new(ShowState {
        document: mount.document.clone(),
        ns,
        end_marker,
        then_branch,
        fallback_branch,
        active: Some(initial_cond),
    }));

    register_show_lifecycle(state, show.when);
    Ok(())
}

pub(super) fn build_show_before(
    show: ShowView,
    parent: &Node,
    before: Option<&Node>,
    mount: &mut Mount,
    ns: Ns,
) {
    let start_marker: Node = mount.document.create_comment("weave:s").into();
    let end_marker: Node = mount.document.create_comment("/weave:s").into();
    let _ = parent.insert_before(&start_marker, before);
    let _ = parent.insert_before(&end_marker, before);

    let initial_cond = weave_reactive::untrack(|| (show.when)());
    let mut then_branch = ShowBranchState::from_branch(show.then);
    let mut fallback_branch = ShowBranchState::from_branch(show.fallback);

    let active_slot = if initial_cond {
        &mut then_branch
    } else {
        &mut fallback_branch
    };

    let ((nodes, inner_listeners, inner_hooks), branch_scope) = weave_reactive::scope(|| {
        let initial_view = match active_slot {
            ShowBranchState::Factory { build, .. } => build(),
            ShowBranchState::Static { view, .. } => view.take().unwrap_or(View::Empty),
        };
        build_before_with_nodes(
            initial_view,
            parent,
            Some(&end_marker),
            mount.document.clone(),
            ns,
        )
    });

    let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
        branch_scope,
        inner_listeners,
        nodes,
    ))));
    push_scoped_hooks(&mut mount.hooks, &branch_rc, inner_hooks);

    match active_slot {
        ShowBranchState::Factory { mounted, .. } | ShowBranchState::Static { mounted, .. } => {
            *mounted = Some(branch_rc);
        }
    }

    let state = Rc::new(RefCell::new(ShowState {
        document: mount.document.clone(),
        ns,
        end_marker,
        then_branch,
        fallback_branch,
        active: Some(initial_cond),
    }));

    register_show_lifecycle(state, show.when);
}

fn register_show_lifecycle(state: Rc<RefCell<ShowState>>, when: Box<dyn Fn() -> bool>) {
    let cleanup_state = Rc::clone(&state);
    weave_reactive::on_cleanup(move || {
        let (then_mounted, fallback_mounted) = {
            let mut st = cleanup_state.borrow_mut();
            let then_m = match &mut st.then_branch {
                ShowBranchState::Factory { mounted, .. }
                | ShowBranchState::Static { mounted, .. } => mounted.take(),
            };
            let fall_m = match &mut st.fallback_branch {
                ShowBranchState::Factory { mounted, .. }
                | ShowBranchState::Static { mounted, .. } => mounted.take(),
            };
            (then_m, fall_m)
        };
        if let Some(branch) = then_mounted {
            dispose_shared_branch(&branch);
        }
        if let Some(branch) = fallback_mounted {
            dispose_shared_branch(&branch);
        }
    });

    weave_reactive::effect(move || {
        let next_cond = when();
        switch_show(&state, next_cond);
    });
}

enum NextShowAction {
    BuildFactory(Rc<dyn Fn() -> View>),
    BuildStatic(View),
    ReattachStatic(SharedBranch),
    Empty,
}

fn switch_show(state: &Rc<RefCell<ShowState>>, next_cond: bool) {
    let (to_dispose, action, document, ns, end_marker) = {
        let mut st = state.borrow_mut();
        if st.active == Some(next_cond) {
            return;
        }
        let prev_cond = st.active;
        st.active = Some(next_cond);

        let document = st.document.clone();
        let to_dispose = match prev_cond {
            Some(true) => match &mut st.then_branch {
                ShowBranchState::Factory { mounted, .. } => mounted.take(),
                ShowBranchState::Static { mounted, .. } => {
                    if let Some(branch) = mounted.as_ref()
                        && let Some(inner) = branch.borrow().as_ref()
                    {
                        inner.hide(&document);
                    }
                    None
                }
            },
            Some(false) => match &mut st.fallback_branch {
                ShowBranchState::Factory { mounted, .. } => mounted.take(),
                ShowBranchState::Static { mounted, .. } => {
                    if let Some(branch) = mounted.as_ref()
                        && let Some(inner) = branch.borrow().as_ref()
                    {
                        inner.hide(&document);
                    }
                    None
                }
            },
            None => None,
        };

        let target = if next_cond {
            &mut st.then_branch
        } else {
            &mut st.fallback_branch
        };
        let action = match target {
            ShowBranchState::Factory { build, .. } => {
                NextShowAction::BuildFactory(Rc::clone(build))
            }
            ShowBranchState::Static { view, mounted } => {
                if let Some(existing) = mounted.as_ref() {
                    NextShowAction::ReattachStatic(Rc::clone(existing))
                } else if let Some(view) = view.take() {
                    NextShowAction::BuildStatic(view)
                } else {
                    NextShowAction::Empty
                }
            }
        };

        (
            to_dispose,
            action,
            st.document.clone(),
            st.ns,
            st.end_marker.clone(),
        )
    };

    // Dispose old factory branch outside the `ShowState` borrow.
    if let Some(old_branch) = to_dispose {
        dispose_shared_branch(&old_branch);
    }

    let Some(parent) = end_marker.parent_node() else {
        return;
    };

    match action {
        NextShowAction::ReattachStatic(branch) => {
            if let Some(inner) = branch.borrow().as_ref() {
                for node in inner.live_nodes() {
                    let _ = parent.insert_before(&node, Some(&end_marker));
                }
            }
        }
        NextShowAction::BuildFactory(build) => {
            let ((nodes, listeners), branch_scope) = weave_reactive::scope(|| {
                let view = build();
                let (nodes, listeners, hooks) =
                    build_before_with_nodes(view, &parent, Some(&end_marker), document, ns);
                for hook in hooks {
                    hook();
                }
                (nodes, listeners)
            });
            let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
                branch_scope,
                listeners,
                nodes,
            ))));
            let mut st = state.borrow_mut();
            if st.active == Some(next_cond) {
                let target = if next_cond {
                    &mut st.then_branch
                } else {
                    &mut st.fallback_branch
                };
                if let ShowBranchState::Factory { mounted, .. } = target {
                    *mounted = Some(branch_rc);
                }
            } else {
                drop(st);
                dispose_shared_branch(&branch_rc);
            }
        }
        NextShowAction::BuildStatic(view) => {
            let ((nodes, listeners), branch_scope) = weave_reactive::scope(|| {
                let (nodes, listeners, hooks) =
                    build_before_with_nodes(view, &parent, Some(&end_marker), document, ns);
                for hook in hooks {
                    hook();
                }
                (nodes, listeners)
            });
            let branch_rc = Rc::new(RefCell::new(Some(BranchMount::new(
                branch_scope,
                listeners,
                nodes,
            ))));
            let mut st = state.borrow_mut();
            let state_document = st.document.clone();
            let active_matches = st.active == Some(next_cond);
            let target = if next_cond {
                &mut st.then_branch
            } else {
                &mut st.fallback_branch
            };
            if let ShowBranchState::Static { mounted, .. } = target {
                if !active_matches && let Some(inner) = branch_rc.borrow().as_ref() {
                    inner.hide(&state_document);
                }
                *mounted = Some(branch_rc);
            }
        }
        NextShowAction::Empty => {}
    }
}
