# ADR 0016: file uploads in form actions

Status: accepted (2026-12-19, [issue 30](https://github.com/chrischeng-c4/weave/issues/30))

## Context

A form action took only `application/x-www-form-urlencoded` ([ADR 0006](0006-forms-and-origin-check.md)). An app could not take a file without its own axum route, which the check of the origin does not cover.

## Decisions

1. **Each action also takes `multipart/form-data`.** The order is fixed: the check of the origin, then the `content-type` (another type gets 415, a `multipart/form-data` without a valid `boundary` gets 400), then the body. When a step fails, the action does not run.
2. **The parser is [multer](https://crates.io/crates/multer) 3.1 (MIT), with no features.** axum uses it for its own multipart extractor. Weave does not use that extractor, because the check, the limits and the answers of an action stay in one place. 3.1.0 is the last stable release; 4.0 is a release candidate. `cargo deny check advisories` passed with it on 2026-12-19.
3. **The body is read into memory** with `App::body_limit` and the deadline of the request, so 413 and 408 work as for a urlencoded form. Weave writes nothing to the disk.
4. **Two more limits, each gives 413.**
   - `App::file_limit`: the bytes of one file. There is none at the start, because `body_limit` already limits a file.
   - `App::part_limit`: the parts of one form, files and text fields together. It is 1000 at the start, the same as Go. A part costs some memory for its name, also when it is empty, and a 1 MiB body can hold about 20,000 parts.
5. **A body that cannot be read gets 400.** That covers: a missing or cut boundary, a part without a name, a text field that is not UTF-8, a header of a part that cannot be read, and a header block over 16 KiB (decision 11). A `boundary` is 1 to 70 bytes ([RFC 2046](https://www.rfc-editor.org/rfc/rfc2046)).
6. **A file is a part with a `filename` parameter.** `PageRequest::file` and `files` give it; `form` and `form_all` give only the text fields. A file input that the user left empty (an empty name and no bytes) gives no file. It still counts as a part.
7. **The name and the type are those of the client.** Weave does not change or check them. See "Consequences".
8. **No copy of a file.** The bytes of a file are a part of the buffer of the parser. The files and the fields of a `PageRequest` are in an `Arc`.
9. **The errors say nothing of the content.** The answer and the log have a fixed text. They have no file name, no field name and no value.
10. **The form script sends `FormData`** when the `enctype` is `multipart/form-data`, and the browser writes the `content-type`. The `enctype` alone decides: without it, a browser without JavaScript sends only the name of a file, so the script sends the name too, or an empty value for an empty input.
    `formaction`, `formmethod`, `formenctype` and `formtarget` of the pressed button win over the form, as they do for the browser. When the result is not a post to the same window with one of the two types, the script leaves the submit to the browser.
11. **The header block of a part has at most 16 KiB**, with its empty line. multer has no such limit, and it keeps several copies of what a header holds. Weave finds each block the way multer does and checks it before multer reads it. This reads the body one time, and the data of a file is never taken as a header.
12. **`name` and `filename` are read a second time, with their quotes.** multer searches the header for them, also inside a quoted value. When the two readings differ, or a parameter is there twice, or there is a `filename*`, the answer is 400.
13. **A urlencoded form has at most 10,000 fields**, and more give 413. The server counts them before it collects them. There is no setting.

## Alternatives

- **The multipart extractor of axum.** The same parser, but its rejections and its limit are not those of an action.
- **A parser of our own.** It is code that reads hostile input. An established crate has more readers.
- **Streaming to the disk or to a store.** It needs a life time for temporary files, or a store interface. It is not in this work.

## Consequences

- **Memory.** Measured on 2026-12-19 with a counting allocator, for bodies of 1 MiB to 64 MiB that arrive in pieces. The values are times the size of the body.

  | Body | While it is read and parsed | While the action runs |
  |---|---|---|
  | multipart | 2.0 to 3.1 | 0.6 to 2.1 |
  | urlencoded | 2.0 to 3.4 | 0.3 to 1.8 |
  | urlencoded with raw bytes that are not UTF-8 (a browser does not send them) | up to 7 | up to 4.7 |

  A small body also has a fixed cost: at 1 KiB, the peak was under 40 KiB. A `PageRequest`, or a clone of one, keeps the whole multipart body in memory, also for one small file. Weave does not limit the number of requests at a time: with `body_limit` 20 MiB and 50 uploads at a time, that can be about 3 GiB, and 7 GiB for hostile urlencoded posts. Limit the number in a proxy or with a layer in `App::middleware`.
- **The deadline does not stop the parser.** `App::timeout` bounds the reading of the body and the action. The parser runs between them without a pause, so the time it takes counts but cannot be cut. The effect is small: it is linear in a body that `body_limit` bounds. A 64 MiB multipart body took at most 0.2 s, and a urlencoded one 0.6 s, in a release build on one machine. An action whose time is used up by then ends at once with 500.
- **Large files.** Raise `App::body_limit`. The server gives a request `App::timeout` (30 seconds) for the body and the action. The form script gives up after 60 seconds and has no setting. For an upload that can take longer, raise `App::timeout` and put `data-weave-reload` on the form.
- **The name of a file is not safe.** It can hold a path, `..`, a TAB (the only ASCII control character that gets through) and characters of Unicode such as direction marks. Do not use it as a path, and escape it in a log. The `content-type` can be any text; check the bytes.
- **Names are as the browser sends them.** A browser writes `"`, a carriage return and a line feed in a field name or a file name as `%22`, `%0D` and `%0A`. Weave does not decode them, because it cannot tell them from the same text that the user wrote. A urlencoded form has no such change.
- **Some names are refused.** multer refuses a header of a part with a control character other than TAB, and a file name that ends with `\` or is not UTF-8 cannot be read. Weave answers 400. It also answers 400 for a file input whose field name holds `filename` after a space or a `;`. For a text field, a space or a `;` directly before `filename=` in its name is enough for 400. A field name that ends with `\` can be read wrong without an error, so do not end the name of a field with `\`.
- A multipart form that posts to another route of the app is now enhanced, as a urlencoded form is. `data-weave-reload` turns it off. It is also needed when the answer is not HTML, for example a download: the script then loads that address again with GET.
- There is no progress bar.
