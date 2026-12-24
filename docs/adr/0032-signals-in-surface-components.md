# ADR 0032: signals in Surface components

Status: accepted (2026-12-24, [issue 169](https://github.com/chrischeng-c4/weave/issues/169), epic [168](https://github.com/chrischeng-c4/weave/issues/168))

## Context

`weave-surface` turned each Surface component into fixed attributes and fixed text ([ADR 0013](0013-weave-surface-bridge.md)). An island that disables a button during a write had to build the button again, and lost the focus. The console of `examples/surface-showcase` used a raw `<input>` for the same reason.

Surface now has live options ([surface#576](https://github.com/chrischeng-c4/surface/issues/576)): `Live<T>`, a function that gives the current value, the setters `live_…` of the options, and two methods of `Host` that hand the live parts to the host. Its script follows the changes of a host ([surface#577](https://github.com/chrischeng-c4/surface/issues/577)). This ADR says how Weave uses them.

## What an app writes

```rust
use weave_surface::{TextFieldOptions, button, live, on_event, text_field};

let (note, set_note) = signal(String::new());
let (saving, set_saving) = signal(false);

let field = text_field(
    TextFieldOptions::new("note", "note", "Note")
        .live_value(live(note))
        .live_error(live(move || {
            (note.with(|note| note.chars().count() > 60)).then(|| "The note is too long.".to_owned())
        }))
        .on_input(on_event(move |event| {
            if let Some(text) = event.target_value() {
                set_note.set(text);
            }
        })),
);
let save = button(ButtonOptions::new("save", "Save", action).live_disabled(live(saving)));
```

## Decisions

1. **`live(source)` makes the `Live<T>` of a signal or a closure.** The app gives it to a `live_…` setter of Surface. So there is one new name, and the option types stay those of Surface. `live` and `live_tabs` are also the only way to the binding code of the browser: a `Live` of `Live::new` is followed only when something on the page called one of them before, so an app does not rely on it. Because `live` and `live_tabs` are the only way there, the compiler leaves that code out of an app that calls neither (measured: about 9 KB of WebAssembly and 3 KB of JavaScript of a console that uses Surface components without signals). An app does not call `Live::new` with a signal: on the server that does not compile, because a signal is not `Send`.
2. **The server reads the source once, at the call.** The result is `Live::fixed`, so the options and the view stay `Send`. `WeaveHost` keeps the defaults of `Host` there, which write the first values. Text and attributes go through the renderer of Weave as before, so they are escaped once. No signal, effect or marker is added to the HTML.
3. **The browser binds the element that the server wrote.** `WeaveHost::bind_element` and `bind_text` are different only on `wasm32`:

   | From Surface | In the browser |
   |---|---|
   | A live text | `View::Dynamic`, a reactive text node |
   | `Flag` | `AttrValue::DynamicFlag`. `aria-*` and `data-*` get `true` or `false`, and others are present or absent |
   | `Attribute` | An effect that sets the attribute, or removes it for `None` |
   | `Class` | An effect that adds or removes this one class. The script of Surface keeps its own classes on the same element |
   | `Value`, `Checked` | An effect that writes the DOM property. A browser ignores the attribute after the user edited the control |

   The element is never built again, so its focus, its selection and its scroll position stay. The last three start in an `on:mount` hook and belong to the scope of the island, or of the branch or item around the component. They write only when the DOM has another value: a field keeps its cursor while the app copies what the user types.
4. **These writes are DOM calls and no `style` attribute.** They need nothing in the policy, also with `Csp::strict_style_attributes`.
5. **The last change wins, whoever made it.** This is the rule of Surface. The app hears the user through `input`, `change` and `close`, and writes its signal there. An app that does not listen has a signal that says something else than the page. It must then write the old value first, for example `false` and then `true` for a dialog that the user closed.
6. **What the user did before the island started stays.** [ADR 0012](0012-true-hydration-and-v04-reactivity.md) promises this for typed text. A control whose `value` differs from what the browser makes of its `defaultValue`, or whose `checked` differs from its `defaultChecked`, was changed by the user or by the browser when it restored a form. Weave does not write the first value of the signal over it. It sends the events that the app missed, so that the signal gets the value:
   - `input` for a field, and `change` too when the field does not have the focus. With the focus, the browser sends `change` later.
   - `input` and `change` for a checkbox, a switch, and a radio that is now on. A browser sends none for a radio that went off.

   This is for `live_value` and `live_checked`. The browser changes some texts when it takes them, for example a line break of Windows in a textarea or a space around an e-mail address. That is not the work of the user, so Weave compares with a copy of the control that holds the default.

   A dialog, sheet or drawer that the user opened or closed before the start gets the state of the signal, and so does a tab that the user selected. The island hears nothing of it. The page has no mark that says who changed these, so the signal wins.
7. **The value of a password field is never in the HTML.** Surface leaves it out, and Weave does not write a `Value` on the server. In the browser it is only the property. The props of an island are in the HTML: do not put a password there.
8. **`live_tabs(options, active)` selects a tab from a signal.** Surface has no live option for tabs, and its script follows `aria-selected`. So `weave-surface` binds that attribute of each tab, and the script moves the class, the Tab stop and the panel. `selected_tab(&event)` gives the index in the handler of `on_change`, and `None` for an event that comes from inside a panel, also from other tabs in it. When Surface gets a live option for it, `live_tabs` can use that.
9. **`Event::target_checked`** gives the state of a checkbox, a switch or a radio, as `target_value` gives the text of a field. Without it, a handler could only turn its signal around.
10. **The bridge is in `weave-surface`.** `weave-view` gets no new kind of attribute value, so an app without Surface does not pay for it. `web-sys` is a dependency of `weave-surface` only for `wasm32`.

## Rules for an app

- A button that is disabled while it has the focus loses it. This is a rule of the browser. When a write runs, ignore the second click in the handler, or move the focus.
- A dialog or a modal sheet whose signal turns to `true` is modal: a dark page, a page that does not scroll, and Escape. Call `show()` of the element for a dialog that keeps the page free.
- Listen to `on_close` and write `false`. The event comes for each close, also for one that the signal made.
- Surface has no `on_close` for `nav_drawer`. When the user closes a modal drawer, its signal stays `true`. An app writes `false` before it opens the drawer again, or listens to `close` of the element itself.
- A field with an `over_limit_error` and a `live_error` needs `live_value` too.
- Leave the `value_text` of a progress indicator out when it has a `live_value`. It does not follow.
- Radio groups, menus, sliders and the other components have no live options yet. A single `radio` has them.

## Alternatives

- **Closures in the options without `live`.** The server needs a value that is `Send`, and the browser needs the closure. One of them must choose, and `live` does that at one place.
- **`AttrValue` with an optional text.** It would serve `Attribute`, but not a class or a property, and each app would carry its code.
- **The signal wins over the text that was typed before the start.** Simpler, but the user loses text on a slow network. The raw `<input>` did not have this fault.
- **Keep the typed text and say nothing.** The page then shows a text, and the signal is empty. A click on "Save" would send the empty one.
- **Build the component again when a signal changes.** It loses the focus, the text and the state of the script.

## Consequences

- An island with `text_field` gets the code of that component in its WebAssembly, with or without a live option. For `/console` of `surface-showcase` this is about 55 KB after `wasm-opt`, and the page is over its Lighthouse limit of 375,808 bytes. About 31 KB of it is the grapheme segmentation of the counter and the over-limit error, which the compiler cannot leave out when the field has no counter. This is code of Surface. The binding code of `weave-surface` is about 10 KB, and only an app that calls `live` or `live_tabs` has it.
- The script of Surface is longer, because it follows a host. Its small copy, `surface-elements.min.js`, has short local names in this Surface revision and is smaller than before. [The Lighthouse check](../operations/lighthouse.md) has a limit for `/console`.
- A page that writes `open` on a dialog or a modal sheet after the start now gets the dark, locked page. No page and no island of this repository did that.
- Checked in a headless Chromium. In Firefox, only the live text field and button of `/console` were checked by hand. Safari and a screen reader are not checked for the live options.
