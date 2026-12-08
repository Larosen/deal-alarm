# Security Audit (focused, 2026-12-08)

Scope: web UI/API authentication, input validation, SSRF via user-supplied URLs, XSS in `assets/`, secrets
(VAPID key, ntfy/HA tokens), container hardening, unsafe defaults. Source review of the branch
`claude/gallant-hawking-511etf` plus local reproduction against the debug binary and unit tests (loopback only,
dummy data, no live shops or deployed instances). This is a focused review, not a complete audit; areas not
listed below were not examined in depth.

## Confirmed and fixed

### S1 – Login lockout bypass with rotating IPv6 addresses (medium) – fixed in e7dd480

- **Principal / boundary:** unauthenticated internet client vs. the `UI_PASSWORD` brute-force lockout
  (README: "10 innerhalb von 15 Minuten sperren die IP für 15 Minuten").
- **Root cause:** `LoginGuard` (src/clientip.rs) keyed failures by the exact `IpAddr`. An IPv6 client normally
  controls a whole /64 (2^64 addresses) and can use a fresh source address per attempt, so the counter never
  reaches the limit – the lockout control is fully defeated, password guessing is limited only by bandwidth.
- **Reproduction:** unit test `clientip::tests::login_guard_counts_an_ipv6_network_not_each_address`
  (three failures from three addresses of `2001:db8:1:2::/64` did not lock before the fix).
- **Fix:** failures are keyed by the /64 network for IPv6 (`guard_key`), IPv4 unchanged.
- **Residual:** an attacker with many /64s (e.g. a routed /48) still gets 10 guesses per /64; a strong password
  remains the real control. The attempts map is bounded only by the 15-minute window.

### S2 – Persisted non-finite number bricks the instance (high when unauthenticated, see S3) – fixed in de010ff

- Any client that can write (no `UI_PASSWORD`, or an authenticated user by mistake) could send
  `{"target_price":"NaN"}`. It was stored as `null`; the next start failed (`invalid type: null, expected f64`)
  and the container restart-looped until state.json was edited by hand – a persistent remote DoS.
- Test: `api::tests::non_finite_wish_price_is_rejected_and_state_reloads`. Details in the bugfix plan (#1).

### S2b – Scheduler task killed by an out-of-range interval (medium) – fixed in 1049477

- `PUT /api/settings {"interval_minutes":1e30,"near_interval_minutes":0}` panicked the scheduler task
  (`Duration::from_secs_f64`), silently stopping all automatic checks until restart.
- Test: `checker::tests::huge_intervals_do_not_overflow_the_timer`.

## Confirmed, not fixed (owner decision)

### S3 – No authentication by default on a publicly reachable service (high if exposed without a proxy auth)

- `UI_PASSWORD` is optional and empty by default; the server binds `0.0.0.0:8080` and docker-compose /
  Unraid publish the port. Without a password every route is open, including:
  - `GET /api/backup` – full state with **ntfy and Home Assistant tokens in clear text**
    (`/api/state` masks them, the backup intentionally does not);
  - `PUT /api/settings` – set `ntfy_server`, `ha_url`, `ha_token`; together with `POST /api/test-notify`
    the server POSTs to any URL and returns a reachability classification ("Verbindung abgelehnt",
    "keine Antwort", HTTP status) → an SSRF/port-scan oracle into the LAN, and redirection of alarms;
  - `POST /api/push/subscribe` – registers an arbitrary `https://` endpoint the server will POST to;
  - `/api/article/resolve` and `/api/check` – trigger outbound shop requests from the owner's IP (can get the
    IP blocked by Amazon/idealo).
- README line 203 tells users to set `UI_PASSWORD` or use Pangolin auth when exposing the UI, so this is a
  documented deployment requirement rather than a code bug. Not changed because making a password mandatory
  would break existing installations.
- **Recommendation (smallest change):** log a prominent warning at startup when `UI_PASSWORD` is empty and
  `TRUSTED_PROXIES` is empty and HOST is not loopback; optionally refuse `/api/backup` without auth.

### S4 – Container runs as root (informational)

- `Dockerfile` has no `USER`; the binary runs as uid 0 inside the container and `state.json` (contains tokens) is
  written with the default umask (0644). No code-execution path was found, so this is hardening only.
- **Recommendation:** create an unprivileged user in the runtime stage, `chown` `/data`, add `USER`; document the
  Unraid `PUID/PGID` implication for existing data directories.

## Needs validation

### V1 – Clickjacking: no `X-Frame-Options` / CSP `frame-ancestors`

- No response sets framing headers. With no password the API is open anyway (S3). With `UI_PASSWORD`, whether a
  cross-site iframe receives cached Basic-Auth credentials depends on the browser (partitioning/third-party
  auth prompts) – not verifiable from source. Safe check: open the UI in a local test page iframe from another
  origin in the target browsers after logging in. Fix if confirmed: add `X-Frame-Options: DENY` and
  `Content-Security-Policy: frame-ancestors 'none'` to all HTML responses.

## Reviewed, no finding

- **CSRF:** writes with `Sec-Fetch-Site: cross-site` are rejected and bodies must be `application/json`
  (cross-origin JSON needs a CORS preflight the server never grants). Residual (low): body-less POSTs
  (`/api/check`, `/api/test-notify`) from a *same-site* origin or browsers without Fetch Metadata pass –
  impact limited to starting a check run or sending a test message.
- **Basic auth:** constant-time comparison for user and password; only `/healthz`, manifest and icons are exempt;
  path matching is exact (no `..` normalisation tricks). Failed usernames are logged; the UI renders logs with
  `textContent`.
- **X-Forwarded-For:** only honoured from `TRUSTED_PROXIES`, chain read from the right – spoofing-resistant
  (existing tests).
- **SSRF via product URLs:** shop queries are reduced to paths/IDs and fetched against fixed shop hosts
  (Euronics `host_label` allow-list, idealo/MediaMarkt `rebase`, Amazon ASIN, expert webcode). User URLs never
  choose the target host.
- **XSS (assets/):** all dynamic content uses `textContent`/DOM APIs; the only `innerHTML` uses constant strings.
  Links use scraped/user `href` values without a scheme check (`board.js`, `stores.js`) – a `javascript:` URL
  would need to come from the owner's own input or a shop page, so no cross-user path; informational.
- **VAPID key:** generated once, stored in `DATA_DIR/push-key.txt` with mode 0600 via temp file + rename, not part
  of the backup or any API response (only the public key is served).
- **Secrets in API:** `/api/state` masks ntfy/HA tokens and strips push endpoints/keys; masked value round-trips
  without overwriting the token.
- **Debug capture:** file names are sanitised; only enabled by `DEBUG_CAPTURE`.
