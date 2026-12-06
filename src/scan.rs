//! Filial-Scanner: fragt den Preis eines Produkts in jeder Filiale einzeln ab.
//!
//! Damit auch Shops mit strengem Rate-Limit vollständig abgedeckt werden, merkt sich der
//! Scanner pro Gerät und Filiale den letzten Preis. Pro Zyklus gilt ein Budget an Anfragen:
//!
//! 1. Die günstigsten bekannten Angebote (bis zur Hälfte des Budgets) werden jedes Mal neu
//!    geprüft, damit ein Deal nicht auf veralteten Daten beruht.
//! 2. Danach kommen nie geprüfte Filialen,
//! 3. danach die am längsten nicht geprüften.
//!
//! So wandert der Scan über mehrere Zyklen durch alle Filialen, während die interessanten
//! jedes Mal aktuell sind.
//!
//! **Schnellprüfung** ([`ScanPolicy::refresh_hours`]): Die meisten Filialen haben denselben Preis.
//! Geprüft werden darum jedes Mal nur die günstigsten Filialen ([`HOT_COUNT`] bzw. alle bis
//! [`HOT_MARGIN`] über dem günstigsten Preis), nie geprüfte und der Onlineshop. Die übrigen behalten
//! ihren letzten Preis, bis er älter als `refresh_hours` ist – dann kommen sie wieder dran. Bricht ein Scan wegen Drosselung ab, bleibt alles bisher
//! Gesammelte erhalten und der nächste Zyklus macht weiter.

use crate::activity::ScanReporter;
use crate::model::{Coords, Offer, Stats, StoreEntry, StoreState};
use crate::ratelimit::RateLimited;
use crate::util::{age_hours, now_iso};
use futures::stream::{self, StreamExt};
use std::collections::HashSet;
use std::future::Future;

/// Eine abzufragende Filiale (shop-spezifische Typen implementieren das).
pub trait Scannable: Clone {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn coordinates(&self) -> Option<Coords>;
    /// In jedem Lauf prüfen, auch wenn zuletzt kein Angebot da war (z. B. der Onlineshop)
    fn always_check(&self) -> bool {
        false
    }
}

#[derive(Debug)]
pub enum FetchError {
    RateLimited(String),
    Other(String),
}

impl From<RateLimited> for FetchError {
    fn from(e: RateLimited) -> Self {
        FetchError::RateLimited(e.0)
    }
}

impl From<reqwest::Error> for FetchError {
    fn from(e: reqwest::Error) -> Self {
        FetchError::Other(e.to_string())
    }
}

/// Wie oft welche Filialen abgefragt werden.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScanPolicy {
    /// Höchstens so viele Filialen je Lauf (`None` = alle fälligen)
    pub budget: Option<usize>,
    /// Filialen ohne Angebot erst nach so vielen Stunden wieder abfragen (0 = immer)
    pub skip_no_offer_hours: f64,
    /// Schnellprüfung: Filialen mit unauffälligem Preis erst nach so vielen Stunden wieder abfragen (0 = immer alle)
    pub refresh_hours: f64,
}

/// Schnellprüfung: so viele der günstigsten Filialen werden immer geprüft …
pub const HOT_COUNT: usize = 15;
/// … und zusätzlich alle, die höchstens so viel (Anteil) über dem günstigsten Preis liegen.
pub const HOT_MARGIN: f64 = 0.03;

/// Reihenfolge der zu prüfenden Filialen für diesen Zyklus (Indizes in `stores`).
pub fn plan<S: Scannable>(stores: &[S], state: &StoreState, budget: Option<usize>) -> Vec<usize> {
    plan_policy(stores, state, ScanPolicy { budget, ..Default::default() })
}

/// Wie [`plan`]; Filialen, die das Produkt bei der letzten Prüfung nicht hatten, werden erst nach
/// `skip_no_offer_hours` Stunden wieder abgefragt (0 = immer). Bei Euronics führt gut die Hälfte der
/// Märkte ein Gerät gar nicht – das spart dort die meisten Anfragen.
pub fn plan_with<S: Scannable>(stores: &[S], state: &StoreState, budget: Option<usize>, skip_no_offer_hours: f64) -> Vec<usize> {
    plan_policy(stores, state, ScanPolicy { budget, skip_no_offer_hours, refresh_hours: 0.0 })
}

/// Filialen, deren letzter Preis zu den günstigsten gehört (werden bei der Schnellprüfung immer geprüft).
/// Gezählt werden nur Angebote, die `accept` erfüllen (Filter des Geräts) – sonst könnten weit entfernte oder
/// ausgefilterte Filialen die wirklich zählende günstigste verdrängen.
fn hot_stores(state: &StoreState, accept: &dyn Fn(&Offer) -> bool) -> HashSet<String> {
    let mut known: Vec<(&String, f64)> = state
        .stores
        .iter()
        .filter_map(|(id, e)| e.offer.as_ref().filter(|o| accept(o)).map(|o| (id, o.total_price)))
        .collect();
    known.sort_by(|a, b| a.1.total_cmp(&b.1));
    let Some(min) = known.first().map(|k| k.1) else { return HashSet::new() };
    known
        .iter()
        .enumerate()
        .filter(|(i, (_, price))| *i < HOT_COUNT || *price <= min * (1.0 + HOT_MARGIN))
        .map(|(_, (id, _))| (*id).clone())
        .collect()
}

/// Schnellprüfung: dazuschreiben, wie viele Filialen diesmal neu abgefragt und wie viele Preise übernommen wurden.
pub fn quick_note(detail: String, stats: &Stats) -> String {
    if stats.reused == 0 {
        return detail;
    }
    format!("{detail} · Schnellprüfung: {} neu abgefragt, {} Preise übernommen", stats.checked, stats.reused)
}

/// Reihenfolge mit allen Regeln aus [`ScanPolicy`].
pub fn plan_policy<S: Scannable>(stores: &[S], state: &StoreState, policy: ScanPolicy) -> Vec<usize> {
    plan_policy_with(stores, state, policy, &|_| true)
}

/// Wie [`plan_policy`]; die günstigsten Filialen der Schnellprüfung werden nur unter den Angeboten bestimmt,
/// die `accept` erfüllen.
pub fn plan_policy_with<S: Scannable>(stores: &[S], state: &StoreState, policy: ScanPolicy, accept: &dyn Fn(&Offer) -> bool) -> Vec<usize> {
    let ScanPolicy { budget, skip_no_offer_hours, refresh_hours } = policy;
    let hot = if refresh_hours > 0.0 { hot_stores(state, accept) } else { HashSet::new() };
    let skip = |store: &S, entry: &StoreEntry| {
        if store.always_check() {
            return false;
        }
        let age = age_hours(&entry.checked);
        match &entry.offer {
            None => skip_no_offer_hours > 0.0 && age < skip_no_offer_hours,
            // Schnellprüfung: unauffälliger Preis, noch nicht alt genug
            Some(_) => refresh_hours > 0.0 && !hot.contains(store.id()) && age < refresh_hours,
        }
    };
    let candidates: Vec<usize> = (0..stores.len())
        .filter(|i| state.stores.get(stores[*i].id()).is_none_or(|e| !skip(&stores[*i], e)))
        .collect();
    let budget = budget.filter(|b| *b > 0 && *b < candidates.len());
    let mut known: Vec<(f64, usize)> = vec![];
    let mut never: Vec<usize> = vec![];
    let mut rest: Vec<(String, usize)> = vec![];
    for &i in &candidates {
        let store = &stores[i];
        match state.stores.get(store.id()) {
            None => never.push(i),
            Some(entry) => match &entry.offer {
                Some(offer) => known.push((offer.total_price, i)),
                None => rest.push((entry.checked.clone(), i)),
            },
        }
    }
    known.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Höchstens die Hälfte des Budgets für die günstigsten bekannten Angebote,
    // der Rest rotiert durch ungeprüfte und am längsten nicht geprüfte Filialen
    let hot_count = match budget {
        None => known.len(),
        Some(b) => known.len().min((b / 2).max(1)),
    };
    let hot: Vec<usize> = known[..hot_count].iter().map(|(_, i)| *i).collect();
    for (_, i) in &known[hot_count..] {
        let checked = state.stores[stores[*i].id()].checked.clone();
        rest.push((checked, *i));
    }
    rest.sort_by(|a, b| a.0.cmp(&b.0));
    let mut order: Vec<usize> = hot;
    order.extend(never);
    order.extend(rest.into_iter().map(|(_, i)| i));
    if let Some(b) = budget {
        order.truncate(b);
    }
    order
}

/// Prüft die geplanten Filialen. `fetch(store)` liefert ein Angebot oder `None` (nicht verfügbar).
///
/// `reporter` wird nach jeder Filiale aufgerufen. `best` ist das günstigste Angebot bisher,
/// das `accept` erfüllt (z. B. die Filter des Geräts). Liefert (neuer Zustand, Statistik).
pub async fn run<S, F, Fut>(
    stores: &[S],
    state: StoreState,
    fetch: F,
    budget: Option<usize>,
    workers: usize,
    reporter: Option<&mut ScanReporter>,
    accept: impl Fn(&Offer) -> bool,
) -> (StoreState, Stats)
where
    S: Scannable,
    F: Fn(S) -> Fut,
    Fut: Future<Output = Result<Option<Offer>, FetchError>>,
{
    run_with(stores, state, fetch, ScanPolicy { budget, ..Default::default() }, workers, reporter, accept).await
}

/// Wie [`run`], mit allen Regeln aus [`ScanPolicy`] (Pause ohne Angebot, Schnellprüfung).
pub async fn run_with<S, F, Fut>(
    stores: &[S],
    mut state: StoreState,
    fetch: F,
    policy: ScanPolicy,
    workers: usize,
    mut reporter: Option<&mut ScanReporter>,
    accept: impl Fn(&Offer) -> bool,
) -> (StoreState, Stats)
where
    S: Scannable,
    F: Fn(S) -> Fut,
    Fut: Future<Output = Result<Option<Offer>, FetchError>>,
{
    let ids: HashSet<&str> = stores.iter().map(|s| s.id()).collect();
    state.stores.retain(|id, _| ids.contains(id.as_str()));
    let queue = plan_policy_with(stores, &state, policy, &|o: &Offer| {
        let candidate = o.clone();
        accept(&candidate)
    });
    // Filialen mit Preis, die diesmal nicht abgefragt werden (Schnellprüfung bzw. Budget)
    let planned: HashSet<&str> = queue.iter().map(|i| stores[*i].id()).collect();
    // nur Preise, die die Schnellprüfung bewusst übernimmt (frisch genug), nicht durch ein Budget ausgelassene
    let reused = if policy.refresh_hours > 0.0 {
        state
            .stores
            .iter()
            .filter(|(id, e)| e.offer.is_some() && !planned.contains(id.as_str()) && age_hours(&e.checked) < policy.refresh_hours)
            .count()
    } else {
        0
    };
    let mut stats = Stats { planned: queue.len(), reused, ..Default::default() };
    let mut best: Option<Offer> = None;

    let tasks = queue.into_iter().map(|i| {
        let store = stores[i].clone();
        let future = fetch(store.clone());
        async move { (store, future.await) }
    });
    let mut results = stream::iter(tasks).buffered(workers.max(1));
    while let Some((store, result)) = results.next().await {
        match result {
            Err(FetchError::RateLimited(message)) => {
                if !stats.aborted {
                    crate::warn!("Scan wird gedrosselt und abgebrochen: {message} – Fortsetzung im nächsten Lauf");
                }
                stats.aborted = true;
            }
            Err(FetchError::Other(message)) => {
                stats.failed += 1;
                // Die ersten Fehler sichtbar machen, danach nur noch zählen
                if stats.failed <= 3 {
                    crate::warn!("{}: Abfrage fehlgeschlagen ({message})", store.name());
                }
            }
            Ok(offer) => {
                stats.checked += 1;
                state.stores.insert(
                    store.id().to_string(),
                    StoreEntry {
                        name: store.name().to_string(),
                        checked: now_iso(),
                        coordinates: store.coordinates(),
                        offer: offer.clone(),
                    },
                );
                if let Some(offer) = offer {
                    stats.offers += 1;
                    let candidate = Offer {
                        store_name: Some(store.name().to_string()),
                        coordinates: store.coordinates(),
                        ..offer
                    };
                    if best.as_ref().is_none_or(|b| candidate.total_price < b.total_price) && accept(&candidate) {
                        best = Some(candidate);
                    }
                }
            }
        }
        if let Some(reporter) = reporter.as_deref_mut() {
            reporter.report(&stats, &state, best.as_ref());
        }
    }
    stats.total = stores.len();
    stats.known = state.stores.len();
    (state, stats)
}

/// Alle Angebote, die nicht älter als `max_age_hours` sind, günstigste zuerst.
/// Abholung statt Versand: Filialen im Umkreis `pickup_km` um die eigene PLZ, die das Gerät vorrätig haben,
/// zählen ohne Versandkosten (Gesamtpreis = Artikelpreis). Weiter entfernte Filialen und Angebote ohne
/// Marktbestand behalten den Versand. `pickup_km` 0 oder keine PLZ: unverändert. Ergebnis neu nach Preis sortiert.
pub fn apply_pickup(offers: Vec<Offer>, pickup_km: i64, user: Option<crate::model::Coords>) -> Vec<Offer> {
    let Some(user) = user.filter(|_| pickup_km > 0) else { return offers };
    let mut out: Vec<Offer> = offers
        .into_iter()
        .map(|mut o| {
            if let Some(store) = o.coordinates {
                let km = crate::util::haversine_km(user, store);
                o.distance_km = o.distance_km.or(Some(km.round() as i64));
                if o.store_stock > 0 && km <= pickup_km as f64 && o.total_price > o.price {
                    o.total_price = o.price;
                    o.pickup = true;
                }
            }
            o
        })
        .collect();
    out.sort_by(|a, b| a.total_price.total_cmp(&b.total_price));
    out
}

pub fn fresh_offers(state: &StoreState, max_age_hours: f64) -> Vec<Offer> {
    let mut offers: Vec<Offer> = state
        .stores
        .iter()
        .filter_map(|(id, entry)| {
            let offer = entry.offer.as_ref()?;
            (age_hours(&entry.checked) <= max_age_hours).then(|| Offer {
                store_id: Some(id.clone()),
                store_name: Some(entry.name.clone()),
                checked: Some(entry.checked.clone()),
                coordinates: entry.coordinates,
                ..offer.clone()
            })
        })
        .collect();
    offers.sort_by(|a, b| a.total_price.total_cmp(&b.total_price));
    offers
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[derive(Clone)]
    struct Shop(String);
    impl Scannable for Shop {
        fn id(&self) -> &str {
            &self.0
        }
        fn name(&self) -> &str {
            &self.0
        }
        fn coordinates(&self) -> Option<Coords> {
            None
        }
    }

    fn shops(n: usize) -> Vec<Shop> {
        (0..n).map(|i| Shop(format!("s{i}"))).collect()
    }

    fn entry(price: Option<f64>, checked: &str) -> StoreEntry {
        StoreEntry { name: "x".into(), checked: checked.into(), coordinates: None, offer: price.map(Offer::simple) }
    }

    fn names(stores: &[Shop], plan: &[usize]) -> Vec<String> {
        plan.iter().map(|i| stores[*i].0.clone()).collect()
    }

    #[test]
    fn plan_prioritises_known_offers_then_unchecked_then_oldest() {
        let stores = shops(6);
        let mut state = StoreState::default();
        state.stores.insert("s0".into(), entry(Some(300.0), "2026-01-01T00:00:00+00:00"));
        state.stores.insert("s1".into(), entry(Some(100.0), "2026-01-02T00:00:00+00:00"));
        state.stores.insert("s2".into(), entry(None, "2026-01-01T00:00:00+00:00"));
        state.stores.insert("s3".into(), entry(None, "2025-12-01T00:00:00+00:00"));
        // s4, s5 nie geprüft
        assert_eq!(names(&stores, &plan(&stores, &state, None)), ["s1", "s0", "s4", "s5", "s3", "s2"]);
        // Budget 4: höchstens 2 heiße Angebote, dann ungeprüfte
        assert_eq!(names(&stores, &plan(&stores, &state, Some(4))), ["s1", "s0", "s4", "s5"]);
        // Budget 2: nur 1 heißes Angebot, dann ein ungeprüfter
        assert_eq!(names(&stores, &plan(&stores, &state, Some(2))), ["s1", "s4"]);
    }

    #[test]
    fn stores_without_offer_pause_for_the_configured_time() {
        let stores = shops(4);
        let now = crate::util::now_iso();
        let mut state = StoreState::default();
        state.stores.insert("s0".into(), entry(Some(100.0), &now));
        state.stores.insert("s1".into(), entry(None, &now)); // gerade ohne Angebot geprüft
        state.stores.insert("s2".into(), entry(None, "2020-01-01T00:00:00+00:00")); // lange her
        // s3 nie geprüft
        assert_eq!(names(&stores, &plan_with(&stores, &state, None, 12.0)), ["s0", "s3", "s2"]);
        assert_eq!(names(&stores, &plan_with(&stores, &state, None, 0.0)).len(), 4, "0 = immer");
    }

    #[test]
    fn quick_scan_checks_only_cheap_new_and_old_stores() {
        let stores = shops(40);
        let now = crate::util::now_iso();
        let old = "2020-01-01T00:00:00+00:00";
        let mut state = StoreState::default();
        // s0..s29 mit Preis: s0 am günstigsten, s29 am teuersten, alle gerade geprüft
        for i in 0..30 {
            state.stores.insert(format!("s{i}"), entry(Some(1000.0 + i as f64 * 10.0), &now));
        }
        state.stores.insert("s30".into(), entry(Some(1500.0), old)); // teuer, aber lange nicht geprüft
        state.stores.insert("s31".into(), entry(None, &now)); // gerade ohne Angebot
        // s32..s39 nie geprüft
        let policy = ScanPolicy { budget: None, skip_no_offer_hours: 12.0, refresh_hours: 12.0 };
        let plan = names(&stores, &plan_policy(&stores, &state, policy));
        // die 15 günstigsten und die lange nicht geprüfte teure Filiale (nach Preis), dann die nie geprüften
        let expected: Vec<String> = (0..15).map(|i| format!("s{i}")).chain(["s30".to_string()]).chain((32..40).map(|i| format!("s{i}"))).collect();
        assert_eq!(plan, expected);
        // aus: wie bisher alle mit Preis
        let all = plan_policy(&stores, &state, ScanPolicy { refresh_hours: 0.0, ..policy });
        assert_eq!(all.len(), 39);
        // Preise knapp über dem günstigsten (≤ 3 %) zählen auch zu den heißen Filialen
        let mut close = StoreState::default();
        for i in 0..20 {
            close.stores.insert(format!("s{i}"), entry(Some(1000.0 + i as f64), &now));
        }
        assert_eq!(plan_policy(&shops(20), &close, policy).len(), 20);

        // Ausgefilterte Angebote zählen nicht zu den günstigsten: s20..s29 (teurer) bestehen den Filter,
        // die 15 günstigsten nicht – dann sind die günstigsten *passenden* jedes Mal dabei
        let accept = |o: &Offer| o.total_price >= 1200.0;
        let plan = names(&stores, &plan_policy_with(&stores, &state, policy, &accept));
        for i in 20..30 {
            assert!(plan.contains(&format!("s{i}")), "s{i} fehlt: {plan:?}");
        }
    }

    #[tokio::test]
    async fn rotates_through_all_stores_with_budget() {
        let stores = shops(10);
        let mut state = StoreState::default();
        let seen = Arc::new(std::sync::Mutex::new(HashSet::new()));
        for _ in 0..4 {
            let seen = seen.clone();
            let (new_state, stats) = run(
                &stores,
                state,
                move |s: Shop| {
                    let seen = seen.clone();
                    async move {
                        seen.lock().unwrap().insert(s.0.clone());
                        Ok(None)
                    }
                },
                Some(3),
                2,
                None,
                |_| true,
            )
            .await;
            assert_eq!(stats.planned, 3);
            state = new_state;
        }
        assert_eq!(seen.lock().unwrap().len(), 10);
        assert_eq!(state.stores.len(), 10);
    }

    #[tokio::test]
    async fn keeps_partial_results_when_rate_limited() {
        let stores = shops(5);
        let counter = Arc::new(AtomicUsize::new(0));
        let (state, stats) = run(
            &stores,
            StoreState::default(),
            move |s: Shop| {
                let n = counter.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n >= 2 {
                        Err(FetchError::RateLimited("gedrosselt".into()))
                    } else {
                        Ok(Some(Offer::simple(10.0 + s.0.len() as f64)))
                    }
                }
            },
            None,
            1,
            None,
            |_| true,
        )
        .await;
        assert!(stats.aborted);
        assert_eq!(stats.checked, 2);
        assert_eq!(state.stores.len(), 2);
    }

    #[tokio::test]
    async fn drops_stores_that_no_longer_exist_and_counts_failures() {
        let stores = shops(2);
        let mut state = StoreState::default();
        state.stores.insert("gone".into(), entry(Some(1.0), "2026-01-01T00:00:00+00:00"));
        let (state, stats) = run(
            &stores,
            state,
            |s: Shop| async move {
                if s.0 == "s1" {
                    Err(FetchError::Other("kaputt".into()))
                } else {
                    Ok(Some(Offer::simple(50.0)))
                }
            },
            None,
            2,
            None,
            |_| true,
        )
        .await;
        assert!(!state.stores.contains_key("gone"));
        assert_eq!((stats.checked, stats.failed, stats.offers, stats.total, stats.known), (1, 1, 1, 2, 1));
    }

    #[tokio::test]
    async fn reports_progress_with_filtered_best() {
        let stores = shops(3);
        let mut reporter = ScanReporter::new("scan-test", "T", "Gerät", None).with_cadence(1, 3600.0);
        let prices = [("s0", 200.0), ("s1", 100.0), ("s2", 150.0)];
        let (_, _) = run(
            &stores,
            StoreState::default(),
            move |s: Shop| async move { Ok(prices.iter().find(|p| p.0 == s.0).map(|p| Offer::simple(p.1))) },
            None,
            1,
            Some(&mut reporter),
            |o| o.total_price > 120.0, // der Filter schließt s1 aus
        )
        .await;
        let progress = crate::activity::progress("scan-test").unwrap();
        assert_eq!(progress["best_price"], 150.0);
        assert_eq!(progress["done"], 3);
    }

    #[test]
    fn fresh_offers_skip_stale_entries() {
        let mut state = StoreState::default();
        state.stores.insert("a".into(), entry(Some(20.0), &now_iso()));
        state.stores.insert("b".into(), entry(Some(10.0), "2020-01-01T00:00:00+00:00"));
        state.stores.insert("c".into(), entry(None, &now_iso()));
        let offers = fresh_offers(&state, 24.0);
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].store_id.as_deref(), Some("a"));
        assert_eq!(fresh_offers(&state, f64::INFINITY).len(), 2);
    }

    #[test]
    fn pickup_drops_shipping_only_nearby_and_in_stock() {
        let home = (52.52, 13.40); // Berlin
        let offer = |price: f64, shipping: f64, coords: (f64, f64), store_stock: i64| Offer {
            price, shipping: Some(shipping), total_price: price + shipping, store_stock, online_stock: 1, coordinates: Some(coords), ..Default::default()
        };
        let offers = vec![
            offer(1679.83, 79.90, (48.14, 11.58), 1), // München: zu weit, Versand bleibt
            offer(1699.00, 79.90, (52.40, 13.06), 1), // Potsdam (~27 km), vorrätig: Abholung
            offer(1650.00, 79.90, (52.50, 13.30), 0), // Berlin, aber nicht im Markt vorrätig
        ];
        let out = apply_pickup(offers.clone(), 50, Some(home));
        assert_eq!((out[0].total_price, out[0].pickup), (1699.0, true));
        assert!(out.iter().filter(|o| !o.pickup).all(|o| o.total_price > o.price));
        assert_eq!(out[0].distance_km, Some(27));
        // aus oder ohne PLZ: unverändert
        assert_eq!(apply_pickup(offers.clone(), 0, Some(home)), offers);
        assert_eq!(apply_pickup(offers.clone(), 50, None), offers);
    }
}
