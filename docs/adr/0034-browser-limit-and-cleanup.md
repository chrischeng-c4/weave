# ADR 0034: a limit on the browsers of the tests, and their end

Status: accepted ([issue 210](https://github.com/chrischeng-c4/weave/issues/210)).

## Context

Each browser test starts a headless browser of its own. Test programs that run at the same time, for example from several worktrees, started so many that a computer with 10 cores reached a load of 200. And a browser stayed when its test program was ended: only `Drop` stopped it, and `Drop` does not run after a signal, `std::process::exit` or an abort. The browser is in a process group of its own, so Ctrl-C and the program `timeout` did not reach it.

## Decisions

### The limit

1. **A limit for the whole computer, across all test programs.** A browser starts only when it has a place. A place is a lock of the operating system on a file `slot-N` in `/tmp/weave-browser-slots`. The system gives the lock back when its holder ends in any way, also by `kill -9`. A file with a count would not do that.
2. **`WEAVE_BROWSER_LIMIT` is the number of places**, a whole number of 1 or more. Without it, it is a quarter of the cores, and at least 2. Any other value is a panic that names the variable. A program with the limit N takes only the places 0 to N-1, so programs with different limits can run together. A program takes the highest free place first, which leaves the low ones to the programs with a low limit. It can still wait long when the higher places are busy.
3. **A test waits before its browser starts.** The wait is not part of a time limit of the test: the limit for the start and the limits of `Page` begin after it.
4. **The pages of one test share one place.** A test that has a page and opens another one would wait for itself with a limit of 1. So the limit counts the tests that have a browser, by their thread. A test with two pages has two browsers in one place. A test that opens pages from several threads of its runtime takes a place for each thread. With all places taken by it and by others like it, such a test waits for ever.

   A test that waits takes a turn first, the lock of a file `queue-N`, and only the holder of the turn takes a place. So a program that runs one test after the other cannot pass it by. There is no order among the tests that wait for the turn. A program that is stopped while it has the turn, for example by Ctrl-Z, holds back the others with the same limit.

### The end of a browser

5. **A guard process stops the browser.** It is a small `/bin/sh` script. The browser starts in the process group of the guard, so it is in that group from its first moment. The guard reads from a pipe that only the test program writes to. The system closes the pipe when the program ends, in any way. Then the guard kills the other processes of its group and removes the profile. `Drop` closes the same pipe and waits, so there is one way to stop a browser. On macOS a child that another thread starts in the same moment can inherit the pipe, so the program starts one browser at a time, and `Drop` also writes a line into the pipe. A child that is no browser and starts in that moment can still inherit it. Then, when the program ends without `Drop`, the browser stays as long as that child.
6. **The guard holds the lock of the place too.** So the place is free only when the browser is gone.
7. It works on Linux and macOS, for Chromium and Firefox. Safari has one place of its own, and its guard also stops the automation Safari ([ADR 0029](0029-browser-qualification.md), decision 24). It needs `/bin/sh`, `ps` and `awk`. Without `ps` or `awk`, for example in a small container or a sandbox, the guard stops its whole group, itself last. When the guard itself was killed, `Drop` stops the group. Windows has no guard and no change.

## Not done: one browser for all tests of a program

Measured on 2026-12-25 (see [issue 210](https://github.com/chrischeng-c4/weave/issues/210)): a prototype with one Chromium for each test program, and a new browser context for each test, used about half the CPU time. It is not part of this decision:

- Firefox has one BiDi session for each browser, so its tests would not gain without much more work.
- The isolation of cookies, storage, service workers, permissions, downloads, focus, viewport and JavaScript needs a test for each, and some tests need a browser of their own.
- A browser that stops would fail all tests of the program.

The limit of this decision counts tests, so it stays right with a shared browser.
