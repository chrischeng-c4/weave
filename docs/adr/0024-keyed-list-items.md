# ADR 0024: items of a list show new content and keep the focus

Status: accepted (2026-12-20)

## Context

`<For>` kept the DOM nodes of an item whose key stayed in the list, and dropped the new value. A task whose status changed still showed the old status. An app then built the whole list again, and lost the focus, the typed text and the scroll position. A reorder could also move the item with the focus, and a move in the DOM takes the focus away ([issue 119](https://github.com/chrischeng-c4/weave/issues/119)).

This ADR replaces the list part of decision 5 of [ADR 0012](0012-true-hydration-and-v04-reactivity.md).

## Decisions

### An item is a function of a signal

```rust
<For
    each=move || tasks.get()
    key=|task: &Task| task.id
    children=|task: ReadSignal<Task>| view! {
        <li>{move || task.with(|task| task.status.clone())}</li>
    }
/>
```

- `children` gets a `ReadSignal<T>`, and `T` must be `PartialEq`.
- A new value under the same key is written to the signal of that item, and only when it is not equal. The item is not built again, and its nodes stay.
- In the browser, the signal belongs to the scope of the item. On the server, it ends with the scope around the list, such as the island: the cleanups of the items run when they did before, after the HTML is written. A page has no such scope, so there the signal ends when the view of the item is built, and `<For>` leaves no signal behind. A server view must be `Send`, so it cannot hold the signal.
- The server HTML and its markers are the same as before.
- Items with the same key are matched in their order.
- The value is reactive only inside a closure or through `{task}`. `let title = task.get().title;` in the body of `children` reads the value once.

The signal of an item ends with the item, as each signal of a scope. A read after that panics. Code that runs later, such as after an `await` or in a timer, copies what it needs before it waits:

```rust
let title = task.with(|task| task.title.clone());
spawn_local(async move {
    send().await;
    notify(title); // not `task.with(…)`: the item can be gone
});
```

This breaks apps that use `<For>`, with a compile error. A second component beside `<For>` was not chosen: the one with the short name would keep the trap.

### `view!` and the type of the argument

The parser of `view!` takes the first `>` outside a group for the end of a tag, so `children=|task: ReadSignal<Task>|` did not parse. `view!` now puts parentheses around a generic type of a parameter of a closure that is the value of an attribute, before it parses. Other attribute values with a `>` still need braces or parentheses, as before.

### A write inside `with`

A signal is borrowed while a `with` of it runs. Code such as `task.with(|task| set_tasks.update(…))` writes the list, and the list writes the signal of the item. So effects wait until the outermost `with` or `with_untracked` ends, and then run, as after `batch`. This is a rule of `weave-reactive` for each signal, not only for lists.

- Memos do not wait: a read of a memo after a write gives the new value. Only a memo whose own value is borrowed waits.
- In the closure of `update` the signal is borrowed for a write, so effects and memos wait until it ends.
- A panic in the closure drops the effects that wait, as in `batch`.
- A direct write of the signal that the `with` reads still panics.
- The cost is one more access to a thread-local value for each read.

A second choice was that `<For>` alone waits. Other effects that write a signal that a `with` reads would still panic.

### The order of one update

1. The items that left the list are disposed: their effects stop, their cleanups run, their nodes leave.
2. The kept items get their new values. The effects that read them run after the whole list is done.
3. Nodes move, and new items are built at their places.

A write of an item to the list while the items are first built is applied after all of them are there. While an island hydrates, the list changes only when the hydration is done. When the hydration fails, the list builds no item more, and its DOM is built again.

The effect of `<For>` is created before the items, so it runs before the effects of the items when one write reaches both. A removed item then runs no effect again. A `memo` of a removed item can still run one more time, because memos run before effects.

### Which items move

- The reconciler keeps the largest set of items that are already in the right order, and moves only the others.
- When the focus is inside an item that stays, that item is in the set, even when the set is then smaller. So the focused node never moves.
- The focus is read from the root of the list (`activeElement` of the document or of the shadow root). The items are searched only when the focus is inside the parent of the list.
- Text from an input method stays in its composition, because the node with the focus does not move.
- The choice is a pure function of the old positions, with native tests against a search of all subsets.
- `Element.moveBefore` is not used: not every browser has it.
- An item that moves and does not have the focus can lose its scroll position and text that the user selected in it, and an `<iframe>` in it loads again.

### The nodes of an item

- Each item has a start and an end comment, also when the browser builds it.
- A `<Show>` or `<For>` inside an item changes its nodes later, so the nodes of an item, and of a branch of `<Show>`, are read from the DOM between its first and last node.
- A hidden branch of `<Show>` with children is kept in a `DocumentFragment`. A `<For>` in it keeps working while it is hidden. Before, a change of the list there removed all items.

### Writes to the DOM

The signal of an item changes when any field changes, so each binding of the item runs again. A binding that gives the same text or attribute writes nothing. For an expensive part, use `memo`.

A binding sets an attribute, not a property. An `<input value=…>` that the user edited keeps the typed text, and does not show a later value.

## Alternatives

- **Build the item again when its value changes.** No change to the API, but the item loses its focus and its typed text.
- **A second component for items with signals.** The first one would still drop new values.
- **`children` gets the value and a signal.** Two sources for one fact.

## Consequences

- `<For>` needs `T: PartialEq`, and `children` changes its argument type.
- A comparison of each kept item runs on each change of the list.
- `weave::render` in the browser ends the signal of an item as the server does.
- A write to the list while `<For>` updates it, from a cleanup of a removed item or from the first run of an effect of a new item, is still ignored, as before: a running effect is not queued again.
