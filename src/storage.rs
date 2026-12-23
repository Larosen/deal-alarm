//! Persistente Ablage von Einstellungen und Watchlist als JSON-Datei.
//!
//! Der Zustand liegt im Speicher und wird bei jeder Änderung atomar nach `state.json`
//! geschrieben. Dateien der Python-Version (Shop-Felder flach am Gerät) werden beim Laden
//! automatisch ins neue Format mit `sources` überführt.

use crate::model::{HistoryEntry, ShopResult, StoreState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const HISTORY_LIMIT: usize = 100;

/// Längster Abstand zwischen zwei Läufen bzw. Abfragen (ein Jahr). Größere Werte aus den Einstellungen ließen
/// Zeitgeber und Zeitrechnung überlaufen (Absturz des Zeitplans bzw. der idealo-Warteschlange).
pub const MAX_INTERVAL_MINUTES: i64 = 366 * 24 * 60;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub ntfy_server: String,
    pub ntfy_topic: String,
    pub ntfy_token: String,
    pub ntfy_priority: i64,
    /// Home Assistant als zweiter Kanal: Adresse (z. B. http://10.0.0.5:8123), Langzeit-Token und
    /// Benachrichtigungsdienst (notify.mobile_app_…) – oder statt Token/Dienst eine Webhook-ID
    pub ha_url: String,
    pub ha_token: String,
    pub ha_service: String,
    pub ha_webhook_id: String,
    /// E-Mail über SMTP: Server, Port (Standard 587), Verschlüsselung „starttls“ | „tls“ | „none“, Anmeldung,
    /// Absender und Empfänger (mehrere durch Komma getrennt)
    pub smtp_host: String,
    pub smtp_port: i64,
    pub smtp_security: String,
    pub smtp_user: String,
    pub smtp_password: String,
    pub mail_from: String,
    pub mail_to: String,
    /// Gotify: Server-Adresse und App-Token
    pub gotify_url: String,
    pub gotify_token: String,
    /// Telegram: Bot-Token (von @BotFather) und Chat-ID
    pub telegram_token: String,
    pub telegram_chat_id: String,
    /// Discord: Webhook-Adresse des Kanals
    pub discord_webhook: String,
    /// Matrix: Homeserver, Zugriffstoken, Raum-ID (!…:server)
    pub matrix_homeserver: String,
    pub matrix_token: String,
    pub matrix_room: String,
    /// Eigener Webhook: JSON an diese Adresse
    pub webhook_url: String,
    /// eBay Browse API (Produktionsschlüssel aus dem eBay Developers Program)
    pub ebay_client_id: String,
    pub ebay_client_secret: String,
    /// eigener Takt für eBay (Minuten); Einzelangebote sind schnell weg
    pub ebay_interval_minutes: i64,
    /// Adresse, unter der die Oberfläche erreichbar ist (für „Deal-Alarm öffnen“ im Alarm); leer = kein Knopf
    pub public_url: String,
    pub interval_minutes: i64,
    pub jitter_minutes: i64,
    pub plz: String,
    pub scheduler_enabled: bool,
    // Abfragetempo pro Shop
    pub expert_rate_per_min: i64,
    pub expert_workers: i64,
    /// 0 = alle Filialen in jedem Zyklus
    pub expert_stores_per_cycle: i64,
    /// gilt je Domain (euronics.de, mediaathome.de)
    pub euronics_rate_per_min: i64,
    pub euronics_stores_per_cycle: i64,
    /// alle Märkte aus dem Händlerverzeichnis
    pub euronics_use_directory: bool,
    /// zusätzliche Markt-URLs, eine pro Zeile
    pub euronics_stores: String,
    /// Amazon blockt schnell – bewusst langsam
    pub amazon_rate_per_min: i64,
    /// idealo (Preisvergleich) – eine Anfrage pro Prüfung
    pub idealo_rate_per_min: i64,
    /// Mindestabstand zwischen zwei idealo-Abfragen (Geräten) in Minuten; 0 = ohne Abstand
    pub idealo_interval_minutes: i64,
    /// MediaMarkt und Saturn (je Domain)
    pub mediamarkt_rate_per_min: i64,
    /// mydealz-Suche (eine Anfrage je Gerät und Prüfung)
    pub mydealz_rate_per_min: i64,
    /// Filialen ohne das Produkt erst nach so vielen Stunden wieder abfragen (0 = in jedem Lauf)
    pub no_offer_recheck_hours: i64,
    /// ältere Filialpreise zählen nicht mehr für den Dealalarm
    pub price_max_age_hours: i64,
    /// Abholung im Umkreis (km um die PLZ): dort vorrätige Filialen zählen ohne Versand; 0 = Versand immer einrechnen
    pub pickup_km: i64,
    /// Quellen, die ganz aus sind (für alle Geräte), z. B. ["idealo"]
    pub disabled_sources: Vec<String>,
    /// Web-Push: angemeldete Geräte (App auf dem Home-Bildschirm); wird nur über /api/push geändert
    pub push_subscriptions: Vec<PushSubscription>,
    /// Schnellprüfung: Filialen mit unauffälligem Preis nur alle so viele Stunden abfragen (0 = immer alle)
    pub full_scan_hours: i64,
    /// Geräte nahe am Wunschpreis (höchstens so viel Prozent darüber) zusätzlich öfter prüfen …
    pub near_wish_percent: i64,
    /// … und zwar alle so viele Minuten (0 = aus)
    pub near_interval_minutes: i64,
}

/// Ein für Web-Push angemeldeter Browser (Push-Adresse und Schlüssel aus `pushManager.subscribe`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PushSubscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    /// z. B. „iPhone“ – nur zur Anzeige
    pub label: String,
    pub created: String,
}

impl PushSubscription {
    /// Name für Anzeige und Fehlermeldungen: Bezeichnung oder Host des Push-Dienstes
    pub fn label_or_host(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        reqwest::Url::parse(&self.endpoint).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "Gerät".into())
    }
}

impl Settings {
    /// Obergrenzen für Abstände und Zeiten (ein Jahr): größere Werte sind Tippfehler und ließen Zeitgeber und
    /// Zeitrechnung überlaufen. Fehlertext für die Oberfläche.
    pub fn check_limits(&self) -> Result<(), String> {
        let max_hours = MAX_INTERVAL_MINUTES / 60;
        let minutes = [
            ("Intervall", self.interval_minutes),
            ("Zufallsabweichung", self.jitter_minutes),
            ("Zusatzprüfung nahe am Wunschpreis", self.near_interval_minutes),
            ("idealo-Abstand", self.idealo_interval_minutes),
        ];
        if let Some((name, _)) = minutes.iter().find(|(_, v)| *v > MAX_INTERVAL_MINUTES) {
            return Err(format!("{name}: höchstens {MAX_INTERVAL_MINUTES} Minuten (ein Jahr)"));
        }
        let hours = [
            ("Schnellprüfung", self.full_scan_hours),
            ("Filialen ohne Angebot", self.no_offer_recheck_hours),
            ("Gültigkeit der Filialpreise", self.price_max_age_hours),
        ];
        if let Some((name, _)) = hours.iter().find(|(_, v)| *v > max_hours) {
            return Err(format!("{name}: höchstens {max_hours} Stunden (ein Jahr)"));
        }
        Ok(())
    }

    /// Ist die Quelle insgesamt eingeschaltet (nicht unter „ganz aus“)?
    pub fn source_on(&self, id: &str) -> bool {
        !self.disabled_sources.iter().any(|s| s == id)
    }

    /// Schnellprüfung in Stunden – immer kürzer als das Höchstalter der Preise, damit übernommene
    /// Preise noch zählen. 0 = jedes Mal alle Filialen.
    pub fn refresh_hours(&self) -> f64 {
        if self.full_scan_hours <= 0 {
            return 0.0;
        }
        // Ein Preis wird erst beim nächsten Lauf nach Ablauf erneuert – also bis zu ein Intervall (plus
        // Zufallsabweichung) später. So viel Puffer bleibt bis zum Höchstalter, sonst würden Preise „veraltet“.
        let max_age = self.price_max_age_hours.max(1) as f64;
        let lag = (self.interval_minutes.clamp(15, MAX_INTERVAL_MINUTES) + self.jitter_minutes.clamp(0, MAX_INTERVAL_MINUTES)) as f64 / 60.0;
        let limit = (max_age * 0.9 - lag).max(0.0);
        let hours = (self.full_scan_hours as f64).min(limit);
        // unter einer Stunde lohnt die Schnellprüfung nicht: dann jedes Mal alle Filialen
        if hours < 1.0 { 0.0 } else { hours }
    }

    /// Hinweise, wenn Intervall, Preisgültigkeit und Schnellprüfung nicht zusammenpassen.
    pub fn schedule_warnings(&self) -> Vec<String> {
        let mut out = vec![];
        let max_age = self.price_max_age_hours.max(1);
        let gap_hours = (self.interval_minutes.clamp(15, MAX_INTERVAL_MINUTES) + self.jitter_minutes.clamp(0, MAX_INTERVAL_MINUTES)) as f64 / 60.0;
        if gap_hours > max_age as f64 {
            out.push(format!(
                "Zwischen zwei Prüfungen liegen bis zu {} Stunden, Filialpreise gelten aber nur {max_age} Stunden – \
                 dazwischen gibt es keine gültigen Preise. Intervall verkürzen oder Preise länger gelten lassen.",
                fmt_hours(gap_hours)
            ));
        }
        if self.full_scan_hours > 0 && self.refresh_hours() == 0.0 {
            let fits = ((max_age as f64 * 0.9 - self.full_scan_hours.min(max_age) as f64) * 60.0 - self.jitter_minutes.max(0) as f64).floor();
            let hint = if fits >= 15.0 { format!(" Bei höchstens {fits:.0} Minuten Intervall wirkt sie wie eingestellt ({} Std.).", self.full_scan_hours.min(max_age)) } else { String::new() };
            out.push(format!(
                "Die Schnellprüfung ist bei diesem Intervall aus: Jeder Lauf fragt alle Filialen ab und dauert entsprechend lange.{hint}"
            ));
        }
        out
    }
}

fn fmt_hours(h: f64) -> String {
    if (h - h.round()).abs() < 0.05 { format!("{:.0}", h) } else { format!("{:.1}", h).replace('.', ",") }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            ntfy_server: "https://ntfy.sh".into(),
            ntfy_topic: String::new(),
            ntfy_token: String::new(),
            ntfy_priority: 4,
            ha_url: String::new(),
            ha_token: String::new(),
            ha_service: String::new(),
            ha_webhook_id: String::new(),
            smtp_host: String::new(),
            smtp_port: 587,
            smtp_security: "starttls".into(),
            smtp_user: String::new(),
            smtp_password: String::new(),
            mail_from: String::new(),
            mail_to: String::new(),
            gotify_url: String::new(),
            gotify_token: String::new(),
            telegram_token: String::new(),
            telegram_chat_id: String::new(),
            discord_webhook: String::new(),
            matrix_homeserver: String::new(),
            matrix_token: String::new(),
            matrix_room: String::new(),
            webhook_url: String::new(),
            ebay_client_id: String::new(),
            ebay_client_secret: String::new(),
            ebay_interval_minutes: 30,
            public_url: String::new(),
            interval_minutes: 120,
            jitter_minutes: 10,
            plz: String::new(),
            scheduler_enabled: true,
            expert_rate_per_min: 300,
            expert_workers: 8,
            expert_stores_per_cycle: 0,
            euronics_rate_per_min: 6,
            euronics_stores_per_cycle: 0,
            euronics_use_directory: true,
            euronics_stores: String::new(),
            amazon_rate_per_min: 4,
            idealo_rate_per_min: 4,
            idealo_interval_minutes: 30,
            mediamarkt_rate_per_min: 10,
            mydealz_rate_per_min: 6,
            price_max_age_hours: 24,
            pickup_km: 0,
            disabled_sources: Vec::new(),
            push_subscriptions: Vec::new(),
            full_scan_hours: 12,
            near_wish_percent: 10,
            near_interval_minutes: 60,
            no_offer_recheck_hours: 12,
        }
    }
}

/// Einstellungen einer Quelle (Shop) für ein Gerät. `options` sind quellenspezifisch.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct SourceConfig {
    pub enabled: bool,
    pub query: String,
    pub options: Map<String, Value>,
    /// Vom Nutzer bestätigte Produkt-Angabe, obwohl ihre EAN nicht zum Gerät passt (Händler-Variante).
    /// Gilt nur, solange sie gleich `query` ist.
    pub confirmed: String,
}

impl SourceConfig {
    /// Hat der Nutzer die eingetragene Produkt-Angabe als Händler-Variante bestätigt?
    pub fn variant_confirmed(&self) -> bool {
        !self.query.trim().is_empty() && self.confirmed.trim() == self.query.trim()
    }
}

impl SourceConfig {
    pub fn opt_bool(&self, key: &str, default: bool) -> bool {
        self.options.get(key).and_then(Value::as_bool).unwrap_or(default)
    }
    pub fn opt_f64(&self, key: &str, default: f64) -> f64 {
        self.options.get(key).and_then(Value::as_f64).unwrap_or(default)
    }
    pub fn opt_str<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.options.get(key).and_then(Value::as_str).unwrap_or(default)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Watch {
    pub id: String,
    pub name: String,
    /// null (von älteren Versionen bei „NaN“ gespeichert) wird zu 0 = kein Wunschpreis, statt den Start zu verhindern
    #[serde(deserialize_with = "crate::util::f64_or_zero")]
    pub target_price: f64,
    pub enabled: bool,
    pub ean: String,
    /// Modellreihe (z. B. „OLED65G6“): alle Varianten mit gleichem Panel zählen; leer = nur genau dieses Gerät
    pub family: String,
    pub sources: BTreeMap<String, SourceConfig>,
    pub results: BTreeMap<String, ShopResult>,
    pub store_prices: BTreeMap<String, StoreState>,
    pub history: Vec<HistoryEntry>,
}

impl Default for Watch {
    fn default() -> Self {
        Watch {
            id: String::new(),
            name: String::new(),
            target_price: 0.0,
            enabled: true,
            ean: String::new(),
            family: String::new(),
            sources: BTreeMap::new(),
            results: BTreeMap::new(),
            store_prices: BTreeMap::new(),
            history: Vec::new(),
        }
    }
}

impl Watch {
    pub fn source(&self, id: &str) -> SourceConfig {
        self.sources.get(id).cloned().unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct SchedulerState {
    pub last_start: Option<String>,
    pub last_end: Option<String>,
    pub next_run: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct State {
    pub settings: Settings,
    pub watches: Vec<Watch>,
    pub scheduler: SchedulerState,
}

/// Quellen, deren Angebote nicht dauerhaft gespeichert werden dürfen (eBay-Lizenz: nur Zwischenkopien,
/// höchstens 6 Stunden). In state.json und in der Sicherung bleibt von ihnen nur der Alarmstatus.
pub const VOLATILE_SOURCES: &[&str] = &["ebay"];

impl State {
    /// Kopie ohne Angebotsdaten flüchtiger Quellen (für state.json und die Sicherung).
    pub fn without_volatile_offers(&self) -> State {
        let mut out = self.clone();
        for watch in &mut out.watches {
            for id in VOLATILE_SOURCES {
                watch.store_prices.remove(*id);
                if let Some(r) = watch.results.get_mut(*id) {
                    *r = r.alarm_state_only();
                }
            }
            watch.history.retain(|h| !VOLATILE_SOURCES.contains(&h.shop.as_str()));
        }
        out
    }
}

/// Überführt das Format der Python-Version (flache Shop-Felder, `_`-Metadaten im Filialstatus).
pub fn migrate(mut state: Value) -> Value {
    let Some(watches) = state.get_mut("watches").and_then(Value::as_array_mut) else {
        return state;
    };
    for watch in watches {
        let Some(obj) = watch.as_object_mut() else { continue };
        if !obj.contains_key("sources") {
            let take = |obj: &Map<String, Value>, key: &str, default: Value| obj.get(key).cloned().unwrap_or(default);
            let mut sources = Map::new();
            sources.insert(
                "expert".into(),
                json!({
                    "enabled": take(obj, "expert_enabled", json!(true)),
                    "query": take(obj, "expert_query", json!("")),
                    "options": {
                        "all_branches": take(obj, "expert_all_branches", json!(true)),
                        "include_display": take(obj, "expert_include_display", json!(false)),
                        "include_local": take(obj, "expert_include_local", json!(false)),
                        "max_distance": take(obj, "expert_max_distance", json!(50)),
                    }
                }),
            );
            sources.insert(
                "euronics".into(),
                json!({
                    "enabled": take(obj, "euronics_enabled", json!(true)),
                    "query": take(obj, "euronics_query", json!("")),
                    "options": {
                        "all_stores": take(obj, "euronics_all_stores", json!(true)),
                        "max_distance": take(obj, "euronics_max_distance", json!(0)),
                    }
                }),
            );
            for key in [
                "expert_enabled", "expert_query", "expert_all_branches", "expert_include_display", "expert_include_local",
                "expert_max_distance", "euronics_enabled", "euronics_query", "euronics_all_stores", "euronics_max_distance",
            ] {
                obj.remove(key);
            }
            obj.insert("sources".into(), Value::Object(sources));
        }
        // Später hinzugekommene Quellen bei bestehenden Geräten einmalig einschalten (danach zählt die Auswahl des Nutzers)
        if let Some(sources) = obj.get_mut("sources").and_then(Value::as_object_mut) {
            for id in ["idealo", "mediamarkt", "saturn", "mydealz"] {
                sources.entry(id).or_insert_with(|| json!({"enabled": true, "query": "", "options": {}}));
            }
        }
        if let Some(prices) = obj.get_mut("store_prices").and_then(Value::as_object_mut) {
            for state in prices.values_mut() {
                let Some(old) = state.as_object() else { continue };
                if old.contains_key("stores") && old.contains_key("meta") {
                    continue;
                }
                let (mut meta, mut stores) = (Map::new(), Map::new());
                for (key, value) in old {
                    match key.strip_prefix('_') {
                        Some(name) => meta.insert(name.to_string(), value.clone()),
                        None => stores.insert(key.clone(), value.clone()),
                    };
                }
                *state = json!({"meta": meta, "stores": stores});
            }
        }
    }
    state
}

pub struct Storage {
    path: PathBuf,
    state: Mutex<State>,
    /// Ungespeicherte Änderungen vorhanden
    dirty: std::sync::atomic::AtomicBool,
    /// Gesammeltes Schreiben im Hintergrund aktiv (sonst wird sofort geschrieben, z. B. in Tests)
    autosave: std::sync::atomic::AtomicBool,
    /// Nur ein Schreibvorgang gleichzeitig
    write_lock: Mutex<()>,
}

/// Abstand, in dem gesammelte Änderungen geschrieben werden
pub const AUTOSAVE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

impl Drop for Storage {
    fn drop(&mut self) {
        self.flush();
    }
}

impl Storage {
    /// Lädt `<dir>/state.json` (oder startet leer).
    pub fn open(dir: &Path) -> Result<Self, String> {
        let path = dir.join("state.json");
        let state = if path.exists() {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let value: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            serde_json::from_value(migrate(value)).map_err(|e| format!("{}: {e}", path.display()))?
        } else {
            State::default()
        };
        Ok(Storage {
            path,
            state: Mutex::new(state),
            dirty: false.into(),
            autosave: false.into(),
            write_lock: Mutex::new(()),
        })
    }

    /// Schreibt Änderungen gesammelt im Hintergrund (höchstens alle [`AUTOSAVE_INTERVAL`]) statt bei jeder
    /// Änderung – während der Filial-Scans wären das sonst mehrere Schreibvorgänge pro Sekunde.
    pub fn start_autosave(self: &std::sync::Arc<Self>) {
        use std::sync::atomic::Ordering;
        self.autosave.store(true, Ordering::SeqCst);
        let storage = std::sync::Arc::downgrade(self);
        std::thread::spawn(move || loop {
            std::thread::sleep(AUTOSAVE_INTERVAL);
            match storage.upgrade() {
                Some(s) => s.flush(),
                None => break,
            }
        });
    }

    /// Ungespeicherte Änderungen jetzt schreiben (z. B. beim Beenden).
    pub fn flush(&self) {
        use std::sync::atomic::Ordering;
        let _writing = self.write_lock.lock().unwrap();
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return;
        }
        // Kopie ziehen und außerhalb der Sperre serialisieren – Anfragen der Oberfläche warten so nicht
        let snapshot = self.state.lock().unwrap().clone();
        if let Err(e) = self.write(&snapshot) {
            self.dirty.store(true, Ordering::SeqCst); // beim nächsten Mal erneut versuchen
            crate::error!("Speichern von {} fehlgeschlagen: {e}", self.path.display());
        }
    }

    fn write(&self, state: &State) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("json.tmp");
        // kompakt statt eingerückt: die Datei ist mit allen Filialpreisen schnell einige MB groß
        let text = serde_json::to_string(&state.without_volatile_offers()).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        use std::sync::atomic::Ordering;
        let out = {
            let mut state = self.state.lock().unwrap();
            f(&mut state)
        };
        self.dirty.store(true, Ordering::SeqCst);
        if !self.autosave.load(Ordering::SeqCst) {
            self.flush();
        }
        out
    }

    pub fn get_state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Sicherung einspielen: ersetzt Geräte und Einstellungen (altes Format wird übernommen wie beim Start).
    /// Der Zeitplan-Zustand bleibt. Liefert die Zahl der Geräte.
    pub fn restore(&self, backup: Value) -> Result<usize, String> {
        let restored: State = serde_json::from_value(migrate(backup)).map_err(|e| format!("Keine gültige Deal-Alarm-Sicherung ({e})"))?;
        let mut ids = std::collections::HashSet::new();
        if restored.watches.iter().any(|w| w.id.trim().is_empty() || !ids.insert(w.id.clone())) {
            return Err("Die Sicherung enthält Geräte ohne oder mit doppelter ID".into());
        }
        restored.settings.check_limits().map_err(|e| format!("Die Sicherung enthält ungültige Einstellungen ({e})"))?;
        let count = restored.watches.len();
        self.with(|s| {
            s.settings = restored.settings;
            s.watches = restored.watches;
        });
        self.flush();
        Ok(count)
    }

    /// Zustand für die Oberfläche: ohne Filialpreise und Verlauf (die machen den Großteil aus und
    /// werden dort nicht gebraucht) – spart bei jeder Aktualisierung das Kopieren von mehreren MB.
    pub fn get_state_summary(&self) -> State {
        let state = self.state.lock().unwrap();
        State {
            settings: state.settings.clone(),
            scheduler: state.scheduler.clone(),
            watches: state
                .watches
                .iter()
                .map(|w| Watch {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    target_price: w.target_price,
                    enabled: w.enabled,
                    ean: w.ean.clone(),
                    family: w.family.clone(),
                    sources: w.sources.clone(),
                    results: w.results.clone(),
                    store_prices: Default::default(),
                    history: vec![],
                })
                .collect(),
        }
    }

    /// Web-Push-Anmeldung speichern (gleiche Push-Adresse ersetzt die alte).
    pub fn add_push(&self, sub: PushSubscription) {
        self.with(|s| {
            s.settings.push_subscriptions.retain(|p| p.endpoint != sub.endpoint);
            s.settings.push_subscriptions.push(sub);
        });
    }

    /// Anmeldungen entfernen (abgemeldet oder abgelaufen). Liefert die Zahl der entfernten.
    pub fn remove_push(&self, endpoints: &[String]) -> usize {
        if endpoints.is_empty() {
            return 0;
        }
        self.with(|s| {
            let before = s.settings.push_subscriptions.len();
            s.settings.push_subscriptions.retain(|p| !endpoints.contains(&p.endpoint));
            before - s.settings.push_subscriptions.len()
        })
    }

    pub fn get_settings(&self) -> Settings {
        self.state.lock().unwrap().settings.clone()
    }

    pub fn set_settings(&self, settings: Settings) {
        self.with(|s| s.settings = settings);
    }

    pub fn list_watches(&self) -> Vec<Watch> {
        self.state.lock().unwrap().watches.clone()
    }

    pub fn get_watch(&self, id: &str) -> Option<Watch> {
        self.state.lock().unwrap().watches.iter().find(|w| w.id == id).cloned()
    }

    pub fn add_watch(&self, mut watch: Watch) -> Watch {
        watch.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        watch.results.clear();
        watch.store_prices.clear();
        watch.history.clear();
        self.with(|s| s.watches.push(watch.clone()));
        watch
    }

    /// Ändert ein Gerät über eine Funktion; `None`, wenn es das Gerät nicht gibt.
    pub fn update_watch(&self, id: &str, f: impl FnOnce(&mut Watch)) -> Option<Watch> {
        self.with(|s| {
            let watch = s.watches.iter_mut().find(|w| w.id == id)?;
            f(watch);
            Some(watch.clone())
        })
    }

    pub fn delete_watch(&self, id: &str) -> bool {
        self.with(|s| {
            let before = s.watches.len();
            s.watches.retain(|w| w.id != id);
            s.watches.len() < before
        })
    }

    /// Speichert das Prüfergebnis eines Shops. Liefert das bisherige Ergebnis zurück.
    pub fn save_result(
        &self,
        id: &str,
        shop: &str,
        result: ShopResult,
        history: Option<HistoryEntry>,
        store_state: Option<StoreState>,
    ) -> Option<ShopResult> {
        self.with(|s| {
            let watch = s.watches.iter_mut().find(|w| w.id == id)?;
            let previous = watch.results.insert(shop.to_string(), result);
            if let Some(state) = store_state {
                watch.store_prices.insert(shop.to_string(), state);
            }
            if let Some(entry) = history {
                watch.history.push(entry);
                let excess = watch.history.len().saturating_sub(HISTORY_LIMIT);
                watch.history.drain(..excess);
            }
            previous
        })
    }

    /// Zwischenstand eines laufenden Scans speichern (Filialpreise).
    pub fn save_store_state(&self, id: &str, shop: &str, state: &StoreState) {
        self.with(|s| {
            if let Some(watch) = s.watches.iter_mut().find(|w| w.id == id) {
                watch.store_prices.insert(shop.to_string(), state.clone());
            }
        });
    }

    pub fn set_ean(&self, id: &str, ean: &str) {
        self.update_watch(id, |w| w.ean = ean.to_string());
    }

    pub fn update_scheduler(&self, f: impl FnOnce(&mut SchedulerState)) {
        self.with(|s| f(&mut s.scheduler));
    }

    pub fn get_scheduler(&self) -> SchedulerState {
        self.state.lock().unwrap().scheduler.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autosave_collects_writes_and_flush_persists() {
        let dir = tempfile::tempdir().unwrap();
        let storage = std::sync::Arc::new(Storage::open(dir.path()).unwrap());
        storage.start_autosave();
        storage.add_watch(Watch { name: "A".into(), ..Default::default() });
        assert!(!dir.path().join("state.json").exists(), "erst gesammelt, nicht sofort geschrieben");
        storage.flush();
        let text = std::fs::read_to_string(dir.path().join("state.json")).unwrap();
        assert!(text.contains("\"A\"") && !text.contains("\n  "), "kompakt gespeichert");
        assert_eq!(Storage::open(dir.path()).unwrap().list_watches().len(), 1);
    }

    #[test]
    fn warns_when_interval_defeats_quick_scan_and_price_validity() {
        // Prüfbericht B2: 1800 Min. Intervall, 24 Std. Gültigkeit, Schnellprüfung 12 Std.
        let bad = Settings { interval_minutes: 1800, jitter_minutes: 10, price_max_age_hours: 24, full_scan_hours: 12, ..Default::default() };
        assert_eq!(bad.refresh_hours(), 0.0);
        let w = bad.schedule_warnings();
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("30,2 Stunden") && w[0].contains("24 Stunden"), "{}", w[0]);
        assert!(w[1].contains("Schnellprüfung") && w[1].contains("566 Minuten") && w[1].contains("(12 Std.)"), "{}", w[1]);
        // mit dem empfohlenen Wert passt alles
        let ok = Settings { interval_minutes: 480, ..bad.clone() };
        assert!(ok.refresh_hours() >= 1.0 && ok.schedule_warnings().is_empty(), "{:?}", ok.schedule_warnings());
        // Schnellprüfung absichtlich aus: keine Warnung dazu
        assert!(Settings { full_scan_hours: 0, interval_minutes: 480, ..bad }.schedule_warnings().is_empty());
        assert!(Settings::default().schedule_warnings().is_empty());
    }

    #[test]
    fn refresh_hours_survive_huge_interval_and_jitter() {
        let settings = Settings { interval_minutes: i64::MAX, jitter_minutes: i64::MAX, price_max_age_hours: i64::MAX, ..Default::default() };
        let hours = std::panic::catch_unwind(|| settings.refresh_hours()).expect("kein Überlauf");
        assert!(hours.is_finite() && hours >= 0.0, "{hours}");
    }

    #[test]
    fn loads_state_with_null_prices_from_earlier_versions() {
        // Ältere Versionen speicherten einen Wunschpreis „NaN“ als null – der Start darf daran nicht scheitern
        let dir = tempfile::tempdir().unwrap();
        let text = json!({"watches": [{
            "id": "w1", "name": "TV", "target_price": null,
            "history": [{"time": "t", "shop": "expert", "price": null}],
            "store_prices": {"expert": {"meta": {}, "stores": {"e_1": {"name": "A", "checked": "t",
                "offer": {"price": null, "shipping": null, "total_price": null}}}}}
        }]});
        std::fs::write(dir.path().join("state.json"), text.to_string()).unwrap();
        let storage = Storage::open(dir.path()).expect("Zustand mit null-Preisen lädt");
        let watch = storage.get_watch("w1").unwrap();
        assert_eq!(watch.target_price, 0.0);
        assert_eq!(watch.history[0].price, 0.0);
        // ein Angebot ohne Preis zählt nicht (kein Alarm zu 0 €), die Filiale wird beim nächsten Lauf neu abgefragt
        assert!(watch.store_prices["expert"].stores["e_1"].offer.is_none());
    }

    #[test]
    fn enables_idealo_once_for_existing_watches() {
        let old = json!({"watches": [
            {"id": "a", "name": "A", "sources": {"expert": {"enabled": true}}},
            {"id": "b", "name": "B", "sources": {"idealo": {"enabled": false}}},
        ]});
        let state: State = serde_json::from_value(migrate(old)).unwrap();
        assert!(state.watches[0].source("idealo").enabled);
        assert!(state.watches[0].source("mediamarkt").enabled && state.watches[0].source("saturn").enabled);
        assert!(state.watches[0].source("expert").enabled);
        // Wer idealo bewusst ausgeschaltet hat, behält das
        assert!(!state.watches[1].source("idealo").enabled);
    }

    #[test]
    fn migrates_python_state() {
        let old = json!({
            "settings": {"ntfy_topic": "abc", "interval_minutes": 90},
            "watches": [{
                "id": "w1", "name": "AirPods", "target_price": 199.0, "enabled": true, "ean": "0195950543742",
                "expert_enabled": true, "expert_query": "https://www.expert.de/x.html", "expert_all_branches": false,
                "expert_include_display": true, "expert_include_local": false, "expert_max_distance": 30,
                "euronics_enabled": false, "euronics_query": "", "euronics_all_stores": true, "euronics_max_distance": 0,
                "results": {"expert": {"title": "AirPods", "price": 189.0, "available": true, "detail": "x", "checked_at": "2026-01-01T00:00:00+01:00"}},
                "store_prices": {"expert": {
                    "_webcodes": ["123"], "_product_url": "https://www.expert.de/x.html",
                    "e_1": {"name": "expert A", "checked": "2026-01-01T00:00:00+01:00", "coordinates": [1.0, 2.0],
                            "offer": {"price": 189.0, "shipping": 0.0, "total_price": 189.0, "online_stock": 1, "store_stock": 0, "on_display": false}}
                }},
                "history": [{"time": "2026-01-01T00:00:00+01:00", "shop": "expert", "price": 189.0}]
            }],
            "scheduler": {"next_run": "2026-01-01T02:00:00+01:00"}
        });
        let state: State = serde_json::from_value(migrate(old)).unwrap();
        assert_eq!(state.settings.ntfy_topic, "abc");
        assert_eq!(state.settings.interval_minutes, 90);
        assert_eq!(state.settings.amazon_rate_per_min, 4);
        let watch = &state.watches[0];
        let expert = watch.source("expert");
        assert!(expert.enabled && expert.query.contains("expert.de"));
        assert!(!expert.opt_bool("all_branches", true) && expert.opt_bool("include_display", false));
        assert_eq!(expert.opt_f64("max_distance", 0.0), 30.0);
        assert!(!watch.source("euronics").enabled);
        assert!(!watch.source("amazon").enabled);
        assert!(watch.source("idealo").enabled);
        let prices = &watch.store_prices["expert"];
        assert_eq!(prices.meta_str("product_url"), Some("https://www.expert.de/x.html"));
        assert_eq!(prices.meta["webcodes"][0], "123");
        assert_eq!(prices.stores["e_1"].offer.as_ref().unwrap().total_price, 189.0);
        assert_eq!(watch.results["expert"].price, Some(189.0));
        assert_eq!(state.scheduler.next_run.as_deref(), Some("2026-01-01T02:00:00+01:00"));
    }

    #[test]
    fn persists_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let mut watch = Watch { name: "TV".into(), target_price: 500.0, ..Default::default() };
        watch.sources.insert("amazon".into(), SourceConfig { enabled: true, query: "B0TEST1234".into(), ..Default::default() });
        let watch = storage.add_watch(watch);
        assert_eq!(watch.id.len(), 12);
        storage.save_result(&watch.id, "amazon", ShopResult { price: Some(450.0), ..Default::default() },
            Some(HistoryEntry { time: "t".into(), shop: "amazon".into(), price: 450.0 }), None);
        let reloaded = Storage::open(dir.path()).unwrap();
        let again = reloaded.get_watch(&watch.id).unwrap();
        assert_eq!(again.results["amazon"].price, Some(450.0));
        assert_eq!(again.history.len(), 1);
        assert_eq!(again.source("amazon").query, "B0TEST1234");
        assert!(reloaded.delete_watch(&watch.id));
        assert!(!reloaded.delete_watch(&watch.id));
    }

    #[test]
    fn ebay_offers_never_reach_the_state_file() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let watch = storage.add_watch(Watch { name: "SSD".into(), ..Default::default() });
        let result = ShopResult { title: "Erfundenes Angebot".into(), url: "https://www.ebay.de/itm/1".into(), price: Some(99.0),
            alerted: true, alert_price: Some(99.0), offer_id: Some("1".into()), alerted_offers: vec!["1".into()], ..Default::default() };
        let mut state = crate::model::StoreState::default();
        state.stores.insert("ebay_1".into(), Default::default());
        storage.save_result(&watch.id, "ebay", result, Some(HistoryEntry { time: "t".into(), shop: "ebay".into(), price: 99.0 }), Some(state));
        storage.flush();
        let text = std::fs::read_to_string(dir.path().join("state.json")).unwrap();
        assert!(!text.contains("Erfundenes Angebot") && !text.contains("ebay.de/itm") && !text.contains("ebay_1"), "{text}");
        let reloaded = Storage::open(dir.path()).unwrap().get_watch(&watch.id).unwrap();
        let r = &reloaded.results["ebay"];
        assert_eq!((r.price, r.alerted, r.alerted_offers.clone()), (None, true, vec!["1".to_string()]), "nur der Alarmstatus bleibt");
        assert!(reloaded.history.is_empty());
    }

    #[test]
    fn history_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        let watch = storage.add_watch(Watch::default());
        for i in 0..(HISTORY_LIMIT + 20) {
            storage.save_result(&watch.id, "x", ShopResult::default(),
                Some(HistoryEntry { time: i.to_string(), shop: "x".into(), price: i as f64 }), None);
        }
        let history = storage.get_watch(&watch.id).unwrap().history;
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history.last().unwrap().time, (HISTORY_LIMIT + 19).to_string());
    }
}
