# E4-10: Web foundation: sessions, login, protections, templates

**Epic:** E4 (Admin service and interface)
**Layer:** Interface
**Size:** L
**Depends on:** E4-02, E4-03
**Hypotheses covered:** A9

## Context

The interface is an application with the power of the Docker socket behind it. Its web layer therefore has to be **secure first and pleasant second**. This ticket builds the base on which all pages are built: the server, the page templates, the login and session handling, and the protections (forged requests, guessing, unwanted content). It builds **no feature page** yet (those are E4-11 to E4-14), so the protections can be tested on a small number of routes before the application grows.

There is no HTTPS for this interface (it is used internally, decided earlier). That is acceptable, and it has consequences recorded here: cookies cannot be marked secure, the installer must keep the port on the internal network, and the operator guide says so.

## What to do

1. **Server structure.** Build the routes as a **router with explicit groups**: public routes (login, the first-run setup page when it applies, the static files, the health route) and **protected routes** (everything else). The protected group has **one** guard that requires a valid session, so a new page cannot be added to the protected group and be forgotten unprotected. A test lists **every** registered route (by reading the router) and fails if a route is not in either group, or if a route that is in the protected group answers without a session.
2. **Pages with templates.** Use compile-time checked templates (the choice in `technical.md`). Write a base layout (title, navigation with Domains, Mailboxes, Settings, Status and Log out, a place for messages, the footer with the product version), error pages (not found, forbidden, server error: generic text, **no internal details**), and a small set of reusable pieces (a table, a form field with its error message, a confirmation box, a progress box used for apply results).
3. **Static files.** One style sheet and one small script file (the page-update helper chosen in `technical.md`), **served from the service itself**, pinned to a version and with a checksum recorded in `admin/DEPENDENCIES.md`. **No external resource** is loaded by any page (no fonts, no scripts, no images from other hosts). No inline scripts and no inline styles, so that the strict content policy below holds.
4. **Login and sessions.**
   - Login form: password only (there is one administrator account; there is no user name field). Verification uses the constant-time scheme from E4-03.
   - On success: create a **new** session identifier (never reuse one, to prevent fixation), kept in memory on the server, with a random value of sufficient length from the secure source, sent in a cookie marked **HttpOnly** and **SameSite=Strict**. The **Secure** flag cannot be used on plain HTTP; make it a setting that defaults off and is documented, for the day a terminator is put in front.
   - Session lifetime: an **absolute** limit and an **idle** limit (values from the open decision, defaults 8 hours and 30 minutes). Expired sessions send the user to the login page and **return to the page they asked for** after login (only to a local address; a return address pointing elsewhere is ignored, to prevent redirects to other sites).
   - **Logout** destroys the session on the server and clears the cookie.
   - Sessions are **lost when the service restarts**. That is acceptable (the administrator logs in again) and is documented.
   - **Changing the admin password** is a page in E4-11. It must invalidate all other sessions.
5. **Protection against forged requests.** Every state-changing request (anything not a plain read) requires a **token** tied to the session. The token is included in each form as a hidden field and in the headers of script-driven requests. A request without a valid token is **refused** (and logged without the token value). Reads never change anything (no state change on a GET request, ever; a test checks all routes).
6. **Login throttling.** Count failed logins per client address and **globally**, and add an increasing delay (and, past a limit, a temporary refusal) to the **response** to the next attempts. Record the exact limits and times and make them settings with defaults. Test that: ten failures in a row are slowed; the correct password right after the slowdown **works after the delay** (a lockout must not become a denial of service against the owner, record the maximum wait); a global flood from many addresses is also limited. The service sees the **real address of the client** of the internal network (this interface is not behind a proxy by default), and the settings say which addresses are trusted if one is added.
7. **Security headers** on every response: a strict content security policy (only the service's own sources, no inline scripts or styles, no framing), a header that prevents embedding the page in another site, a header that stops content type guessing, a restrictive referrer policy, a restrictive permissions policy, and **no-store caching** for every protected page (so that a page showing information is not kept by the browser after logout). Test the headers on a public page, a protected page, an error page and a static file.
8. **Request limits.** Maximum body size (small by default, larger only for the bulk edit routes that ask for it in E4-13, with an explicit limit), maximum header size, a time limit for slow requests, and a limit on concurrent connections. Each limit has a test.
9. **Errors.** Any unexpected failure shows the generic error page and gives the user a **short error code** that also appears in the log with the technical detail, so the administrator can look it up. A test makes a handler fail on purpose and checks that the page contains no path, no internal name and no message from the failure.
10. **The first-run guard.** If no administrator exists yet, the only protected-looking page reachable is the **setup page** (E4-11). Everything else redirects to it. After the administrator exists, the setup page is **gone** (answers not found). A test checks both states, and that the setup page cannot be used to **replace** an existing administrator.
11. **Accessibility basics** (labels on form fields, clear focus, keyboard use, adequate contrast, no information given by color alone). The interface is plain and must be usable with the keyboard alone.
12. **Logging of requests**: method, path (without query values that may hold secrets), status, duration, an anonymized session marker. Never bodies, never cookies, never tokens, never passwords.

## Acceptance criteria

- **A9 (part) PASS:** an automated test visits **every route** without a session and with a session. Without one, only the public routes answer. With a forged-token request, every state-changing route refuses.
- Login throttling is in place with the recorded limits, and behaves as described (including that the owner can always get in after the maximum wait).
- A new session identifier is issued at login. Reusing an old identifier after logout fails.
- The headers are present on all response kinds.
- The error page reveals no internal detail, shown by a forced failure.
- No page loads a resource from outside the service (checked with the browser's network log or an in-process check of every template).
- The setup page exists only while no administrator exists.
- A full request logging sample contains no secrets (leak helper).
- Request size, time and connection limits are enforced.
- Evidence in `docs/evidence/E4-10/`.

## How to test

```
cd admin
cargo test web::routes_guard           # every route inspected
cargo test web::session
cargo test web::csrf
cargo test web::throttle
cargo test web::headers
cargo test web::errors

# Against the running container
curl -si http://127.0.0.1:8080/ | head -20                        # redirected to the login or the setup page
curl -si -X POST http://127.0.0.1:8080/logout                     # refused (no token)
for i in $(seq 1 12); do /usr/bin/time -f "%e s" curl -s -o /dev/null -d 'password=wrong' http://127.0.0.1:8080/login; done
docker compose logs admin | tail -30                              # no secrets
```

## Notes and pitfalls

- Protection that is **optional per route** is protection that gets forgotten. Both the session guard and the token check are applied once, at the group level.
- A strict content policy breaks pages that use inline code. Keep the pages free of it from the start. It is much harder to remove later.
- Do not store anything about a login attempt except what the throttle needs (a counter and a time), and clear it after a success.
- A "remember me" option is **not** offered.
- Do not let the interface show whether the password was "almost" right, or how many attempts remain. The throttle works silently, and the page says only that the login failed.

## Outputs

`admin/src/web/` (router, guard, sessions, protections, templates, static files), evidence in `docs/evidence/E4-10/`, the recorded limits in `docs/FINDINGS-E4.md`, results for A9 (part).
