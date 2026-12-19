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
5. **A body that cannot be read gets 400.** That covers: a missing or cut boundary, a part without a name, a text field that is not UTF-8, and a header of a part that cannot be read. A `boundary` is 1 to 70 bytes ([RFC 2046](https://www.rfc-editor.org/rfc/rfc2046)).
6. **A file is a part with a `filename` parameter.** `PageRequest::file` and `files` give it; `form` and `form_all` give only the text fields. A file input that the user left empty (an empty name and no bytes) gives no file. It still counts as a part.
7. **The name and the type are those of the client.** Weave does not change or check them. See "Consequences".
8. **No copy of a file.** The bytes of a file are a part of the buffer of the parser. The files and the fields of a `PageRequest` are in an `Arc`.
9. **The errors say nothing of the content.** The answer and the log have a fixed text. They have no file name, no field name and no value.
10. **The form script sends `FormData`** when the `enctype` of the form is `multipart/form-data`, and the browser writes the `content-type`. The `enctype` alone decides: without it, a browser without JavaScript sends only the name of a file, so the script does not send the file.

## Alternatives

- **The multipart extractor of axum.** The same parser, but its rejections and its limit are not those of an action.
- **A parser of our own.** It is code that reads hostile input. An established crate has more readers.
- **Streaming to the disk or to a store.** It needs a life time for temporary files, or a store interface. It is not in this work.

## Consequences

- **Memory.** A request can use about three times `body_limit` while it is read, and about two times while the action runs. A `PageRequest`, or a clone of one, keeps the whole body in memory, also for one small file. Weave does not limit the number of requests at a time: with `body_limit` 20 MiB and 50 uploads at a time, that is up to 3 GiB. Limit the number in a proxy or with a layer in `App::middleware`.
- **Large files.** Raise `App::body_limit`. The server gives a request `App::timeout` (30 seconds) for the body and the action. The form script gives up after 60 seconds and has no setting. For an upload that can take longer, raise `App::timeout` and put `data-weave-reload` on the form.
- **The name of a file is not safe.** It can hold a path, `..`, a TAB and any character of Unicode. Do not use it as a path, and escape it in a log. The `content-type` can be any text; check the bytes.
- **Names are as the browser sends them.** A browser writes `"`, a carriage return and a line feed in a field name or a file name as `%22`, `%0D` and `%0A`. Weave does not decode them, because it cannot tell them from the same text that the user wrote. A urlencoded form has no such change.
- **Some names are refused.** multer refuses a header of a part with a control character other than TAB, and it cannot read a file name that ends with `\` or that is not UTF-8. Weave answers 400. Do not end the name of a field with `\`.
- A multipart form that posts to another route of the app is now enhanced, as a urlencoded form is. `data-weave-reload` turns it off.
- There is no progress bar.
