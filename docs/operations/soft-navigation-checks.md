# Checks of soft navigation by hand

The browser tests of [`examples/console`](../../examples/console) run in Chromium and in Firefox. Safari and a screen reader need a person. **These checks are not done yet.**

## Start the example

In the root of the repo:

```sh
CONSOLE_PLAIN_HTTP=1 cargo run -p weave-cli -- dev --manifest-path examples/console/Cargo.toml
```

Open `http://localhost:3000`. The accounts are `ada` and `ben`, both with the password `demo`.

`CONSOLE_PLAIN_HTTP=1` lets the session cookie go over plain HTTP, because Safari may not keep a `Secure` cookie on `localhost`. Use it only on your own machine. Stop the server when you are done.

## Record of the run

| | Safari | Screen reader |
|---|---|---|
| Date | not done yet | not done yet |
| Person | not done yet | not done yet |
| Browser and version | not done yet | not done yet |
| Operating system and version | not done yet | not done yet |
| Screen reader and version | not applicable | not done yet |
| Commit of Weave | not done yet | not done yet |

For the screen reader, VoiceOver with Safari on macOS is enough (Command+F5 turns it on). Use the keyboard only.

## Safari

Write `pass`, or what you saw.

| Step | Do | Expected | Result |
|---|---|---|---|
| S1 | Open `/reports` while signed out. | The sign-in page. No menu. | not done yet |
| S2 | Sign in with a wrong password. | A message. The name stays in its field. | not done yet |
| S3 | Sign in as `ada`. | The overview, with the menu and a live feed of `ada`. | not done yet |
| S4 | Note the number of the live feed. Click Reports, Settings and Overview. | Only the content changes. The number goes on and does not start at 1 again. The menu marks the page that is shown. | not done yet |
| S5 | Open "Help" in the shell. Click two links. | "Help" stays open. | not done yet |
| S6 | Click Reports. | "Loading the report…" and then the report. | not done yet |
| S7 | Press Back three times, then Forward. | Each page with its address and content. | not done yet |
| S8 | On Settings, save an empty note, then a note. | A message, then the saved note. The feed goes on. | not done yet |
| S9 | Press "Sign out". Press Back. | The sign-in page. Back does not show a page or a name of `ada`. | not done yet |
| S10 | Sign in as `ben`. Press Back several times. | Nothing of `ada`. | not done yet |
| S11 | Sign in. In a second tab, sign out. In the first tab, click a link. | The sign-in page loads as a whole page. | not done yet |
| S12 | Turn JavaScript off (Settings, Security), and do S3, S6, S8 and S9 again. | All works with whole page loads. The report shows at the end of the page ([ADR 0018](../adr/0018-streaming-suspense.md), decision 8). The feed does not run. | not done yet |

## Screen reader

| Step | Do | Expected | Result |
|---|---|---|---|
| R1 | Sign in as `ada` with the keyboard. | The page title and the heading are read. | not done yet |
| R2 | Move to "Reports" in the menu and press Return. | The focus goes to the heading, and it is read one time. | not done yet |
| R3 | Read the menu. | The current page is named as current, and only that one. | not done yet |
| R4 | Wait for the report. | The content can be read. Note whether anything announces that it arrived. | not done yet |
| R5 | On Settings, save an empty note. | The focus goes to the field, and its error can be read. | not done yet |
| R6 | Listen for one minute without doing anything. | The live feed does not interrupt. | not done yet |
| R7 | Press "Sign out". | The sign-in page is read. | not done yet |

## After the run

Put the results into the tables, with the date and the versions. Open an issue for each step that fails, and link it here.
