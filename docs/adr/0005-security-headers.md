# ADR 0005: security headers, content security policy and a time limit

Status: accepted (2026-12-11)

## Context

Weave sent no security header. An app with a content security policy could not run islands,
because the script that loads them is in the page and the app could not name it.
A page function that never finished held its connection for ever.

## Decisions

1. **Three headers are on at the start.** `nosniff`, `referrer-policy` and `x-frame-options` break few apps. A response keeps its own value.
2. **HSTS and the content security policy are opt-in.** A browser keeps HSTS, so a wrong setting cannot be taken back. A policy can stop scripts and images that an app takes from other hosts.
3. **The policy uses hashes, not a nonce.** A nonce is new for each response, so a cached page and its header can differ. A hash stays true.
4. **The renderer reports what it wrote.** `Rendered` has the text of each inline script and `<style>`. So the hash is of the same text that the browser reads.
5. **A `style` attribute is always allowed.** Views and islands write styles with values that change. A hash cannot be made before they exist.
   This weakens the policy: markup that an attacker controls can change how a page looks. Scripts and `<style>` stay strict.
   An app can turn this off: see "Strict style attributes" below.
6. **A page that sets its own policy gets no other.** Two policies would both apply, and the result is hard to read.
7. **One time limit for the page functions of a request.** The error page has only the time that is left, so a request does not take two limits.

## Strict style attributes (2026-12-19)

`Csp::strict_style_attributes()` is opt-in ([#35](https://github.com/chrischeng-c4/weave/issues/35)). Without it, the HTML and the policy do not change.

- The policy has `style-src-attr 'none'`.
- The `<weave-island>` wrapper has no `style` attribute.
- The layout comes from one fixed rule, `<style>weave-island{display:contents}</style>`. Its hash, `'sha256-HRUlEah+WO24tCq6flniPOhslQ9xIYMWX2jPA0ZVOtI='`, goes into `style-src` as for other inline styles.
- The rule is at the end of `<head>`. A document without `<head>` gets it right after the doctype, and the parser puts it into the head.
- A page has the rule when it has an island, or when it has an enhanced form in an app with islands. The answer to the form can bring the first island, and the swap does not change the head. A page without islands and without such a form gets no extra style, script or WASM permission.
- Views of the app are not rewritten. The browser blocks a `style` attribute in the HTML, and also `set_attribute("style", ...)`, which is how Weave writes a `style` attribute of a view in an island. Use a class. A value that changes can go through the CSSOM (`element.style`), which the policy does not check.
- Weave owns the policy in this setting. A second policy, from a proxy, an Axum layer or a host, also applies: a browser enforces every policy, so each one must allow the page. To keep only `frame-ancestors 'none'` there, send a policy with only that directive. It does not restrict scripts or styles.
- A page that sets its own policy header still gets no policy of Weave. The HTML stays the same, so that policy must not block the rule: allow its hash in `style-src`.
- `source("style-src-attr", value)` replaces `'none'` with the value. The wrapper still has no attribute.

## Alternatives

- **A nonce for each request.** A view would need the value, so every page function and the Firebase script would carry it. Cached HTML would break.
- **The loader as a file.** It removes one hash, but an app with its own inline scripts still needs hashes.
- **A stylesheet file for the island rule.** It adds a request before the first layout.
- **Strict style attributes by default.** It can break an app that has its own policy.
- **A hash for each `style` attribute.** A list page can have a different style on each item, and the header would grow without a bound.
- **A policy that is on at the start.** It would break an app that uses fonts, images or scripts of another host.
- **A time limit for reading a request in `weave::serve`.** It needs an own accept loop. The timer of `hyper` also closes idle connections that a load balancer keeps open.

## Consequences

- Another site can no longer frame a page without `allow_framing()`.
- A slow page function now fails after 30 seconds.
- The policy trusts every script that a view writes. A script that is built from the data of a request is still a hole.
- A browser without support for `style-src-attr` blocks `style` attributes under the policy.
- A public server needs a proxy in front of it for slow clients.
- Tests compare the hashes with the text of the responses. A browser check was done by hand, in Chromium only. Firebase under the policy was not checked.
