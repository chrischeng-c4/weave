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
work of Surface for each element and the view function of the app. These
conclusions still hold in the Surface v0.28.0 candidate comparison below.

## Surface v0.28.0 candidate (2026-12-31)

Comparison for [issue 275](https://github.com/chrischeng-c4/weave/issues/275), measured while `main` used Surface v0.27.0 (`3b271a62`). The trial commit only changed `Cargo.toml` and `Cargo.lock` to point at the v0.28.0 candidate.

This benchmark gives each letter a fixed 8 by 16 cell and does not shape real text. So it cannot show what the three text-layout changes in Surface v0.28.0 gain. It only checks that the rest did not become slower or allocate more.

- **Old Surface (v0.27.0):** `3b271a6250fc1c252cc6c4fa6819a23b3a518538` (Weave `306327c8`)
- **New Surface (v0.28.0 candidate):** `9152cd0078f22f2ce794d2af1cf9e0b98472170b` (Weave `306327c8` plus the trial `Cargo.toml` and `Cargo.lock` change)
- **Machine:** Apple M1 Max (10 cores, 64 GB), Rust 1.99.1 (`58cf8f9c3 2026-10-13`)
- **Window and grid:** 1440 by 900, 150 by 46 (release build, no window)
- **Runs:** 1 warm up per revision (not counted), then 5 alternating pairs (`old/new`, `new/old`, `old/new`, `new/old`, `old/new`). The two clock reads cost 0 ns in every run.
- **Load before each run:** 1-minute load was 6.52 to 14.47 across all 12 runs (6.59 to 14.47 across the 5 counted pairs), always under 20, so no run waited.

### Load during the runs

| Run | Revision | UTC time | Load average (1 / 5 / 15 min) |
|---|---|---|---|
| warmup-3b271a62 | `3b271a62` | 2026-12-31T02:53:19Z | 6.52 16.89 19.36 |
| warmup-9152cd00 | `9152cd00` | 2026-12-31T02:53:39Z | 8.01 16.60 19.20 |
| pair1-3b271a62 | `3b271a62` | 2026-12-31T02:53:59Z | 7.18 15.85 18.87 |
| pair1-9152cd00 | `9152cd00` | 2026-12-31T02:54:18Z | 7.81 15.58 18.72 |
| pair2-9152cd00 | `9152cd00` | 2026-12-31T02:54:42Z | 14.47 16.55 18.98 |
| pair2-3b271a62 | `3b271a62` | 2026-12-31T02:55:02Z | 11.65 15.77 18.65 |
| pair3-3b271a62 | `3b271a62` | 2026-12-31T02:55:22Z | 11.85 15.53 18.49 |
| pair3-9152cd00 | `9152cd00` | 2026-12-31T02:55:42Z | 9.98 14.88 18.19 |
| pair4-9152cd00 | `9152cd00` | 2026-12-31T02:56:03Z | 8.64 14.25 17.89 |
| pair4-3b271a62 | `3b271a62` | 2026-12-31T02:56:23Z | 7.98 13.75 17.62 |
| pair5-3b271a62 | `3b271a62` | 2026-12-31T02:56:46Z | 6.59 12.95 17.22 |
| pair5-9152cd00 | `9152cd00` | 2026-12-31T02:57:12Z | 11.43 13.49 17.28 |

### Time comparison

Each cell shows the median of the 5 run medians in microseconds: `old → new (diff%)`. A difference counts as real only when it is larger than the spread between the runs of one revision (for example, when the min–max ranges do not overlap). In all 16 cases and all 6 parts (96 entries), the ranges overlap and no difference exceeds the larger spread of one revision. By that rule, the result is **no difference seen** for every entry.

| Tabs | Change | wake | view function | weave-desktop | elements | `Runtime::wake` | layout |
|---|---|---|---|---|---|---|---|
| spread 27 | nothing | 0.3 → 0.3 (+0.0%) | 48.1 → 49.2 (+2.3%) | 0.5 → 0.5 (+0.0%) | 101.8 → 102.5 (+0.7%) | 148.8 → 150.7 (+1.3%) | 80.7 → 85.4 (+5.8%) |
| spread 27 | hidden title | 0.4 → 0.5 (+25.0%) | 47.8 → 49.2 (+2.9%) | 0.5 → 0.5 (+0.0%) | 101.6 → 104.4 (+2.8%) | 148.6 → 152.1 (+2.4%) | 80.6 → 86.7 (+7.6%) |
| spread 27 | shown title | 0.5 → 0.5 (+0.0%) | 48.1 → 50.5 (+5.0%) | 0.5 → 0.5 (+0.0%) | 100.7 → 106.3 (+5.6%) | 147.3 → 154.5 (+4.9%) | 249.3 → 260.3 (+4.4%) |
| spread 27 | grid | 13.0 → 13.3 (+2.3%) | 48.2 → 48.7 (+1.0%) | 0.5 → 0.5 (+0.0%) | 102.1 → 103.2 (+1.1%) | 162.0 → 164.0 (+1.2%) | 80.9 → 85.2 (+5.3%) |
| one 27 | nothing | 0.4 → 0.5 (+25.0%) | 70.3 → 72.4 (+3.0%) | 0.5 → 0.5 (+0.0%) | 176.3 → 181.7 (+3.1%) | 242.1 → 251.2 (+3.8%) | 130.1 → 139.1 (+6.9%) |
| one 27 | hidden title | 0.6 → 0.7 (+16.7%) | 72.2 → 73.0 (+1.1%) | 0.5 → 0.5 (+0.0%) | 181.8 → 189.3 (+4.1%) | 248.5 → 257.7 (+3.7%) | 295.8 → 305.3 (+3.2%) |
| one 27 | shown title | 0.6 → 0.7 (+16.7%) | 72.2 → 73.0 (+1.1%) | 0.6 → 0.5 (-16.7%) | 180.7 → 186.2 (+3.0%) | 246.5 → 256.2 (+3.9%) | 293.5 → 303.8 (+3.5%) |
| one 27 | grid | 13.2 → 14.1 (+6.8%) | 70.6 → 72.8 (+3.1%) | 0.5 → 0.6 (+20.0%) | 175.5 → 188.1 (+7.2%) | 256.6 → 271.9 (+6.0%) | 131.0 → 142.7 (+8.9%) |
| spread 100 | nothing | 0.3 → 0.4 (+33.3%) | 57.8 → 60.0 (+3.8%) | 0.5 → 0.5 (+0.0%) | 131.6 → 137.2 (+4.3%) | 188.5 → 195.5 (+3.7%) | 102.9 → 110.4 (+7.3%) |
| spread 100 | hidden title | 0.5 → 0.5 (+0.0%) | 57.8 → 59.2 (+2.4%) | 0.5 → 0.5 (+0.0%) | 131.6 → 135.2 (+2.7%) | 188.8 → 193.5 (+2.5%) | 103.5 → 109.9 (+6.2%) |
| spread 100 | shown title | 0.5 → 0.5 (+0.0%) | 59.7 → 60.2 (+0.8%) | 0.5 → 0.5 (+0.0%) | 136.0 → 139.1 (+2.3%) | 191.7 → 196.5 (+2.5%) | 279.3 → 285.5 (+2.2%) |
| spread 100 | grid | 13.7 → 13.6 (-0.7%) | 60.5 → 59.9 (-1.0%) | 0.5 → 0.5 (+0.0%) | 135.5 → 138.0 (+1.8%) | 207.2 → 210.6 (+1.6%) | 105.9 → 110.9 (+4.7%) |
| one 100 | nothing | 0.9 → 1.1 (+22.2%) | 153.6 → 157.6 (+2.6%) | 0.7 → 0.9 (+28.6%) | 463.9 → 490.6 (+5.8%) | 602.1 → 634.1 (+5.3%) | 318.0 → 346.4 (+8.9%) |
| one 100 | hidden title | 1.5 → 1.5 (+0.0%) | 160.1 → 162.3 (+1.4%) | 0.8 → 0.9 (+12.5%) | 485.4 → 502.9 (+3.6%) | 622.4 → 641.9 (+3.1%) | 526.6 → 552.2 (+4.9%) |
| one 100 | shown title | 1.0 → 1.4 (+40.0%) | 154.4 → 160.8 (+4.1%) | 0.7 → 0.9 (+28.6%) | 464.7 → 489.3 (+5.3%) | 603.2 → 629.2 (+4.3%) | 508.4 → 537.0 (+5.6%) |
| one 100 | grid | 14.8 → 15.3 (+3.4%) | 154.1 → 157.9 (+2.5%) | 0.7 → 0.8 (+14.3%) | 457.5 → 479.8 (+4.9%) | 610.5 → 638.3 (+4.6%) | 315.6 → 338.2 (+7.2%) |

**Drift note.** Both revisions drifted upward from pair 1 to pair 5 (for example, the sum of the 16 `Runtime::wake` medians on `3b271a62` rose from 4,628.7 to 5,115.6 µs). Across the 80 pair-cases (`16 × 5`), `9152cd00` was higher than `3b271a62` in 50/80 for `view function` (+2.3% median paired diff), 60/80 for `elements` (+2.7%), 61/80 for `Runtime::wake` (+2.7%), and 74/80 for `layout` (+4.7%). Even `view function`, which does not run Surface layout, showed a small shift. A quieter run would be needed to separate any small layout cost from machine drift.

<details>
<summary>Full min–max ranges for all 16 cases and 6 parts</summary>

| Tabs | Change | Part | Old `3b271a62` (µs) | New `9152cd00` (µs) | Diff | Overlap |
|---|---|---|---|---|---|---|
| spread 27 | nothing | wake | 0.3 (0.3–0.3) | 0.3 (0.3–0.5) | +0.0 (+0.0%) | yes |
| spread 27 | nothing | view function | 48.1 (47.8–50.2) | 49.2 (47.1–53.0) | +1.1 (+2.3%) | yes |
| spread 27 | nothing | weave-desktop | 0.5 (0.5–0.5) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 27 | nothing | elements | 101.8 (99.7–106.5) | 102.5 (100.4–113.1) | +0.7 (+0.7%) | yes |
| spread 27 | nothing | Runtime::wake | 148.8 (146.8–155.1) | 150.7 (147.0–162.5) | +1.9 (+1.3%) | yes |
| spread 27 | nothing | layout | 80.7 (80.4–83.8) | 85.4 (83.4–90.0) | +4.7 (+5.8%) | yes |
| spread 27 | hidden title | wake | 0.4 (0.4–0.5) | 0.5 (0.4–0.8) | +0.1 (+25.0%) | yes |
| spread 27 | hidden title | view function | 47.8 (47.5–49.8) | 49.2 (46.4–53.2) | +1.4 (+2.9%) | yes |
| spread 27 | hidden title | weave-desktop | 0.5 (0.5–0.5) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 27 | hidden title | elements | 101.6 (99.3–105.9) | 104.4 (99.9–113.4) | +2.8 (+2.8%) | yes |
| spread 27 | hidden title | Runtime::wake | 148.6 (145.9–154.6) | 152.1 (146.2–163.6) | +3.5 (+2.4%) | yes |
| spread 27 | hidden title | layout | 80.6 (79.8–83.8) | 86.7 (82.8–90.9) | +6.1 (+7.6%) | yes |
| spread 27 | shown title | wake | 0.5 (0.4–0.5) | 0.5 (0.4–0.8) | +0.0 (+0.0%) | yes |
| spread 27 | shown title | view function | 48.1 (47.0–51.4) | 50.5 (47.0–53.4) | +2.4 (+5.0%) | yes |
| spread 27 | shown title | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 27 | shown title | elements | 100.7 (100.3–109.2) | 106.3 (101.2–115.1) | +5.6 (+5.6%) | yes |
| spread 27 | shown title | Runtime::wake | 147.3 (146.8–156.9) | 154.5 (147.2–163.0) | +7.2 (+4.9%) | yes |
| spread 27 | shown title | layout | 249.3 (248.5–260.1) | 260.3 (248.4–267.7) | +11.0 (+4.4%) | yes |
| spread 27 | grid | wake | 13.0 (12.8–13.6) | 13.3 (12.8–15.4) | +0.3 (+2.3%) | yes |
| spread 27 | grid | view function | 48.2 (47.1–50.3) | 48.7 (47.0–53.1) | +0.5 (+1.0%) | yes |
| spread 27 | grid | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 27 | grid | elements | 102.1 (99.8–107.7) | 103.2 (101.0–114.1) | +1.1 (+1.1%) | yes |
| spread 27 | grid | Runtime::wake | 162.0 (160.0–170.9) | 164.0 (161.4–179.7) | +2.0 (+1.2%) | yes |
| spread 27 | grid | layout | 80.9 (80.0–84.5) | 85.2 (83.1–91.0) | +4.3 (+5.3%) | yes |
| one 27 | nothing | wake | 0.4 (0.3–0.5) | 0.5 (0.4–0.8) | +0.1 (+25.0%) | yes |
| one 27 | nothing | view function | 70.3 (68.2–74.6) | 72.4 (68.9–78.5) | +2.1 (+3.0%) | yes |
| one 27 | nothing | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.7) | +0.0 (+0.0%) | yes |
| one 27 | nothing | elements | 176.3 (170.8–186.2) | 181.7 (175.6–197.2) | +5.4 (+3.1%) | yes |
| one 27 | nothing | Runtime::wake | 242.1 (237.2–257.0) | 251.2 (243.4–269.9) | +9.1 (+3.8%) | yes |
| one 27 | nothing | layout | 130.1 (128.5–136.9) | 139.1 (134.5–147.9) | +9.0 (+6.9%) | yes |
| one 27 | hidden title | wake | 0.6 (0.5–0.8) | 0.7 (0.5–1.1) | +0.1 (+16.7%) | yes |
| one 27 | hidden title | view function | 72.2 (68.0–76.2) | 73.0 (69.8–80.4) | +0.8 (+1.1%) | yes |
| one 27 | hidden title | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.7) | +0.0 (+0.0%) | yes |
| one 27 | hidden title | elements | 181.8 (174.4–195.1) | 189.3 (178.5–203.8) | +7.5 (+4.1%) | yes |
| one 27 | hidden title | Runtime::wake | 248.5 (238.5–263.5) | 257.7 (244.9–274.2) | +9.2 (+3.7%) | yes |
| one 27 | hidden title | layout | 295.8 (288.4–309.5) | 305.3 (290.8–321.4) | +9.5 (+3.2%) | yes |
| one 27 | shown title | wake | 0.6 (0.5–0.8) | 0.7 (0.6–1.0) | +0.1 (+16.7%) | yes |
| one 27 | shown title | view function | 72.2 (67.2–75.8) | 73.0 (71.1–79.9) | +0.8 (+1.1%) | yes |
| one 27 | shown title | weave-desktop | 0.6 (0.5–0.7) | 0.5 (0.5–0.7) | -0.1 (-16.7%) | yes |
| one 27 | shown title | elements | 180.7 (171.7–193.2) | 186.2 (181.5–202.4) | +5.5 (+3.0%) | yes |
| one 27 | shown title | Runtime::wake | 246.5 (238.0–260.8) | 256.2 (248.2–272.7) | +9.7 (+3.9%) | yes |
| one 27 | shown title | layout | 293.5 (286.5–307.0) | 303.8 (294.9–318.9) | +10.3 (+3.5%) | yes |
| one 27 | grid | wake | 13.2 (12.8–14.8) | 14.1 (13.5–16.0) | +0.9 (+6.8%) | yes |
| one 27 | grid | view function | 70.6 (66.8–76.2) | 72.8 (70.5–80.3) | +2.2 (+3.1%) | yes |
| one 27 | grid | weave-desktop | 0.5 (0.5–0.6) | 0.6 (0.5–0.8) | +0.1 (+20.0%) | yes |
| one 27 | grid | elements | 175.5 (169.5–191.3) | 188.1 (179.5–199.7) | +12.6 (+7.2%) | yes |
| one 27 | grid | Runtime::wake | 256.6 (249.1–277.1) | 271.9 (260.9–287.5) | +15.3 (+6.0%) | yes |
| one 27 | grid | layout | 131.0 (128.5–140.0) | 142.7 (137.0–151.0) | +11.7 (+8.9%) | yes |
| spread 100 | nothing | wake | 0.3 (0.3–0.5) | 0.4 (0.4–0.7) | +0.1 (+33.3%) | yes |
| spread 100 | nothing | view function | 57.8 (56.9–61.3) | 60.0 (57.1–64.5) | +2.2 (+3.8%) | yes |
| spread 100 | nothing | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 100 | nothing | elements | 131.6 (129.9–139.6) | 137.2 (132.4–145.8) | +5.6 (+4.3%) | yes |
| spread 100 | nothing | Runtime::wake | 188.5 (186.2–197.6) | 195.5 (189.0–207.9) | +7.0 (+3.7%) | yes |
| spread 100 | nothing | layout | 102.9 (101.3–107.5) | 110.4 (106.7–115.6) | +7.5 (+7.3%) | yes |
| spread 100 | hidden title | wake | 0.5 (0.4–0.6) | 0.5 (0.5–0.8) | +0.0 (+0.0%) | yes |
| spread 100 | hidden title | view function | 57.8 (56.1–61.5) | 59.2 (57.6–64.2) | +1.4 (+2.4%) | yes |
| spread 100 | hidden title | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 100 | hidden title | elements | 131.6 (128.4–139.1) | 135.2 (133.3–145.2) | +3.6 (+2.7%) | yes |
| spread 100 | hidden title | Runtime::wake | 188.8 (183.8–197.5) | 193.5 (190.5–207.2) | +4.7 (+2.5%) | yes |
| spread 100 | hidden title | layout | 103.5 (101.2–107.8) | 109.9 (106.9–114.6) | +6.4 (+6.2%) | yes |
| spread 100 | shown title | wake | 0.5 (0.5–0.7) | 0.5 (0.5–0.9) | +0.0 (+0.0%) | yes |
| spread 100 | shown title | view function | 59.7 (56.3–63.1) | 60.2 (59.1–65.4) | +0.5 (+0.8%) | yes |
| spread 100 | shown title | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 100 | shown title | elements | 136.0 (131.6–143.3) | 139.1 (134.1–149.0) | +3.1 (+2.3%) | yes |
| spread 100 | shown title | Runtime::wake | 191.7 (185.5–200.2) | 196.5 (190.4–207.8) | +4.8 (+2.5%) | yes |
| spread 100 | shown title | layout | 279.3 (273.6–291.6) | 285.5 (277.5–297.5) | +6.2 (+2.2%) | yes |
| spread 100 | grid | wake | 13.7 (13.0–14.1) | 13.6 (13.2–15.5) | -0.1 (-0.7%) | yes |
| spread 100 | grid | view function | 60.5 (56.2–61.7) | 59.9 (58.8–64.5) | -0.6 (-1.0%) | yes |
| spread 100 | grid | weave-desktop | 0.5 (0.5–0.6) | 0.5 (0.5–0.6) | +0.0 (+0.0%) | yes |
| spread 100 | grid | elements | 135.5 (127.2–140.4) | 138.0 (132.8–146.3) | +2.5 (+1.8%) | yes |
| spread 100 | grid | Runtime::wake | 207.2 (196.5–213.9) | 210.6 (204.7–224.4) | +3.4 (+1.6%) | yes |
| spread 100 | grid | layout | 105.9 (101.5–108.5) | 110.9 (107.1–116.0) | +5.0 (+4.7%) | yes |
| one 100 | nothing | wake | 0.9 (0.6–1.3) | 1.1 (0.9–1.5) | +0.2 (+22.2%) | yes |
| one 100 | nothing | view function | 153.6 (147.4–164.5) | 157.6 (156.5–173.8) | +4.0 (+2.6%) | yes |
| one 100 | nothing | weave-desktop | 0.7 (0.6–1.0) | 0.9 (0.7–1.4) | +0.2 (+28.6%) | yes |
| one 100 | nothing | elements | 463.9 (443.0–498.9) | 490.6 (467.8–526.9) | +26.7 (+5.8%) | yes |
| one 100 | nothing | Runtime::wake | 602.1 (581.1–644.5) | 634.1 (614.9–682.3) | +32.0 (+5.3%) | yes |
| one 100 | nothing | layout | 318.0 (307.4–342.9) | 346.4 (333.5–370.5) | +28.4 (+8.9%) | yes |
| one 100 | hidden title | wake | 1.5 (0.7–1.6) | 1.5 (1.2–2.4) | +0.0 (+0.0%) | yes |
| one 100 | hidden title | view function | 160.1 (143.2–166.3) | 162.3 (158.9–177.1) | +2.2 (+1.4%) | yes |
| one 100 | hidden title | weave-desktop | 0.8 (0.5–1.0) | 0.9 (0.8–1.4) | +0.1 (+12.5%) | yes |
| one 100 | hidden title | elements | 485.4 (444.6–506.1) | 502.9 (482.9–541.6) | +17.5 (+3.6%) | yes |
| one 100 | hidden title | Runtime::wake | 622.4 (576.4–650.2) | 641.9 (621.0–687.3) | +19.5 (+3.1%) | yes |
| one 100 | hidden title | layout | 526.6 (484.8–552.7) | 552.2 (530.2–590.5) | +25.6 (+4.9%) | yes |
| one 100 | shown title | wake | 1.0 (0.6–1.6) | 1.4 (1.2–2.3) | +0.4 (+40.0%) | yes |
| one 100 | shown title | view function | 154.4 (143.6–167.2) | 160.8 (157.7–177.7) | +6.4 (+4.1%) | yes |
| one 100 | shown title | weave-desktop | 0.7 (0.5–1.0) | 0.9 (0.8–1.5) | +0.2 (+28.6%) | yes |
| one 100 | shown title | elements | 464.7 (441.4–509.4) | 489.3 (480.9–540.1) | +24.6 (+5.3%) | yes |
| one 100 | shown title | Runtime::wake | 603.2 (576.7–655.7) | 629.2 (618.2–689.2) | +26.0 (+4.3%) | yes |
| one 100 | shown title | layout | 508.4 (485.5–559.2) | 537.0 (528.0–592.6) | +28.6 (+5.6%) | yes |
| one 100 | grid | wake | 14.8 (13.2–16.5) | 15.3 (13.8–18.0) | +0.5 (+3.4%) | yes |
| one 100 | grid | view function | 154.1 (142.1–165.8) | 157.9 (151.7–173.5) | +3.8 (+2.5%) | yes |
| one 100 | grid | weave-desktop | 0.7 (0.5–1.0) | 0.8 (0.6–1.3) | +0.1 (+14.3%) | yes |
| one 100 | grid | elements | 457.5 (433.9–505.9) | 479.8 (449.9–526.5) | +22.3 (+4.9%) | yes |
| one 100 | grid | Runtime::wake | 610.5 (578.2–671.4) | 638.3 (606.0–698.3) | +27.8 (+4.6%) | yes |
| one 100 | grid | layout | 315.6 (302.0–347.2) | 338.2 (320.1–369.2) | +22.6 (+7.2%) | yes |

</details>

### Allocations and element counts

Allocations, requested bytes, element counts, string counts and the row-of-tabs counts were identical across all 12 runs (both warm ups and all 5 pairs of both revisions). They also match the 2026-12-27 tables above. The struct sizes are unchanged: `View<Action>` is 1,520 bytes, `surface::Node` is 1,024, and a cell of the grid is 32.
