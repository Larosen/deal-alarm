//! Prüft alle Watches, vergleicht mit dem Wunschpreis und löst Dealalarme aus.

use crate::activity::{self, ScanReporter};
use crate::model::{CheckError, HistoryEntry, ShopResult, StoreState};
use crate::notifier;
use crate::shops::{self, Source};
use crate::storage::{Settings, Storage, Watch, MAX_INTERVAL_MINUTES};
use crate::util::{format_price, now_iso};
use rand::RngExt;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// Ermittelt, ob ein Alarm fällig ist, und ergänzt den Alarmstatus im Ergebnis.
pub fn evaluate(watch: &Watch, result: &mut ShopResult, previous: Option<&ShopResult>) -> bool {
    let default = ShopResult::default();
    let previous = previous.unwrap_or(&default);
    if result.error.is_some() {
        // Fehler setzen den Alarmstatus nicht zurück, sonst käme nach jedem Aussetzer ein neuer Alarm
        result.alerted = previous.alerted;
        result.alert_price = previous.alert_price;
        result.alerted_offers = previous.alerted_offers.clone();
        return false;
    }
    let target = watch.target_price;
    let is_deal = matches!(result.price, Some(price) if target > 0.0 && price <= target);
    result.is_deal = is_deal;
    if !is_deal {
        result.alerted = false;
        result.alert_price = None;
        // gemeldete Einzelangebote merken: taucht dasselbe Angebot wieder auf, kommt kein zweiter Alarm
        result.alerted_offers = previous.alerted_offers.clone();
        return false;
    }
    let price = result.price.unwrap();
    // Marktplatz (eBay): jedes Angebot ist ein Einzelstück – ein anderes Angebot meldet sich auch zum gleichen Preis
    if let Some(offer) = result.offer_id.clone() {
        let mut known = previous.alerted_offers.clone();
        let fresh = !known.contains(&offer);
        let cheaper = previous.alerted && previous.alert_price.is_some_and(|last| price < last - 0.005);
        if fresh {
            known.push(offer);
            let excess = known.len().saturating_sub(crate::model::ALERTED_OFFERS_MAX);
            known.drain(..excess);
        }
        result.alerted_offers = known;
        result.alerted = true;
        let should_alert = fresh || cheaper;
        result.alert_price = Some(match previous.alert_price {
            Some(last) if !should_alert => last,
            _ => price,
        });
        return should_alert;
    }
    let last_alert = if previous.alerted { previous.alert_price } else { None };
    let should_alert = last_alert.is_none_or(|last| price < last - 0.005);
    result.alerted = true;
    result.alert_price = Some(if should_alert { price } else { last_alert.unwrap() });
    should_alert
}

/// Link auf die Oberfläche (aus „Adresse der Oberfläche“), optional direkt zu einem Gerät.
pub fn app_link(settings: &Settings, watch_id: Option<&str>) -> Option<String> {
    let base = settings.public_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return None;
    }
    Some(match watch_id {
        Some(id) => format!("{base}/#geraet={id}"),
        None => format!("{base}/"),
    })
}

/// Titel und Text des Dealalarms: Preis, Ersparnis zum Wunschpreis, Fundort und Vergleich mit den anderen Shops.
pub fn deal_text(watch: &Watch, shop: &str, label: &str, result: &ShopResult, settings: &Settings, labels: &dyn Fn(&str) -> String) -> (String, String) {
    let name = if !watch.name.is_empty() { watch.name.as_str() } else if !result.title.is_empty() { result.title.as_str() } else { "Gerät" };
    let price = result.price.unwrap_or(0.0);
    let title = format!("{name}: {} bei {label}", format_price(price));
    let mut lines = Vec::new();
    let saved = watch.target_price - price;
    if saved >= 0.005 {
        let percent = if watch.target_price > 0.0 { saved / watch.target_price * 100.0 } else { 0.0 };
        lines.push(format!(
            "{} ({} %) unter deinem Wunschpreis von {}",
            format_price(saved),
            format!("{percent:.1}").replace('.', ","),
            format_price(watch.target_price)
        ));
    } else {
        lines.push(format!("Genau dein Wunschpreis von {}", format_price(watch.target_price)));
    }
    if !result.title.is_empty() && result.title != name {
        lines.push(result.title.clone());
    }
    if !result.detail.trim().is_empty() {
        lines.push(result.detail.trim().to_string());
    }
    // Vergleich mit dem nächstbesten aktuellen Preis der anderen Shops
    let next = watch
        .results
        .iter()
        .filter(|(id, _)| id.as_str() != shop)
        .filter_map(|(id, r)| current_price(watch, settings, id, r).map(|p| (p, id.as_str())))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match next {
        Some((other, id)) if other > price + 0.005 => {
            lines.push(format!("Nächstbester Shop: {} für {} ({} mehr)", labels(id), format_price(other), format_price(other - price)));
        }
        Some((other, id)) if other < price - 0.005 => {
            lines.push(format!("Noch günstiger: {} für {}", labels(id), format_price(other)));
        }
        _ => {}
    }
    (title, lines.join("\n"))
}

async fn notify_deal(
    client: &reqwest::Client,
    settings: &Settings,
    watch: &Watch,
    shop: &str,
    label: &str,
    result: &ShopResult,
) -> Result<String, String> {
    let labels = |id: &str| shops::get(id).map_or_else(|| id.to_string(), |s| s.label().to_string());
    let (title, message) = deal_text(watch, shop, label, result, settings, &labels);
    notifier::send(
        client,
        settings,
        notifier::Message {
            title: &title,
            message: &message,
            click: Some(&result.url),
            tags: &["rotating_light", "moneybag"],
            app_link: app_link(settings, Some(&watch.id)),
        },
    )
    .await
}

/// Abgelaufene Push-Anmeldungen (vom letzten Versand gemeldet) aus den Einstellungen entfernen.
pub fn remove_expired_push(storage: &Storage) {
    let removed = storage.remove_push(&crate::push::take_expired());
    if removed > 0 {
        crate::warn!("Push: {removed} abgelaufene Anmeldung(en) entfernt");
    }
}

/// Nach so vielen Fehlern in Folge (über alle Geräte) gilt eine Quelle als gestört.
pub const HEALTH_THRESHOLD: u32 = 3;

/// Zustand je Quelle: (Fehler in Folge, Warnung schon verschickt)
static HEALTH: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, (u32, bool)>>> = std::sync::OnceLock::new();

/// Merkt sich Erfolg/Fehler einer Quelle. Liefert `true`, wenn jetzt (einmalig) gewarnt werden soll.
///
/// Gezählt werden nur „echte“ Fehler (Seite nicht lesbar, unerwartete Antwort) – keine Drosselung
/// und kein „Produkt nicht gefunden“. Ein Erfolg setzt den Zähler zurück.
pub fn record_health(shop: &str, failed: bool) -> bool {
    let mut map = HEALTH.get_or_init(Default::default).lock().unwrap();
    let entry = map.entry(shop.to_string()).or_insert((0, false));
    if !failed {
        *entry = (0, false);
        return false;
    }
    entry.0 += 1;
    if entry.0 >= HEALTH_THRESHOLD && !entry.1 {
        entry.1 = true;
        return true;
    }
    false
}

/// Prüft ein Gerät bei einer Quelle, speichert das Ergebnis und löst ggf. den Dealalarm aus.
pub async fn check_shop(
    storage: &Arc<Storage>,
    client: &reqwest::Client,
    source: &Arc<dyn Source>,
    mut watch: Watch,
    settings: &Settings,
) -> ShopResult {
    let (shop, label) = (source.id(), source.label());
    let name = if watch.name.is_empty() { "Gerät".to_string() } else { watch.name.clone() };
    let previous = watch.results.get(shop).cloned();
    let store_state = watch.store_prices.get(shop).cloned().unwrap_or_default();
    let mut reporter = {
        let (storage, id) = (storage.clone(), watch.id.clone());
        ScanReporter::new(shop, label, &name, Some(Box::new(move |state| storage.save_store_state(&id, shop, state))))
    };
    let started = Instant::now();
    crate::info!("{label} · {name}: Prüfung gestartet");

    let mut new_state: Option<StoreState> = None;
    let mut health_error: Option<String> = None;
    let mut result = match source.check(&watch, settings, store_state, &mut reporter).await {
        Ok((result, state)) => {
            record_health(shop, false);
            new_state = Some(state);
            result
        }
        Err(CheckError::Lookup { message, suggestion }) => {
            // Produkt nicht (eindeutig) gefunden: alte Filialpreise gehören evtl. zu einem anderen Produkt
            crate::warn!("{label} · {name}: {message}");
            new_state = Some(StoreState::default());
            ShopResult { suggestion, ..ShopResult::error(message) }
        }
        Err(CheckError::RateLimited(message)) if previous.as_ref().is_some_and(|p| p.error.is_none() && p.price.is_some()) => {
            // Gesperrt, aber ein gültiger Preis liegt vor: diesen mit seinem Zeitstempel weiter zeigen (Prüfbericht B7).
            // Kein neuer Verlaufseintrag und kein Alarm aus dem alten Preis.
            crate::warn!("{label} · {name}: {message} – letzter Preis bleibt stehen");
            let kept = ShopResult { blocked: Some(message), ..previous.clone().unwrap_or_default() };
            storage.save_result(&watch.id, shop, kept.clone(), None, None);
            return kept;
        }
        Err(error) => {
            // einzelne Shopfehler sollen den Lauf nicht abbrechen; bisher Gesammeltes bleibt erhalten
            crate::warn!("{label} · {name}: Fehler – {error}");
            if matches!(error, CheckError::Other(_)) && record_health(shop, true) {
                health_error = Some(error.message().to_string());
            }
            let blocked = matches!(error, CheckError::RateLimited(_)).then(|| error.message().to_string());
            ShopResult { blocked, ..ShopResult::error(error.message()) }
        }
    };
    result.checked_at = now_iso();

    if let Some(error) = health_error {
        let message = format!(
            "Die letzten {HEALTH_THRESHOLD} Prüfungen bei {label} sind fehlgeschlagen. Vermutlich hat {label} den Seitenaufbau \
             geändert. Letzter Fehler: {error}\nTipp: Mit DEBUG_CAPTURE=1 speichert der Deal-Alarm die Antworten zur Analyse."
        );
        let sent = notifier::send(
            client,
            settings,
            notifier::Message { title: &format!("Deal-Alarm: {label} gestört"), message: &message, click: None, tags: &["warning"], app_link: app_link(settings, None) },
        )
        .await;
        remove_expired_push(storage);
        match sent {
            Ok(_) => crate::warn!("{label}: Störungsmeldung verschickt"),
            Err(e) => crate::error!("{label}: Störungsmeldung nicht verschickt – {e}"),
        }
    }

    // „Alle Varianten“: Preis von einer anderen Variante der Modellreihe – in der Anzeige und im Alarm nennen
    if result.error.is_none() && !result.detail.contains("Variante ") {
        if let Some(note) = shops::family::variant_note(&watch.family, &watch.name, &result.title, &result.url) {
            result.detail = if result.detail.is_empty() { note } else { format!("{note} · {}", result.detail) };
        }
    }

    if !result.ean.is_empty() && watch.ean.is_empty() {
        watch.ean = result.ean.clone();
        storage.set_ean(&watch.id, &result.ean);
    }

    if evaluate(&watch, &mut result, previous.as_ref()) {
        let sent = notify_deal(client, settings, &watch, shop, label, &result).await;
        remove_expired_push(storage);
        match sent {
            Ok(message_id) => {
                result.notified_at = Some(result.checked_at.clone());
                crate::info!("{label} · {name}: Dealalarm gesendet ({:.2} €, {message_id})", result.price.unwrap_or(0.0));
            }
            Err(error) => {
                crate::error!("{label} · {name}: Benachrichtigung fehlgeschlagen – {error}");
                result.notify_error = Some(error);
                // Beim nächsten Lauf erneut versuchen
                result.alerted = false;
                result.alert_price = None;
                if let Some(offer) = &result.offer_id {
                    result.alerted_offers.retain(|o| o != offer);
                }
            }
        }
    }
    // eBay & Co.: weder Verlauf noch Filialstatus speichern (Lizenz), nur das Ergebnis im Arbeitsspeicher
    let keeps = source.keeps_offers();
    let history = result.price.filter(|_| keeps).map(|price| HistoryEntry { time: result.checked_at.clone(), shop: shop.to_string(), price });
    storage.save_result(&watch.id, shop, result.clone(), history, new_state.filter(|_| keeps));

    if result.error.is_none() {
        let minutes = started.elapsed().as_secs_f64() / 60.0;
        let price = result.price.map_or("kein Angebot".to_string(), |p| format!("{p:.2} €"));
        let throttled = result.scan.as_ref().is_some_and(|s| s.aborted);
        crate::info!(
            "{label} · {name}: fertig nach {minutes:.1} Min. – {price} ({}){}",
            result.detail,
            if throttled { " · gedrosselt, Rest folgt im nächsten Lauf" } else { "" }
        );
    }
    result
}

#[derive(Default)]
struct WorkerState {
    queue: VecDeque<String>,
    current: Option<String>,
    /// Geräte, die in diesem Lauf nach einer Sperre schon einmal neu eingereiht wurden
    retried: std::collections::HashSet<String>,
}

/// Warteschlange einer Quelle – unabhängig von den anderen Quellen.
///
/// So muss expert nicht warten, bis der langsame Euronics-Scan fertig ist, und
/// ein neu angelegtes Gerät wird sofort bei jeder Quelle eingereiht.
struct Worker {
    state: Mutex<WorkerState>,
    wake: Notify,
}

impl Worker {
    fn enqueue(&self, watch_id: &str, front: bool) {
        let mut s = self.state.lock().unwrap();
        if s.current.as_deref() == Some(watch_id) {
            return;
        }
        if let Some(pos) = s.queue.iter().position(|id| id == watch_id) {
            if front && pos > 0 {
                let id = s.queue.remove(pos).unwrap();
                s.queue.push_front(id);
            }
            return;
        }
        if front {
            s.queue.push_front(watch_id.to_string());
        } else {
            s.queue.push_back(watch_id.to_string());
        }
        drop(s);
        self.wake.notify_one();
    }

    fn busy(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.current.is_some() || !s.queue.is_empty()
    }
}

pub struct Engine {
    storage: Arc<Storage>,
    client: reqwest::Client,
    sources: Vec<Arc<dyn Source>>,
    workers: HashMap<&'static str, Arc<Worker>>,
}

impl Engine {
    /// Engine mit allen registrierten Quellen.
    pub fn new(storage: Arc<Storage>) -> Arc<Self> {
        Self::with_sources(storage, shops::all().to_vec())
    }

    pub fn with_sources(storage: Arc<Storage>, sources: Vec<Arc<dyn Source>>) -> Arc<Self> {
        let workers = sources
            .iter()
            .map(|s| (s.id(), Arc::new(Worker { state: Default::default(), wake: Notify::new() })))
            .collect();
        Arc::new(Engine { storage, client: reqwest::Client::new(), sources, workers })
    }

    /// Startet je Quelle einen Arbeiter (Hintergrundaufgabe).
    pub fn start_workers(self: &Arc<Self>) {
        for source in &self.sources {
            let (engine, source) = (self.clone(), source.clone());
            let worker = self.workers[source.id()].clone();
            tokio::spawn(async move {
                loop {
                    let id = loop {
                        // Erst eintragen, dann prüfen – so gibt es keinen Moment, in dem das Gerät weder wartet noch läuft
                        let next = {
                            let mut s = worker.state.lock().unwrap();
                            let next = s.queue.pop_front();
                            s.current = next.clone();
                            next
                        };
                        match next {
                            Some(id) => break id,
                            None => worker.wake.notified().await,
                        }
                    };
                    let run = {
                        let (engine, source) = (engine.clone(), source.clone());
                        let id = id.clone();
                        tokio::spawn(async move { engine.run_one(&source, &id).await })
                    };
                    let blocked = match run.await {
                        Ok(blocked) => blocked,
                        Err(error) => {
                            crate::error!("{}: Prüfung abgebrochen ({error})", source.label());
                            false
                        }
                    };
                    activity::clear_progress(source.id());
                    {
                        let mut s = worker.state.lock().unwrap();
                        s.current = None;
                        // Gesperrt: einmal je Lauf ans Ende der Warteschlange – bis dahin hat sich der Shop oft beruhigt
                        if blocked && !s.queue.contains(&id) && s.retried.insert(id.clone()) {
                            crate::info!("{}: Gerät wird später in diesem Lauf erneut geprüft", source.label());
                            s.queue.push_back(id.clone());
                        }
                        if s.queue.is_empty() {
                            s.retried.clear();
                        }
                    }
                    engine.finish_if_idle();
                }
            });
        }
    }

    /// Prüft ein Gerät bei einer Quelle; `true`, wenn die Quelle gesperrt/gedrosselt hat.
    async fn run_one(&self, source: &Arc<dyn Source>, id: &str) -> bool {
        let Some(watch) = self.storage.get_watch(id) else { return false };
        let settings = self.storage.get_settings();
        if !source.is_active(&watch) || !settings.source_on(source.id()) || !source.ready(&settings) {
            return false;
        }
        activity::set_progress(
            source.id(),
            json!({"watch_id": watch.id, "watch_name": watch.name, "started": now_iso(), "done": 0, "planned": Value::Null}),
        );
        let result = check_shop(&self.storage, &self.client, source, watch, &settings).await;
        result.blocked.is_some()
    }

    fn finish_if_idle(&self) {
        if !self.is_running() {
            self.storage.update_scheduler(|s| s.last_end = Some(now_iso()));
            crate::info!("Alle Prüfungen abgeschlossen");
        }
    }

    /// Reiht alle aktiven Geräte (oder ein bestimmtes, dann vorne) bei jeder Quelle ein.
    /// Geräte nahe am Wunschpreis kommen zuerst dran.
    pub fn run_all(&self, watch_id: Option<&str>) -> bool {
        let mut watches: Vec<Watch> = self
            .storage
            .list_watches()
            .into_iter()
            .filter(|w| watch_id.map_or(w.enabled, |id| w.id == id))
            .collect();
        sort_by_gap(&mut watches, &self.storage.get_settings());
        self.enqueue_all(&watches, watch_id.is_some(), true, "Prüfung eingereiht", &|_| true)
    }

    /// Lauf nach dem gemeinsamen Zeitplan: Quellen mit eigenem Takt (eBay) laufen separat.
    pub fn run_scheduled(&self) -> bool {
        let settings = self.storage.get_settings();
        let mut watches: Vec<Watch> = self.storage.list_watches().into_iter().filter(|w| w.enabled).collect();
        sort_by_gap(&mut watches, &settings);
        self.enqueue_all(&watches, false, true, "Prüfung eingereiht", &|s| s.own_interval_minutes(&settings).is_none())
    }

    /// Eigener Takt einer Quelle: alle aktiven Geräte nur bei dieser Quelle einreihen.
    pub fn run_source(&self, id: &str) -> bool {
        let watches: Vec<Watch> = self.storage.list_watches().into_iter().filter(|w| w.enabled).collect();
        self.enqueue_all(&watches, false, false, &format!("{id}: Prüfung im eigenen Takt"), &|s| s.id() == id)
    }

    /// Quellen mit eigenem Takt (Kennung, Minuten) nach aktuellen Einstellungen.
    pub fn own_intervals(&self) -> Vec<(&'static str, i64)> {
        let settings = self.storage.get_settings();
        self.sources.iter().filter_map(|s| Some((s.id(), s.own_interval_minutes(&settings)?))).collect()
    }

    /// Zusatzprüfung: nur Geräte, deren bester Preis höchstens `percent` Prozent über dem Wunschpreis liegt
    /// (oder darunter). Mit der Schnellprüfung kostet das nur wenige Anfragen je Gerät.
    pub fn run_near(&self, percent: f64) -> bool {
        let settings = self.storage.get_settings();
        let mut watches: Vec<Watch> = self
            .storage
            .list_watches()
            .into_iter()
            .filter(|w| w.enabled && wish_gap(w, &settings).is_some_and(|g| g <= percent / 100.0))
            .collect();
        sort_by_gap(&mut watches, &settings);
        self.enqueue_all(&watches, false, false, "Zusatzprüfung nahe am Wunschpreis", &|s| s.own_interval_minutes(&settings).is_none())
    }

    /// `full`: eine vollständige Prüfung (zählt als „letzter Lauf“); Zusatzprüfungen ändern den Zeitstempel nicht.
    fn enqueue_all(&self, watches: &[Watch], front: bool, full: bool, what: &str, include: &dyn Fn(&dyn Source) -> bool) -> bool {
        let settings = self.storage.get_settings();
        // Quellen unter „ganz aus“ oder ohne Einrichtung (eBay ohne Schlüssel) werden gar nicht erst eingereiht
        let sources: Vec<&Arc<dyn Source>> = self.sources.iter().filter(|s| settings.source_on(s.id()) && s.ready(&settings) && include(s.as_ref())).collect();
        if watches.is_empty() || sources.is_empty() {
            return false;
        }
        if full {
            self.storage.update_scheduler(|s| s.last_start = Some(now_iso()));
        }
        for source in sources {
            // vorne einreihen in umgekehrter Reihenfolge, damit die Sortierung erhalten bleibt
            let ordered: Vec<&Watch> = if front { watches.iter().rev().collect() } else { watches.iter().collect() };
            for watch in ordered {
                self.workers[source.id()].enqueue(&watch.id, front);
            }
        }
        crate::info!(
            "{what}: {}",
            watches.iter().map(|w| if w.name.is_empty() { w.id.as_str() } else { w.name.as_str() }).collect::<Vec<_>>().join(", ")
        );
        true
    }

    pub fn is_running(&self) -> bool {
        self.workers.values().any(|w| w.busy())
    }

    /// Was gerade geprüft wird und was wartet – pro Quelle.
    pub fn status(&self) -> Value {
        let mut out = serde_json::Map::new();
        for source in &self.sources {
            let s = self.workers[source.id()].state.lock().unwrap();
            out.insert(
                source.id().to_string(),
                json!({"label": source.label(), "current": s.current, "queue": s.queue,
                       "progress": activity::progress(source.id())}),
            );
        }
        Value::Object(out)
    }
}

/// Abstand des besten aktuellen Preises zum Wunschpreis als Anteil (0.05 = 5 % darüber, negativ = darunter).
/// Zählt nur Shops, die eingeschaltet sind (insgesamt und beim Gerät), und Preise, die noch gelten.
/// `None` ohne Wunschpreis oder ohne bekannten Preis.
pub fn wish_gap(watch: &Watch, settings: &Settings) -> Option<f64> {
    if watch.target_price <= 0.0 {
        return None;
    }
    let best = watch
        .results
        .iter()
        .filter_map(|(shop, r)| current_price(watch, settings, shop, r))
        .min_by(|a, b| a.total_cmp(b))?;
    Some(best / watch.target_price - 1.0)
}

/// Preis eines Shops, der noch zählt: Shop eingeschaltet (insgesamt und beim Gerät), ohne Fehler, verfügbar
/// und nicht älter als das Höchstalter der Preise.
fn current_price(watch: &Watch, settings: &Settings, shop: &str, r: &ShopResult) -> Option<f64> {
    let max_age = settings.price_max_age_hours.max(1) as f64;
    // Marktplatz-Angebote ohne dauerhafte Speicherung (eBay) zählen nicht für Bestpreis und Wunschpreis-Abstand
    if shops::get(shop).is_some_and(|s| !s.keeps_offers()) {
        return None;
    }
    let on = settings.source_on(shop) && watch.source(shop).enabled;
    let fresh = r.checked_at.is_empty() || crate::util::age_hours(&r.checked_at) <= max_age;
    r.price.filter(|_| on && fresh && r.error.is_none() && r.available)
}

/// Nächste am Wunschpreis zuerst; Geräte ohne bekannten Preis am Ende (Reihenfolge sonst unverändert).
fn sort_by_gap(watches: &mut [Watch], settings: &Settings) {
    watches.sort_by(|a, b| match (wish_gap(a, settings), wish_gap(b, settings)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
}

/// Startet die Prüfung zyklisch (Standard: alle 120 Minuten ± Zufallsanteil) und prüft Geräte nahe am
/// Wunschpreis zusätzlich öfter.
pub struct Scheduler {
    wake: Notify,
}

impl Scheduler {
    pub fn new() -> Arc<Self> {
        Arc::new(Scheduler { wake: Notify::new() })
    }

    /// Nach Änderung der Einstellungen den nächsten Termin neu berechnen.
    pub fn reschedule(&self) {
        self.wake.notify_one();
    }

    pub fn next_delay(settings: &Settings) -> f64 {
        let interval = (settings.interval_minutes.min(MAX_INTERVAL_MINUTES) as f64).max(15.0);
        let jitter = (settings.jitter_minutes as f64).max(0.0).min(interval / 2.0);
        let offset = if jitter > 0.0 { rand::rng().random_range(-jitter..=jitter) } else { 0.0 };
        (interval + offset) * 60.0
    }

    fn set_deadline(storage: &Storage, base: f64) -> f64 {
        let settings = storage.get_settings();
        let deadline = base + Self::next_delay(&settings);
        let next_run = crate::util::iso_from_epoch(deadline);
        storage.update_scheduler(|s| s.next_run = Some(next_run.clone()));
        if settings.scheduler_enabled {
            crate::info!("Nächster automatischer Lauf: {next_run}");
        }
        deadline
    }

    /// Nächster Termin der Zusatzprüfung (Geräte nahe am Wunschpreis), `None` = aus.
    fn near_deadline(storage: &Storage, base: f64) -> Option<f64> {
        let settings = storage.get_settings();
        (settings.near_interval_minutes > 0).then(|| base + (settings.near_interval_minutes.clamp(15, MAX_INTERVAL_MINUTES) as f64) * 60.0)
    }

    /// Eigener Takt je Quelle (eBay): unabhängig vom gemeinsamen Zeitplan, Takt wird jedes Mal neu gelesen.
    fn start_own_intervals(engine: &Arc<Engine>, storage: &Arc<Storage>) {
        for (id, _) in engine.own_intervals() {
            let (engine, storage) = (engine.clone(), storage.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(90)).await;
                loop {
                    if storage.get_settings().scheduler_enabled {
                        engine.run_source(id);
                    }
                    let minutes = engine.own_intervals().into_iter().find(|(s, _)| *s == id).map_or(30, |(_, m)| m);
                    tokio::time::sleep(Duration::from_secs(minutes.max(15) as u64 * 60)).await;
                }
            });
        }
    }

    pub fn start(self: &Arc<Self>, engine: Arc<Engine>, storage: Arc<Storage>) {
        Self::start_own_intervals(&engine, &storage);
        let this = self.clone();
        tokio::spawn(async move {
            let epoch = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
            let mut last_run: Option<f64> = None;
            let mut deadline = epoch() + 30.0; // kurz nach dem Start einmal prüfen
            let mut near = Self::near_deadline(&storage, epoch());
            let mut near_minutes = storage.get_settings().near_interval_minutes;
            loop {
                let now = epoch();
                let next = near.map_or(deadline, |n| n.min(deadline));
                if next > now {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs_f64(next - now)) => {}
                        _ = this.wake.notified() => {
                            if let Some(last) = last_run {
                                deadline = Self::set_deadline(&storage, last);
                            }
                            // Zusatztakt nur neu planen, wenn er sich geändert hat – sonst würde jedes
                            // Speichern der Einstellungen ihn nach hinten schieben
                            let minutes = storage.get_settings().near_interval_minutes;
                            if minutes != near_minutes || near.is_none() {
                                near_minutes = minutes;
                                near = Self::near_deadline(&storage, epoch());
                            }
                        }
                    }
                    continue;
                }
                let settings = storage.get_settings();
                if deadline <= now {
                    last_run = Some(now);
                    if settings.scheduler_enabled {
                        engine.run_scheduled();
                    }
                    deadline = Self::set_deadline(&storage, now);
                    // die volle Prüfung deckt die nahen Geräte mit ab
                    near = Self::near_deadline(&storage, now);
                } else {
                    // Zusatzprüfung nur, wenn gerade nichts läuft – sonst wären die Geräte ohnehin dran
                    if settings.scheduler_enabled && !engine.is_running() {
                        engine.run_near(settings.near_wish_percent.max(0) as f64);
                    }
                    near = Self::near_deadline(&storage, now);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Offer, Stats};
    use crate::shops::OptionDef;
    use crate::storage::SourceConfig;
    use async_trait::async_trait;

    fn watch(target: f64) -> Watch {
        Watch { target_price: target, ..Default::default() }
    }

    fn priced(price: Option<f64>) -> ShopResult {
        ShopResult { price, available: price.is_some(), ..Default::default() }
    }

    #[test]
    fn marketplace_alarm_is_per_offer() {
        let w = watch(200.0);
        let offer = |id: &str, price: f64| ShopResult { offer_id: Some(id.into()), ..priced(Some(price)) };
        let mut first = offer("A", 180.0);
        assert!(evaluate(&w, &mut first, None), "neues Angebot");
        let mut same = offer("A", 180.0);
        assert!(!evaluate(&w, &mut same, Some(&first)), "dasselbe Angebot nur einmal");
        let mut other = offer("B", 180.0);
        assert!(evaluate(&w, &mut other, Some(&same)), "anderes Angebot zum gleichen Preis meldet sich");
        assert_eq!(other.alerted_offers, ["A", "B"]);
        // Kein Deal mehr: gemeldete Angebote bleiben gemerkt, dasselbe Angebot kommt nicht doppelt
        let mut gone = offer("C", 250.0);
        assert!(!evaluate(&w, &mut gone, Some(&other)));
        let mut back = offer("A", 180.0);
        assert!(!evaluate(&w, &mut back, Some(&gone)));
        // eBay zählt nicht für Bestpreis und Wunschpreis-Abstand
        let mut with_ebay = watch(200.0);
        with_ebay.results.insert("ebay".into(), back);
        with_ebay.sources.insert("ebay".into(), SourceConfig { enabled: true, ..Default::default() });
        assert!(wish_gap(&with_ebay, &Settings::default()).is_none());
    }

    #[test]
    fn wish_gap_and_order_put_closest_devices_first() {
        let mut near = Watch { id: "near".into(), ..watch(1000.0) };
        near.results.insert("a".into(), priced(Some(1040.0)));
        near.results.insert("b".into(), ShopResult { error: Some("x".into()), ..priced(Some(900.0)) }); // Fehler zählt nicht
        let mut far = Watch { id: "far".into(), ..watch(1000.0) };
        far.results.insert("a".into(), priced(Some(1400.0)));
        let mut deal = Watch { id: "deal".into(), ..watch(1000.0) };
        deal.results.insert("a".into(), priced(Some(950.0)));
        let unknown = Watch { id: "unknown".into(), ..watch(1000.0) };
        let settings = Settings::default();
        for w in [&mut near, &mut far, &mut deal] {
            for shop in ["a", "b"] {
                w.sources.insert(shop.into(), SourceConfig { enabled: true, ..Default::default() });
            }
        }
        assert!((wish_gap(&near, &settings).unwrap() - 0.04).abs() < 1e-9);
        assert!(wish_gap(&unknown, &settings).is_none());
        // Shop insgesamt aus: zählt nicht mehr
        let off = Settings { disabled_sources: vec!["a".into()], ..Settings::default() };
        assert!(wish_gap(&deal, &off).is_none());
        let mut list = vec![unknown, far, near, deal];
        sort_by_gap(&mut list, &settings);
        assert_eq!(list.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["deal", "near", "far", "unknown"]);
    }

    #[test]
    fn deal_text_names_savings_place_and_next_best_shop() {
        let mut w = Watch { name: "Samsung S94H 65\"".into(), id: "w1".into(), ..watch(1400.0) };
        w.results.insert("euronics".into(), priced(Some(1679.0)));
        w.results.insert("amazon".into(), ShopResult { error: Some("gesperrt".into()), ..priced(Some(999.0)) });
        for shop in ["euronics", "amazon"] {
            w.sources.insert(shop.into(), SourceConfig { enabled: true, ..Default::default() });
        }
        let result = ShopResult { detail: "THEINER Vilshofen, versandfähig".into(), title: "Samsung GQ65S94HAEXZG".into(), ..priced(Some(1379.0)) };
        let labels = |id: &str| if id == "euronics" { "Euronics".to_string() } else { id.to_string() };
        let (title, text) = deal_text(&w, "expert", "expert", &result, &Settings::default(), &labels);
        assert_eq!(title, "Samsung S94H 65\": 1.379,00 € bei expert");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "21,00 € (1,5 %) unter deinem Wunschpreis von 1.400,00 €");
        assert_eq!(lines[1], "Samsung GQ65S94HAEXZG");
        assert_eq!(lines[2], "THEINER Vilshofen, versandfähig");
        // Amazon mit Fehler zählt nicht für den Vergleich
        assert_eq!(lines[3], "Nächstbester Shop: Euronics für 1.679,00 € (300,00 € mehr)");

        // genau der Wunschpreis, kein anderer Shop
        let (_, text) = deal_text(&watch(500.0), "expert", "expert", &priced(Some(500.0)), &Settings::default(), &labels);
        assert_eq!(text, "Genau dein Wunschpreis von 500,00 €");
    }

    #[test]
    fn deal_text_ignores_disabled_and_stale_shops() {
        let labels = |id: &str| id.to_string();
        let result = priced(Some(1379.0));
        let enabled = SourceConfig { enabled: true, ..Default::default() };
        let mut w = Watch { name: "TV".into(), ..watch(1400.0) };
        for shop in ["idealo", "amazon", "euronics"] {
            w.sources.insert(shop.into(), enabled.clone());
        }
        // idealo insgesamt ausgeschaltet, Amazon am Gerät abgewählt, Euronics-Preis von vorgestern
        w.sources.insert("amazon".into(), SourceConfig { enabled: false, ..Default::default() });
        w.results.insert("idealo".into(), ShopResult { checked_at: now_iso(), ..priced(Some(999.0)) });
        w.results.insert("amazon".into(), ShopResult { checked_at: now_iso(), ..priced(Some(1099.0)) });
        let old = (chrono::Local::now() - chrono::Duration::hours(48)).to_rfc3339();
        w.results.insert("euronics".into(), ShopResult { checked_at: old, ..priced(Some(1199.0)) });
        let settings = Settings { disabled_sources: vec!["idealo".into()], ..Settings::default() };
        let (_, text) = deal_text(&w, "expert", "expert", &result, &settings, &labels);
        assert!(!text.contains("günstiger") && !text.contains("Nächstbester"), "{text}");
        // ein eingeschalteter Shop mit aktuellem Preis wird weiter genannt
        w.results.insert("euronics".into(), ShopResult { checked_at: now_iso(), ..priced(Some(1199.0)) });
        let (_, text) = deal_text(&w, "expert", "expert", &result, &settings, &labels);
        assert!(text.ends_with("Noch günstiger: euronics für 1.199,00 €"), "{text}");
    }

    #[test]
    fn app_link_only_with_public_url() {
        let mut s = Settings::default();
        assert_eq!(app_link(&s, Some("w1")), None);
        s.public_url = "https://deals.example.org/".into();
        assert_eq!(app_link(&s, Some("w1")).unwrap(), "https://deals.example.org/#geraet=w1");
        assert_eq!(app_link(&s, None).unwrap(), "https://deals.example.org/");
    }

    #[test]
    fn alarm_only_once_until_price_drops_or_resets() {
        let w = watch(100.0);
        let mut first = priced(Some(95.0));
        assert!(evaluate(&w, &mut first, None));
        let mut same = priced(Some(95.0));
        assert!(!evaluate(&w, &mut same, Some(&first)));
        assert!(same.alerted && same.alert_price == Some(95.0));
        let mut cheaper = priced(Some(90.0));
        assert!(evaluate(&w, &mut cheaper, Some(&same)));
        let mut slightly_higher = priced(Some(97.0));
        assert!(!evaluate(&w, &mut slightly_higher, Some(&cheaper)));
        assert_eq!(slightly_higher.alert_price, Some(90.0));
        let mut over = priced(Some(130.0));
        assert!(!evaluate(&w, &mut over, Some(&cheaper)));
        assert!(!over.alerted && !over.is_deal);
        let mut again = priced(Some(99.0));
        assert!(evaluate(&w, &mut again, Some(&over)));
    }

    #[test]
    fn errors_keep_alarm_state_and_unavailable_is_no_deal() {
        let w = watch(100.0);
        let previous = ShopResult { alerted: true, alert_price: Some(80.0), ..Default::default() };
        let mut error = ShopResult::error("kaputt");
        assert!(!evaluate(&w, &mut error, Some(&previous)));
        assert!(error.alerted && error.alert_price == Some(80.0));
        let mut none = priced(None);
        assert!(!evaluate(&w, &mut none, None));
        let mut no_target = priced(Some(1.0));
        assert!(!evaluate(&watch(0.0), &mut no_target, None));
    }

    #[test]
    fn schedule_respects_minimum_and_jitter() {
        let mut settings = Settings { interval_minutes: 5, jitter_minutes: 0, ..Default::default() };
        assert_eq!(Scheduler::next_delay(&settings), 15.0 * 60.0);
        settings.interval_minutes = 120;
        settings.jitter_minutes = 10;
        for _ in 0..50 {
            let d = Scheduler::next_delay(&settings) / 60.0;
            assert!((110.0..=130.0).contains(&d), "{d}");
        }
        settings.jitter_minutes = 500; // höchstens die Hälfte des Intervalls
        for _ in 0..50 {
            let d = Scheduler::next_delay(&settings) / 60.0;
            assert!((60.0..=180.0).contains(&d), "{d}");
        }
    }

    #[test]
    fn huge_intervals_do_not_overflow_the_timer() {
        // „1e30“ in den Einstellungen wird zu i64::MAX – der Zeitplan darf daran nicht abstürzen
        let settings = Settings { interval_minutes: i64::MAX, jitter_minutes: i64::MAX, near_interval_minutes: i64::MAX, ..Default::default() };
        assert!(Duration::try_from_secs_f64(Scheduler::next_delay(&settings)).is_ok());
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        storage.set_settings(settings);
        let near = Scheduler::near_deadline(&storage, 0.0).unwrap();
        assert!(Duration::try_from_secs_f64(near).is_ok());
        let deadline = Scheduler::set_deadline(&storage, 0.0);
        assert!(Duration::try_from_secs_f64(deadline).is_ok());
        assert!(!storage.get_scheduler().next_run.unwrap().is_empty(), "nächster Lauf bleibt lesbar");
    }

    /// Eine Quelle, die nach Belieben antwortet (nur für Tests).
    struct Fake {
        id: &'static str,
        delay_ms: u64,
        price: Option<f64>,
    }

    #[async_trait]
    impl Source for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn label(&self) -> &'static str {
            "Fake"
        }
        fn query_label(&self) -> &'static str {
            ""
        }
        fn query_placeholder(&self) -> &'static str {
            ""
        }
        fn options(&self) -> Vec<OptionDef> {
            vec![]
        }
        async fn check(&self, _w: &Watch, _s: &Settings, _st: StoreState, progress: &mut ScanReporter) -> Result<(ShopResult, StoreState), CheckError> {
            tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;
            let stats = Stats { planned: 1, checked: 1, ..Default::default() };
            progress.report(&stats, &StoreState::default(), None);
            Ok((ShopResult { price: self.price, available: self.price.is_some(), url: "https://x".into(), detail: "detail".into(), ..Default::default() }, StoreState::default()))
        }
        fn filter_offers(&self, offers: Vec<Offer>, _: &Watch, _: &Settings, _: Option<crate::model::Coords>) -> Vec<Offer> {
            offers
        }
    }

    #[test]
    fn health_warns_once_after_repeated_failures() {
        let shop = "health-test";
        assert!(!record_health(shop, true) && !record_health(shop, true));
        assert!(record_health(shop, true)); // dritter Fehler: warnen
        assert!(!record_health(shop, true)); // nur einmal
        assert!(!record_health(shop, false)); // Erfolg setzt zurück
        assert!(!record_health(shop, true) && !record_health(shop, true) && record_health(shop, true));
    }

    #[tokio::test]
    async fn check_shop_saves_result_history_and_reports_failed_ntfy() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(dir.path()).unwrap());
        let mut w = Watch { name: "Gerät".into(), target_price: 100.0, ..Default::default() };
        w.sources.insert("fake".into(), SourceConfig { enabled: true, query: "x".into(), ..Default::default() });
        let w = storage.add_watch(w);
        let source: Arc<dyn Source> = Arc::new(Fake { id: "fake", delay_ms: 0, price: Some(80.0) });
        // Kein ntfy-Topic konfiguriert: Alarm schlägt fehl, wird aber gemeldet und beim nächsten Lauf wiederholt
        let result = check_shop(&storage, &reqwest::Client::new(), &source, w.clone(), &storage.get_settings()).await;
        assert!(result.is_deal && result.notify_error.is_some() && !result.alerted);
        let saved = storage.get_watch(&w.id).unwrap();
        assert_eq!(saved.results["fake"].price, Some(80.0));
        assert_eq!(saved.history.len(), 1);
        assert!(!saved.results["fake"].checked_at.is_empty());
    }

    /// Erste Prüfung liefert einen Preis, danach sperrt der Shop.
    struct Blocky {
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl Source for Blocky {
        fn id(&self) -> &'static str {
            "blocky"
        }
        fn label(&self) -> &'static str {
            "Blocky"
        }
        fn query_label(&self) -> &'static str {
            ""
        }
        fn query_placeholder(&self) -> &'static str {
            ""
        }
        fn options(&self) -> Vec<OptionDef> {
            vec![]
        }
        async fn check(&self, _w: &Watch, _s: &Settings, _st: StoreState, _p: &mut ScanReporter) -> Result<(ShopResult, StoreState), CheckError> {
            if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                return Ok((ShopResult { price: Some(120.0), available: true, ..Default::default() }, StoreState::default()));
            }
            Err(CheckError::RateLimited("Blocky blockiert (HTTP 503)".into()))
        }
        fn filter_offers(&self, offers: Vec<Offer>, _: &Watch, _: &Settings, _: Option<crate::model::Coords>) -> Vec<Offer> {
            offers
        }
    }

    #[tokio::test]
    async fn blocked_check_keeps_last_price_and_retries_once_in_the_same_run() {
        // Prüfbericht B7
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(dir.path()).unwrap());
        let mut w = Watch { name: "SSD".into(), target_price: 100.0, ..Default::default() };
        w.sources.insert("blocky".into(), SourceConfig { enabled: true, query: "x".into(), ..Default::default() });
        let w = storage.add_watch(w);
        let blocky = Arc::new(Blocky { calls: Default::default() });
        let source: Arc<dyn Source> = blocky.clone();
        let first = check_shop(&storage, &reqwest::Client::new(), &source, storage.get_watch(&w.id).unwrap(), &storage.get_settings()).await;
        assert_eq!(first.price, Some(120.0));
        let blocked = check_shop(&storage, &reqwest::Client::new(), &source, storage.get_watch(&w.id).unwrap(), &storage.get_settings()).await;
        assert_eq!((blocked.price, blocked.checked_at.as_str(), blocked.error.is_none()), (Some(120.0), first.checked_at.as_str(), true));
        assert!(blocked.blocked.as_deref().unwrap().contains("503"));
        let saved = storage.get_watch(&w.id).unwrap();
        assert_eq!((saved.results["blocky"].price, saved.history.len()), (Some(120.0), 1), "kein Verlaufseintrag aus dem alten Preis");

        // Im Lauf: gesperrt -> einmal ans Ende der Warteschlange, nicht öfter
        let engine = Engine::with_sources(storage.clone(), vec![source]);
        engine.start_workers();
        assert!(engine.run_all(Some(&w.id)));
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if !engine.is_running() {
                break;
            }
        }
        assert!(!engine.is_running());
        assert_eq!(blocky.calls.load(std::sync::atomic::Ordering::SeqCst), 4, "2 vorher + 1 Prüfung + 1 Wiederholung");
    }

    #[tokio::test]
    async fn sources_run_independently() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(dir.path()).unwrap());
        let mut w = Watch { name: "Gerät".into(), target_price: 1.0, ..Default::default() };
        for id in ["slow", "quick"] {
            w.sources.insert(id.into(), SourceConfig { enabled: true, query: "x".into(), ..Default::default() });
        }
        let w = storage.add_watch(w);
        let engine = Engine::with_sources(storage.clone(), vec![
            Arc::new(Fake { id: "slow", delay_ms: 600, price: Some(50.0) }),
            Arc::new(Fake { id: "quick", delay_ms: 0, price: Some(60.0) }),
        ]);
        engine.start_workers();
        assert!(engine.run_all(Some(&w.id)));
        assert!(engine.is_running());
        // Die schnelle Quelle ist fertig, während die langsame noch läuft
        tokio::time::sleep(Duration::from_millis(250)).await;
        let saved = storage.get_watch(&w.id).unwrap();
        assert!(saved.results.contains_key("quick") && !saved.results.contains_key("slow"));
        assert_eq!(engine.status()["slow"]["current"], w.id.as_str());
        assert!(engine.is_running());
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert!(storage.get_watch(&w.id).unwrap().results.contains_key("slow"));
        assert!(!engine.is_running());
        assert!(storage.get_scheduler().last_end.is_some());
        // Unbekanntes oder pausiertes Gerät wird nicht eingereiht
        assert!(!engine.run_all(Some("gibt-es-nicht")));
    }

    #[tokio::test]
    async fn near_run_queues_only_devices_close_to_wish_price_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(dir.path()).unwrap());
        let add = |name: &str, price: Option<f64>| {
            let mut w = Watch { name: name.into(), target_price: 1000.0, ..Default::default() };
            w.sources.insert("fake".into(), SourceConfig { enabled: true, query: "x".into(), ..Default::default() });
            let w = storage.add_watch(w);
            if let Some(p) = price {
                storage.update_watch(&w.id, |w| {
                    w.results.insert("fake".into(), priced(Some(p)));
                });
            }
            w
        };
        let far = add("weit weg", Some(1300.0));
        let close = add("knapp drüber", Some(1080.0));
        let deal = add("schon drunter", Some(990.0));
        let unknown = add("noch kein Preis", None);
        // ohne laufende Worker bleibt die Warteschlange sichtbar
        let engine = Engine::with_sources(storage.clone(), vec![Arc::new(Fake { id: "fake", delay_ms: 0, price: Some(1.0) })]);
        assert!(engine.run_near(10.0));
        assert_eq!(engine.status()["fake"]["queue"], json!([deal.id, close.id]));
        // volle Prüfung: alle, nächste am Wunschpreis zuerst, ohne Preis zuletzt
        assert!(engine.run_all(None));
        assert_eq!(engine.status()["fake"]["queue"], json!([deal.id, close.id, far.id, unknown.id]));
        // niemand nahe dran: nichts einreihen
        let empty = Arc::new(Storage::open(tempfile::tempdir().unwrap().path()).unwrap());
        assert!(!Engine::with_sources(empty, vec![]).run_near(10.0));
    }

    #[tokio::test]
    async fn queue_runs_sources_independently_and_deduplicates() {
        let worker = Worker { state: Default::default(), wake: Notify::new() };
        worker.enqueue("a", false);
        worker.enqueue("b", false);
        worker.enqueue("a", false); // doppelt
        worker.enqueue("b", true); // nach vorne
        assert_eq!(worker.state.lock().unwrap().queue, ["b", "a"]);
        assert!(worker.busy());
        worker.state.lock().unwrap().current = Some("b".into());
        worker.enqueue("b", true); // läuft bereits
        assert_eq!(worker.state.lock().unwrap().queue.len(), 2);
    }
}
