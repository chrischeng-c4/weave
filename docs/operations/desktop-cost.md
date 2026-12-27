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
| elements | `Runtime::flush`, after a frame, minus the view function of the same call and the median of `weave-desktop`: Surface makes its tree and its bindings from the view and drops the old ones and the old layout. |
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
  stay below a limit. The limits have room on purpose: 1,100 for 986, 3,100 for
  2,842, and 3 for the 2 of `Application::wake`. So one new allocation passes.
- An app at rest gets no wake: with no timer, with a timer that is far away and
  after a `load` that ended.

No check depends on how fast the machine is. The check of the rest waits for 2
seconds and expects that nothing comes; a slow machine cannot make it fail. A
wake of the real timer thread that comes less often than that is not seen.

## Results

Measured on 2026-12-27 at the commit that added the benchmark, with Surface
`19224ac` and Rust 1.99.1, on an Apple M1 Max (10 cores, 64 GB). Other work ran
on the machine: the load average was between 22 and 30 on the 10 cores. The window is
1440 by 900 and the grid 150 by 46.

The tables are the second of three runs, which had the lowest medians. In the
other two, the medians of the parts over 10 µs were up to about 15% higher, and
those of about 1 µs up to about twice as high. Some 99th percentiles were
several times larger. The clock reads cost less than the step of the clock. The
allocations were the same in all runs.

In the tables, `spread 27` means 27 tabs shared between the workspaces (4 show)
and `one 100` means 100 tabs that are all in the row of one workspace, which cuts off
those that do not fit.

### Time

Microseconds, median / 99th percentile of 1,000 samples. The last column but one
is a whole `Runtime::wake`: the four before it, measured again together.

| Tabs | Change | wake | view function | weave-desktop | elements | `Runtime::wake` | layout |
|---|---|---|---|---|---|---|---|
| spread 27 | nothing | 0.4 / 4.8 | 49 / 144 | 0.5 / 3.8 | 103 / 344 | 150 / 425 | 81 / 301 |
| spread 27 | hidden title | 0.5 / 6.0 | 49 / 98 | 0.5 / 3.1 | 105 / 230 | 152 / 372 | 83 / 157 |
| spread 27 | shown title | 0.5 / 3.0 | 49 / 76 | 0.5 / 1.8 | 104 / 170 | 151 / 223 | 251 / 367 |
| spread 27 | grid | 14 / 22 | 49 / 72 | 0.5 / 2.3 | 104 / 171 | 166 / 239 | 82 / 127 |
| spread 100 | nothing | 0.5 / 4.2 | 60 / 167 | 0.5 / 4.0 | 137 / 493 | 194 / 631 | 105 / 330 |
| spread 100 | hidden title | 0.5 / 3.2 | 58 / 83 | 0.5 / 2.0 | 132 / 196 | 189 / 281 | 103 / 166 |
| spread 100 | shown title | 0.5 / 4.2 | 59 / 82 | 0.5 / 2.6 | 134 / 211 | 191 / 304 | 274 / 395 |
| spread 100 | grid | 13 / 24 | 58 / 82 | 0.5 / 2.8 | 132 / 236 | 203 / 310 | 103 / 200 |
| one 27 | nothing | 0.5 / 3.7 | 72 / 129 | 0.6 / 2.7 | 187 / 305 | 256 / 413 | 135 / 240 |
| one 27 | hidden title | 0.6 / 4.6 | 71 / 113 | 0.5 / 2.6 | 186 / 287 | 253 / 378 | 297 / 429 |
| one 27 | shown title | 0.6 / 5.1 | 71 / 127 | 0.5 / 2.9 | 185 / 427 | 252 / 537 | 296 / 1032 |
| one 27 | grid | 14 / 46 | 71 / 112 | 0.6 / 3.3 | 183 / 445 | 266 / 474 | 134 / 241 |
| one 100 | nothing | 1.2 / 4.8 | 152 / 233 | 0.9 / 3.4 | 486 / 739 | 617 / 972 | 322 / 488 |
| one 100 | hidden title | 1.5 / 6.9 | 157 / 277 | 0.9 / 3.6 | 494 / 832 | 626 / 962 | 527 / 930 |
| one 100 | shown title | 1.4 / 9.3 | 160 / 502 | 0.9 / 5.7 | 497 / 1688 | 628 / 1593 | 533 / 1590 |
| one 100 | grid | 16 / 42 | 154 / 299 | 0.9 / 3.8 | 480 / 917 | 639 / 911 | 325 / 486 |

### Allocations

Allocations, and in parentheses the KiB that they ask for, of one change in a
release build. The test build gave the same numbers for the wakes that the test
counts.

| Tabs | Change | wake | view function | weave-desktop | elements | `Runtime::wake` | layout |
|---|---|---|---|---|---|---|---|
| spread 27 | nothing | 2 (0.1) | 418 (332) | 3 (0.7) | 367 (879) | 790 (1211) | 870 (334) |
| spread 27 | hidden title | 3 (0.1) | 418 (332) | 3 (0.7) | 367 (879) | 791 (1211) | 870 (334) |
| spread 27 | shown title | 3 (0.1) | 418 (332) | 3 (0.7) | 367 (879) | 791 (1211) | 1850 (805) |
| spread 27 | grid | 5 (431) | 418 (332) | 3 (0.7) | 367 (879) | 793 (1643) | 870 (334) |
| spread 100 | nothing | 2 (0.1) | 517 (507) | 3 (0.7) | 464 (971) | 986 (1478) | 1077 (418) |
| spread 100 | hidden title | 3 (0.1) | 517 (507) | 3 (0.7) | 464 (971) | 987 (1478) | 1077 (418) |
| spread 100 | shown title | 3 (0.1) | 517 (507) | 3 (0.7) | 464 (971) | 987 (1478) | 2063 (905) |
| spread 100 | grid | 5 (431) | 517 (507) | 3 (0.7) | 464 (971) | 989 (1909) | 1077 (418) |
| one 27 | nothing | 2 (0.1) | 642 (766) | 3 (0.7) | 600 (1622) | 1247 (2388) | 1332 (531) |
| one 27 | hidden title | 3 (0.1) | 642 (766) | 3 (0.7) | 600 (1622) | 1248 (2388) | 2141 (958) |
| one 27 | shown title | 3 (0.1) | 642 (766) | 3 (0.7) | 600 (1622) | 1248 (2388) | 2141 (958) |
| one 27 | grid | 5 (431) | 642 (766) | 3 (0.7) | 600 (1622) | 1250 (2819) | 1332 (531) |
| one 100 | nothing | 2 (0.1) | 1445 (2186) | 3 (0.7) | 1392 (3476) | 2842 (5662) | 2938 (1209) |
| one 100 | hidden title | 3 (0.1) | 1445 (2186) | 3 (0.7) | 1392 (3476) | 2843 (5662) | 3753 (1762) |
| one 100 | shown title | 3 (0.1) | 1445 (2186) | 3 (0.7) | 1392 (3476) | 2843 (5662) | 3753 (1762) |
| one 100 | grid | 5 (431) | 1445 (2186) | 3 (0.7) | 1392 (3476) | 2845 (6094) | 2938 (1209) |

A `View<Action>` is 1,520 bytes and a `surface::Node` is 1,024, so a build asks
for about 1 MiB and more. The 431 KiB of a new grid are the app's: it makes a
list of cells and then copies it into the `Arc` of the grid.

### What is made again

| Tabs | Change | elements made | of them unchanged | names, IDs, texts | of them unchanged |
|---|---|---|---|---|---|
| spread 100 | nothing | 249 | 249 | 252 | 252 |
| spread 100 | shown title | 249 | 247 | 252 | 249 |
| spread 100 | grid | 249 | 248 | 252 | 251 |
| one 100 | nothing | 759 | 759 | 762 | 762 |
| one 100 | shown title | 759 | 757 | 762 | 759 |

The count of unchanged elements compares the name, the ID, the text and the
letters of the grid, not the style.

## What the numbers say

**Is the view built again when nothing changed? Yes.** `Runtime::wake` of Surface
always flushes, and a flush always builds. A wake that writes no signal costs the
same as one that changes a title: with 100 spread tabs, 194 µs and 986
allocations, of which `Application::wake` is 0.5 µs and 2. All 249 elements are
made again as they were. The layout runs too (105 µs), but Surface keeps its
layout engine and only marks the changed nodes, so it is cheaper when no text
changed.

**How does the cost grow from 27 to 100 tabs?** Mostly with the tabs in the row,
also with those that the row cuts off. The other tabs add little: they only count
in the sidebar and the title bar.

| With 27 → 100 tabs, nothing changed | `Runtime::wake` | layout |
|---|---|---|
| spread (4 → 13 tabs in the row) | 150 → 194 µs (1.3 times) | 81 → 105 µs |
| one (27 → 100 tabs in the row) | 256 → 617 µs (2.4 times) | 135 → 322 µs |

One more tab in the row costs about 4.9 µs in the wake, 2.6 µs in the layout,
6 elements and 22 allocations. A new title of a tab that the row cuts off costs
the same layout as one that shows (297 and 296 µs with 27 tabs).

**The row holds more tabs than fit.** At this width, 5 tabs fit: 4 of 4 show with
27 spread tabs, 5 of 13 with 100 spread tabs, and 5 of 100 in `one 100`.

**Where the time of a build goes** (spread 100): the view function of the app
60 µs, `weave-desktop` 0.5 µs, the elements of Surface 137 µs.

**An app at rest is not woken:** not with no timer, not with a timer that is an
hour away, and not after a `load` that ended. The tests show it.

## Compared with Rusterm

[Rusterm measured its own window](https://github.com/chrischeng-c4/rusterm/issues/329#issuecomment-8056786382)
with 100 tabs, 10 in each of 10 workspaces, at 1440 by 900. The row "the tab in
view alone" has 2.4, 7.8 and 3.9 ms in a second for 11.8 wakes, so one wake is
about:

| Part | Rusterm | This app, spread 100, new grid |
|---|---|---|
| `wake` | 200 µs | 13 µs |
| build | 700 µs | 190 µs |
| layout | 300 µs | 103 µs |

The build and the layout here are 3 to 4 times smaller. These are the likely
reasons. None of them was measured one by one.

- The made-up app has fewer elements. It has no inspector, no system meters, no
  menus, no banners and no icons drawn from paths.
- Its letters are a fixed cell. Rusterm shapes real text in its layout.
- Its receiver only makes a grid. That of Rusterm reads the state of its tabs and
  the screen, so its `wake` does much more.
- Rusterm measured with a load of 111 to 139 on its machine, this page with 22 to
  30. Rusterm has the processor time of its thread as a mean over the wakes, this
  page has the median of the time on the clock.

The number of tabs in the row is not the reason: Rusterm's row has 10, this one
13. In both, the build is the largest of the three parts.

## What could change

For one wake of the made-up app with 100 tabs. "At most" assumes that the whole
part goes away. The rows are in the order of the `spread 100` column. Rusterm
counted 11.8 wakes in a second with its tab in view at work: there, 100 µs for
each wake is 0.12% of a core.

| Change | Where | At most, spread 100 | At most, one 100 | Worth it |
|---|---|---|---|---|
| No build and no layout after a wake that changed nothing | Surface, and `weave-desktop` must say that nothing changed | 300 µs | 940 µs | No, see below. |
| Keep the parts of a view whose signals did not change, their elements too | Surface and `weave-desktop`, and the app splits its state | 196 µs | 640 µs | Not now. A `View` cannot be cloned or kept, so Surface has to take a kept part first. The made-up app has one signal, as Rusterm has, so it would save nothing there as it is. |
| Lay out less after a change of text | Surface | 170 µs (274 → 105) | 210 µs (533 → 322) | A question for Surface. |
| Make the elements cheaper (smaller `View` and `Node`, fewer allocations for each element) | Surface | 137 µs | 486 µs | The largest part of the build. A question for Surface, not for Weave. |
| Build only the tabs that fit in the row | The app | 60 µs (8 tabs cut off) | 710 µs (95 tabs cut off) | Only for a row with many more tabs than fit. |
| Make only the view function faster | The app | 60 µs | 152 µs | No change in Weave can do it. |
| Less work in `Application::wake` | `weave-desktop`, `weave-reactive` | 0.5 µs and 2 allocations | 1.2 µs and 2 allocations | No. |
| Fewer allocations in the scope of a view | `weave-desktop`, `weave-reactive` | 0.5 µs and 3 allocations | 0.9 µs and 3 allocations | No. |

**The wake that changed nothing.** It matters only as often as it comes. Rusterm
found [these cases](https://github.com/chrischeng-c4/rusterm/issues/329#issuecomment-8056786382):

- In a window that shows, the counts of running commands of other tabs give at
  most 2 such wakes in a second. Rusterm puts that at about 0.4% of a core. At
  the sizes of this page it is about 0.06%.
- In a window that is hidden, to leave out every build and layout would save
  about 0.2% of a core with 10 tabs at work, 0.6% with 50 and 1.5% with 50 and
  the tab in view. These wakes mostly do change something.

It is not worth a change in Surface for these numbers, and Rusterm came to the
same. An app that is woken much more often for nothing would change this.

**So nothing in `weave-desktop` or `weave-reactive` is worth a change for time.**
Their own part of a wake and a build is about 1 µs of 200. What is large is the
work of Surface for each element and the view function of the app.
