//! A list of tasks that changes while the user works in it (ADR 0024).
//!
//! The tests click the buttons from a script, so the focus stays where it is.
//! `#report` shows what ran in the items since the last report.

use std::cell::RefCell;
use std::rc::Rc;

use weave::{
    For, ForProps, ReadSignal, Show, ShowProps, View, WriteSignal, island, on_cleanup, show,
    signal, view,
};

#[derive(Clone, PartialEq)]
struct Task {
    id: u32,
    title: String,
    status: String,
    open: bool,
    tags: Vec<String>,
}

fn task(id: u32) -> Task {
    Task {
        id,
        title: format!("task {id}"),
        status: "todo".to_owned(),
        open: false,
        tags: vec![format!("tag-{id}")],
    }
}

/// What ran in the items.
type Ran = Rc<RefCell<Vec<String>>>;

fn button(
    id: &'static str,
    set_tasks: WriteSignal<Vec<Task>>,
    change: impl Fn(&mut Vec<Task>) + 'static,
) -> View {
    view! {
        <button id=id type="button" on:click=move |_| set_tasks.update(|tasks| change(tasks))>
            {id}
        </button>
    }
}

fn row(
    item: ReadSignal<Task>,
    (tasks, set_tasks): (ReadSignal<Vec<Task>>, WriteSignal<Vec<Task>>),
    ran: &Ran,
) -> View {
    let id = item.with(|task| task.id);
    let (probe, gone, hit) = (Rc::clone(ran), Rc::clone(ran), Rc::clone(ran));
    on_cleanup(move || gone.borrow_mut().push(format!("gone:{id}")));
    view! {
        <li data-id=id.to_string()>
            <input value=move || item.with(|task| task.title.clone())/>
            // It reads the list itself, so one write reaches it and `<For>`.
            <span class="total" title=move || {
                probe.borrow_mut().push(format!("probe:{id}"));
                tasks.with(|_| "all")
            }>
                {move || item.with(|task| task.status.clone())}
            </span>
            <button class="hit" type="button" on:click=move |_| hit.borrow_mut().push(format!("hit:{id}"))>
                "Hit"
            </button>
            // It writes the list while it still reads its own item.
            <button class="finish" type="button" on:click=move |_| item.with(|task| {
                set_tasks.update(|tasks| {
                    for other in tasks.iter_mut().filter(|other| other.id == task.id) {
                        other.status = format!("finished {}", task.title);
                    }
                });
            })>
                "Finish"
            </button>
            <div class="notes" style="height: 40px; overflow: auto">
                <p style="height: 200px">"Notes"</p>
            </div>
            <ul class="tags">
                <For
                    each=move || item.with(|task| task.tags.clone())
                    key=|tag: &String| tag.clone()
                    children=|tag: ReadSignal<String>| view! { <li>{tag}</li> }
                />
            </ul>
        </li>
    }
}

#[cfg(target_arch = "wasm32")]
fn mark_hydrated(node: weave::DomElement) {
    let _ = node.set_attribute("data-hydrated", "true");
}

#[cfg(not(target_arch = "wasm32"))]
fn mark_hydrated(_node: weave::DomElement) {}

#[island]
pub fn Tasks() -> View {
    let (tasks, set_tasks) = signal((1..=5).map(task).collect::<Vec<_>>());
    let (visible, set_visible) = signal(true);
    let (log, set_log) = signal(String::new());
    let ran: Ran = Rc::default();
    let report = Rc::clone(&ran);
    let (fresh, set_fresh) = signal(false);
    let late = Rc::clone(&ran);
    // Built in the browser only, after a click.
    let late_list = show(
        move || fresh.get(),
        move || {
            let ran = Rc::clone(&late);
            view! {
                <ul id="late">
                    <For
                        each=move || tasks.get()
                        key=|task: &Task| task.id
                        children=move |item: ReadSignal<Task>| {
                            let id = item.with(|task| task.id);
                            let ran = Rc::clone(&ran);
                            view! {
                                <li title=move || {
                                    ran.borrow_mut().push(format!("late:{id}"));
                                    tasks.with(|_| "all")
                                }>{id}</li>
                            }
                        }
                    />
                </ul>
            }
        },
        (),
    );
    view! {
        <section id="tasks-root" on:mount=mark_hydrated>
            {button("status-2", set_tasks, |tasks| tasks[1].status = "done".to_owned())}
            {button("all", set_tasks, |tasks| for task in tasks { task.status.push('!'); })}
            {button("same", set_tasks, |_| {})}
            {button("rename-1", set_tasks, |tasks| {
                for task in tasks.iter_mut().filter(|task| task.id == 1) {
                    task.title = "renamed".to_owned();
                }
            })}
            {button("front", set_tasks, |tasks| tasks.rotate_right(1))}
            {button("reverse", set_tasks, |tasks| tasks.reverse())}
            {button("mixed", set_tasks, |tasks| {
                tasks.retain(|task| task.id != 3);
                tasks.reverse();
                tasks.insert(1, task(9));
                for task in tasks { task.status.push('?'); }
            })}
            {button("add", set_tasks, |tasks| tasks.push(task(6)))}
            {button("remove-2", set_tasks, |tasks| {
                tasks.retain(|task| task.id != 2);
                for task in tasks { task.status.push('!'); }
            })}
            {button("tag-1", set_tasks, |tasks| tasks[0].tags.insert(0, "new".to_owned()))}
            {button("open-2", set_tasks, |tasks| {
                for task in tasks.iter_mut().filter(|task| task.id == 2) {
                    task.open = !task.open;
                }
            })}
            {button("twins", set_tasks, |tasks| {
                *tasks = vec![task(1), Task { title: "twin".to_owned(), ..task(1) }];
            })}
            {button("thousand", set_tasks, |tasks| *tasks = (1..=1000).map(task).collect())}
            {button("twin-done", set_tasks, |tasks| tasks[1].status = "done".to_owned())}
            <button id="visible" type="button" on:click=move |_| set_visible.update(|on| *on = !*on)>
                "visible"
            </button>
            <button id="report" type="button" on:click=move |_| {
                let lines = std::mem::take(&mut *report.borrow_mut());
                set_log.set(lines.join(";"));
            }>
                "report"
            </button>
            <button id="fresh" type="button" on:click=move |_| set_fresh.set(true)>
                "fresh"
            </button>
            {late_list}
            <p id="ran">{log}</p>
            <ul id="tasks">
                <For
                    each=move || tasks.get()
                    key=|task: &Task| task.id
                    children=move |item: ReadSignal<Task>| row(item, (tasks, set_tasks), &ran)
                />
            </ul>
            // A `<For>` at the root of a `<Show>`, and a `<Show>` at the root of an item.
            <ul id="shown">
                <Show when=move || visible.get() fallback=()>
                    <For
                        each=move || tasks.get()
                        key=|task: &Task| task.id
                        children=|item: ReadSignal<Task>| view! {
                            <Show when=move || item.with(|task| task.open) fallback=()>
                                <li class="extra">"extra"</li>
                            </Show>
                            <li>{move || item.with(|task| task.title.clone())}</li>
                        }
                    />
                </Show>
            </ul>
        </section>
    }
}
