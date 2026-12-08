# Bugfix Plan (2026-12-08)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix the reproduced bugs below, each with a failing test first, one commit per bug.

**Architecture:** Root-cause fixes at the place the bad value enters or is converted; no refactors.

**Tech Stack:** Rust (axum, tokio, serde_json), Playwright e2e (unchanged).

**Spec:** README.md (promised behaviour) plus the reproductions recorded below.

## Global Constraints

- No dependency bumps, no style churn, existing tests are not weakened (assertions unchanged). Exception
  recorded: Task 3 added two setup lines (`w.sources` enabled for euronics/amazon) to the existing test
  `checker::tests::deal_text_names_savings_place_and_next_best_shop`, because the fix ignores shops that are
  not enabled and the fixture had never enabled them; its assertions are unchanged.
- One bug = test + fix in one commit; commit messages end with the Co-Authored-By / Claude-Session lines.
- CI gates: `cargo test --locked`, `cargo build --locked`, `npx playwright test` (e2e/).

## Baseline (before any change)

- `cargo test --locked`: 126 passed, 0 failed
- `cargo clippy --all-targets`: no warnings
- e2e (`PW_CHROMIUM=/opt/pw-browsers/chromium npx playwright test`): 33 passed

## Candidate bugs, sorted by severity

| # | Severity | Bug | Reproduced | Decision |
|---|----------|-----|------------|----------|
| 1 | critical | Wunschpreis `"NaN"`, `"inf"`, `"1e400"` is accepted (Rust's `f64::from_str` parses them). serde_json writes non-finite floats as `null`; on the next start `Storage::open` fails with `invalid type: null, expected f64` and the program exits(1) – a Docker restart loop until state.json is hand-edited. | yes: POST /api/watches `{"target_price":"NaN"}` on the real binary, restart → `Zustand kann nicht geladen werden … invalid type: null, expected f64`, exit 1 | fix (Task 1) |
| 2 | medium | A huge interval (`interval_minutes: 1e30` → saturates to i64::MAX, passes the ≥ 15 check; same for `near_interval_minutes`) makes `Duration::from_secs_f64` panic inside the scheduler task. The task dies silently; automatic checks stop until restart, `next_run` shows "". | yes: real binary, panic `cannot convert float seconds to Duration` at checker.rs:534 | fix (Task 2) |
| 3 | low | Deal alarm text ("Nächstbester Shop …" / "Noch günstiger …") compares with results of shops that are switched off (globally or for the device) or whose price is older than `price_max_age_hours`; `wish_gap` already filters these, `deal_text` does not → misleading alarm text (e.g. "Noch günstiger: idealo" months after idealo was disabled). | yes: unit test | fix (Task 3) |
| 4 | low | `util::parse_price` also accepts "NaN"/"inf" from scraped text; a NaN in `HistoryEntry.price`/`Offer.price` would brick state.json like #1. | only synthetically; no shop delivers such text | not fixed – no realistic input, would be speculative |
| 5 | low | Empty-body POSTs (`/api/check`, `/api/test-notify`) from a *same-site* origin or from browsers without `Sec-Fetch-Site` pass the CSRF guard (no body → no JSON requirement). Impact: trigger a check run / a test notification. | by reading | documented in security audit, not fixed |
| 6 | low | `plz_coordinates` caches only successes; a valid-format but unknown PLZ makes every /api/watches/{id}/stores call wait on zippopotam (up to 15 s). | by reading | not fixed (performance, no wrong result) |

## Review Focus

- Non-numeric/non-finite number strings in every numeric API field (Wunschpreis, settings, source options) → must be rejected or harmless, never persisted as `null` into an `f64`.
- Very large settings values → no panic in background tasks.
- Alarm text after a source was disabled → only active, fresh shops are compared.

---

### Task 1: Reject non-finite numbers in API input

**Files:** Modify `src/api.rs` (`number_of`); Test: `src/api.rs` tests.

- [ ] Step 1: test `non_finite_wish_price_is_rejected_and_state_reloads`: `number_of(&json!(s))` is `Err` for "NaN", "inf", "-inf", "infinity", "1e400"; POST /api/watches with `target_price: "NaN"` → 400; PUT existing watch with "inf" → 400; `Storage::open` on the data dir still succeeds.
- [ ] Step 2: run, expect FAIL (201 / Ok(NaN)).
- [ ] Step 3: `number_of` returns `Err(())` unless the parsed value `is_finite()`.
- [ ] Step 4: run, PASS; full `cargo test`.
- [ ] Step 5: commit.

### Task 2: Scheduler must not panic on huge intervals

**Files:** Modify `src/checker.rs` (`Scheduler::next_delay`, `Scheduler::near_deadline`); Test: `src/checker.rs` tests.

- [ ] Step 1: test `huge_intervals_do_not_overflow_the_timer`: with `interval_minutes = i64::MAX`, `Duration::try_from_secs_f64(Scheduler::next_delay(&s))` is Ok; `near_deadline` with `near_interval_minutes = i64::MAX` gives a value whose distance to `base` converts to a `Duration`.
- [ ] Step 2: run, expect FAIL.
- [ ] Step 3: cap both intervals at `MAX_INTERVAL_MINUTES = 366 * 24 * 60` (one year) before converting.
- [ ] Step 4: run, PASS.
- [ ] Step 5: commit.

### Task 3: Alarm text compares only active, fresh shops

**Files:** Modify `src/checker.rs` (`deal_text` gets `settings: &Settings`, filters like `wish_gap`; `notify_deal` passes it); Test: `src/checker.rs` tests.

- [ ] Step 1: test `deal_text_ignores_disabled_and_stale_shops`: other shop cheaper but disabled globally / disabled at the device / checked 48 h ago → no "Noch günstiger" line; an enabled fresh shop still appears.
- [ ] Step 2: run, expect FAIL (compile error for new parameter counts as red only after adapting call; assertion failure is the real red).
- [ ] Step 3: implement filter.
- [ ] Step 4: run, PASS.
- [ ] Step 5: commit.

## Outcome

| # | Commit | Test |
|---|--------|------|
| 1 | de010ff | `api::tests::non_finite_wish_price_is_rejected_and_state_reloads` |
| 1b (review) – already-bricked state.json with `null` prices still failed to load | a00cee9 | `storage::tests::loads_state_with_null_prices_from_earlier_versions` |
| 2 | 1049477 | `checker::tests::huge_intervals_do_not_overflow_the_timer` |
| 2b (review) – idealo queue panicked (and poisoned its lock) on a huge `idealo_interval_minutes` | 8afe23f | `shops::idealo::tests::huge_interval_does_not_break_later_idealo_checks` |
| 2c (review) – `Settings::refresh_hours` i64 overflow | 8894b84 | `storage::tests::refresh_hours_survive_huge_interval_and_jitter` |
| 2d (review) – reject interval/hour settings above one year (API and restore) | 363f6fc | `api::tests::absurd_intervals_never_enter_the_state` |
| 3 | 39bc475 | `checker::tests::deal_text_ignores_disabled_and_stale_shops` |
| S1 (security audit) | e7dd480 | `clientip::tests::login_guard_counts_an_ipv6_network_not_each_address` |
| S1b (review) – `::1`/`::` collision, NAT64 and `::/96` collapsed into one key | cb5c507 | `clientip::tests::login_guard_keeps_ipv4_loopback_and_nat64_addresses_apart` |

Coverage notes (to avoid overstating):

- The first pass fixed bug 2 only in the scheduler; the code review found the same overflow class in the idealo
  queue and in `refresh_hours`, now fixed. Interval/hour settings are now bounded at input. Other numeric
  settings (rates per minute, `expert_workers`, `pickup_km`, `*_stores_per_cycle`, `ntfy_priority`) were not
  audited for extreme values beyond confirming they are clamped from below.
- Tolerant loading covers the fields a non-finite value could realistically have reached (`target_price`,
  history price, stored offer price/total). Other f64 fields (e.g. coordinates) are still strict.
- Bug 4 (scraped "NaN"/"inf" in `parse_price`) remains unfixed; tolerant loading now limits its worst case.

See the commit list in the final report for the verification run after the review fixes.
