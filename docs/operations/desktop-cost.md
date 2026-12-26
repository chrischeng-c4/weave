# The cost of one change in a desktop app

A desktop app on `weave-desktop` builds its whole view again after a change
([ADR 0008](../adr/0008-desktop-bridge.md)). This page says how that cost is
measured, what the numbers are and what could be done about them
([issue 257](https://github.com/chrischeng-c4/weave/issues/257)).

## Questions

Two questions come first:

1. Is the view built again when nothing changed?
2. How does the cost grow from 27 to 100 tabs?

Then:

3. How long do `Application::wake`, the build of the view and the layout take,
   each alone?
4. How does the build divide into the view function of the app, the part of
   `weave-desktop` and the making of the elements by Surface?
5. How many elements and strings are made again although nothing about them
   changed?
6. How many allocations, and how many bytes, are one wake and one build?
7. Is an app at rest woken?

## The made-up app

`crates/weave-desktop/tests/desktop_cost/app.rs` has an app with the shape of
[Rusterm](https://github.com/chrischeng-c4/rusterm): a title bar, a sidebar
with 8 workspaces, the row of tabs of the workspace in view, a character grid
and a bar of shortcuts. The list of all tabs is closed. The state is one signal,
as in Rusterm. The grid is made when its screen changes and the view only
clones it.

The row of tabs shows only the tabs of the workspace in view. So the app has two
ways to place its tabs:

- **spread**: the tabs are shared between the 8 workspaces, as a user has them.
- **one**: the workspace in view has all tabs. It is the worst case, and it
  gives the cost of one tab that shows.

It is smaller than Rusterm: it has no inspector, no menus, no icons drawn from
paths and no banners.

## The changes

Each change is one value from a `Sender`, then one `Runtime::wake`:

| Change | What the receiver does |
|---|---|
| nothing | Gets the value and writes no signal. |
| hidden title | Writes the title of a tab that does not show. In **one**, it is the last tab, which the row cuts off. |
| shown title | Writes the title of the tab in view. |
| grid | Writes a new character grid. |

A change writes a new text each time, so that no write is the same as the one
before.

## The parts

| Part | How it is measured |
|---|---|
| wake | `Application::wake` of the `WeaveApp` itself, with no runtime: the queue, the receiver, the batch of `weave-reactive` and the title. |
| view function | The view function of the app alone, from inside `Application::view`. |
| weave-desktop | `Application::view` minus the view function: the scope of the view, the end of the old one and the lifetime. |
| elements | `Runtime::flush` minus `Application::view`: Surface makes its tree and its bindings from the view and drops the old ones. |
| layout | `Runtime::render_extended`: the layout and the list of what to paint. |

A real `Runtime::wake` is wake, view function, weave-desktop and elements
together. The benchmark also times it whole, to check that the sum is right.

Not measured: the shaping of real text (a letter is a fixed 8 by 16 cell), the
GPU, the accessibility tree of the system and the window of the host. So the
layout here is less than in a real window.

## Time

`cargo bench -p weave-desktop --bench desktop_cost` builds it for release and
runs it. No window opens.

- Each part of each case runs many times, one sample each. The table has the
  median and the 99th percentile.
- A warm up runs first and is not counted.
- The preparation of a sample (the value that is sent, the runtime in the state
  before the change) is outside the timed part.
- The results go to `std::hint::black_box`, so that the compiler keeps the work.
- The cost of the two clock reads is measured the same way and taken off.
- The samples of a case are not one block in time: the cases take turns in
  several rounds, so that a change of the load of the machine reaches all of
  them.

A busy machine makes the 99th percentile large. Read it as what the machine did,
not as what the code costs.

## Allocations

The benchmark and the test have a global allocator that counts each allocation
and reallocation of the thread, and the bytes that they ask for. It is the one
of the server benchmark ([render cost](render-cost.md)). No product code has it.
The numbers do not depend on the load. A test build and a release build differ,
so each table says which it is.

## The limits in CI

`crates/weave-desktop/tests/desktop_cost/main.rs` runs with the other tests:

- The allocations of a wake that changes nothing and of a build with 100 tabs
  stay below a limit.
- An app at rest gets no wake: with no timer, with a timer that is far away and
  after a `load` that ended.

No check depends on how fast the machine is. The check of the rest waits for a
fixed time and expects that nothing comes; a slow machine cannot make it fail.
