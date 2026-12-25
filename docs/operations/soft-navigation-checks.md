# Checks of soft navigation by hand

**These checks are not done yet.** The browser tests of [`examples/console`](../../examples/console) run in Chromium and in Firefox. Safari and a screen reader need a person. You do not have to read any code to do them.

## Start the example

You need [rustup](https://rustup.rs), which installs the version of Rust and the browser target that this repository names, and a copy of this repository. Check out the commit that you want to check, and write it into the [record](#record-of-the-run). Run this in the root of the repository:

```sh
CONSOLE_PLAIN_HTTP=1 cargo run -p weave-cli -- dev --manifest-path examples/console/Cargo.toml
```

- The first build takes some minutes. The server is ready when the terminal says `weave: watching` and <http://localhost:3000/login> shows a page.
- `CONSOLE_PLAIN_HTTP=1` lets the session cookie go over plain HTTP, because Safari may not keep a `Secure` cookie on `localhost`. Use it only on your own machine.
- There are two accounts, `ada` and `ben`. The password of both is `demo`.
- To start again from nothing, stop the server with Control-C, run the command again, and use a new private window.
- Do not change a file of the example while you check: the server builds again and loads the page again.

## What you see

- **The sign-in page** has the heading "Sign in", the fields "Name" and "Password" and the button "Sign in". It has no menu.
- **The console** has a menu with "Overview", "Reports" and "Settings", a line "Help" that opens, a line "Live feed: ada: update 7", "Signed in as ada" and the button "Sign out". This part is the **shell**. Below it is the **content** of the page, with a heading.
- The number of the live feed goes up by one each second. It starts at 1 again when the whole page loads. So a number that goes on shows that the shell stayed.

## Record of the run

| | Safari | Screen reader |
|---|---|---|
| Date | not done yet | not done yet |
| Person | not done yet | not done yet |
| Browser and version | not done yet | not done yet |
| Operating system and version | not done yet | not done yet |
| Screen reader and version | not applicable | not done yet |
| Commit of Weave | not done yet | not done yet |

## Safari

Use a private window (Shift+Command+N), except for S11. Do the steps in this order. Write `pass` in the last column, or what you saw. `L` is <http://localhost:3000/login>, `O` is <http://localhost:3000/>, `R` is <http://localhost:3000/reports> and `S` is <http://localhost:3000/settings>.

| Step | Where | Do | Expected | Result |
|---|---|---|---|---|
| S1 | Type `R` into the address bar. | Nothing more. | The address changes to `L`. The sign-in page shows, without a menu. | not done yet |
| S2 | On `L`. | Type `ada` and the password `wrong`. Press "Sign in". | "That name and password do not fit." `ada` stays in "Name". | not done yet |
| S3 | On `L`. | Type `ada` and `demo`. Press "Sign in". | The address is `O`. Heading "Overview", the menu, and "Live feed: ada: update" with a number that goes up. "Overview" is bold in the menu. | not done yet |
| S4 | On `O`. | Note the number of the live feed. Click "Reports", then "Settings", then "Overview". | Only the content changes; the shell does not flash. The number goes on and does not start at 1. The page that is shown is bold in the menu. | not done yet |
| S5 | On `O`. | Click "Help" so that its text shows. Then click "Reports" and "Settings". | The text of "Help" stays open. | not done yet |
| S6 | On `S`, after S5. | Click "Overview", then "Reports". | The address is `R`. First "Loading the report…", after about one second "Report of ada: all is well." | not done yet |
| S7 | On `R`. | Press the Back button of Safari three times, then Forward once. | Each time, the address, the heading and the bold menu entry fit together. The live feed goes on. | not done yet |
| S8 | On `S` (click "Settings"). | Press "Save" with an empty "Note". Then type `tea` and press "Save". | First "Write a note of 1 to 200 characters.", with the cursor in "Note". Then "Your note: tea". The live feed goes on. | not done yet |
| S9 | On `S`. | Type `secret` into "Note" and do not save. Press "Sign out". Then press Back until the button does nothing more, at most ten times. | The sign-in page on `L`. Back never shows a menu, a live feed or a note, and "Name", "Password" and "Note" never hold what was typed before. | not done yet |
| S10 | On `L`, after S9. | Sign in as `ada`. Click "Reports", then "Settings". Type `secret` into "Note" without saving and press "Sign out". **Do not press Back now:** sign in as `ben` first. Then press Back until the button does nothing more, at most ten times. | Nothing that belongs to `ada`: no "Signed in as ada", no report of `ada`, no `tea` and no `secret`, and no `ada` in "Name". The sign-in page names both accounts in its hint; that is meant. | not done yet |
| S11 | In a **normal** window (Command+N), because each private tab has cookies of its own. Open `O`. | Sign in as `ada` (press "Sign out" first if `ben` is signed in). Press Command+T, open `O` in the new tab, and press "Sign out" there. Go back to the first tab and click "Reports". | The sign-in page shows in the first tab, without the menu. Before the click, the feed of the first tab may go on counting: that is a known limit. Close this window afterwards. | not done yet |
| S12 | In a new private window. Turn JavaScript off: in Safari, Develop menu, "Disable JavaScript" (turn the menu on in Settings, Advanced). Then open `L`. | Sign in as `ada`. Click "Reports". Click "Settings", press "Save" with an empty note, then save `tea`. Press "Sign out", then Back. | All works, with a whole page load for each step. On `R` the report shows **below** the shell and the heading, at the end of the page. The live feed stays at "Live feed: connecting". After "Sign out", Back shows nothing of `ada`. Turn JavaScript on again. | not done yet |

## Screen reader

VoiceOver with Safari on macOS is enough. Turn it on with Command+F5. Use the keyboard only. By default Tab skips links in Safari: use Option+Tab, or turn on "Press Tab to highlight each item" in Safari, Settings, Advanced. Return presses a link or a button. Control+Option+Right Arrow reads the next item. Start in a private window on <http://localhost:3000/login>. `L`, `O`, `R` and `S` are the addresses above.

| Step | Where | Do | Expected to hear | Result |
|---|---|---|---|---|
| R1 | On `L`. | Type `ada` and `demo` into the two fields and press Return. | The name of the new page, "Overview - Console". This is a whole page load: note what else is read. | not done yet |
| R2 | On `O`. | Move to the link "Reports" in the menu and press Return. | "Reports, heading level 1", one time. The focus is on the heading, not on the menu. | not done yet |
| R3 | On `R`. | Move to the menu and read its three links. | Only "Reports" is named as the current page. | not done yet |
| R4 | On `R`. | Wait two seconds, then read the content below the heading. | "Report of ada: all is well." Note whether anything announced that it arrived. | not done yet |
| R5 | On `R`. | Choose "Settings" in the menu. Move to "Save" and press Return with an empty "Note". | The focus goes to the field "Note". It is said to be invalid. "Write a note of 1 to 200 characters." is read, or can be read next. | not done yet |
| R6 | On `S`. | Do nothing for one minute. | Silence. The live feed does not interrupt. | not done yet |
| R7 | On `S`. | Move to "Sign out" and press Return. | The name of the sign-in page, "Sign in - Console". No item of the menu is left to read. | not done yet |

## After the run

Put the results into the tables, with the date and the versions, in a pull request. Open an issue for each step that fails, and write its link into the "Result" column.
