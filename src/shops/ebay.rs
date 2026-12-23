//! eBay über die offizielle Browse API (`item_summary/search`, Marktplatz EBAY_DE).
//!
//! Vorgaben (Prüfbericht 22.12.2026, API License Agreement):
//! - nur Festpreis-Angebote, nur lesen – kein Bieten oder Kaufen
//! - Angebote nur im Arbeitsspeicher und höchstens 6 Stunden ([`MAX_AGE_HOURS`]); in state.json, Verlauf
//!   und Sicherung bleibt nur der Alarmstatus (siehe `storage::VOLATILE_SOURCES`)
//! - keine eBay-Nutzernamen: angezeigt werden nur „gewerblich/privat“ und die Bewertung in Prozent
//! - eigener Takt ([`Settings::ebay_interval_minutes`]), ohne Schlüssel keine einzige Anfrage
//!
//! Jedes Angebot ist ein Einzelstück: Der Alarm wird je Artikelnummer geführt (`ShopResult::offer_id`).

use super::common::{facts_conflict, name_match, NAME_MATCH_MIN};
use super::{OptionDef, Source};
use crate::activity::ScanReporter;
use crate::model::{CheckError, Offer, ShopResult, StoreEntry, StoreState};
use crate::ratelimit::{self, AdaptiveLimiter};
use crate::storage::{Settings, Watch};
use crate::util::now_iso;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const API: &str = "https://api.ebay.com";
pub const MARKETPLACE: &str = "EBAY_DE";
const SCOPE: &str = "https://api.ebay.com/oauth/api_scope";
/// Angezeigte eBay-Angebote dürfen höchstens so alt sein.
pub const MAX_AGE_HOURS: f64 = 6.0;
/// Höchstens so viele Angebote nennt ein Alarm.
const ALARM_OFFERS: usize = 3;

/// Zustand (eBay-Zustands-ID) → Stufe in der App, besser zuerst. 7000 (defekt/Ersatzteil) gibt es nie.
const CONDITIONS: &[(&str, &str, &[u32])] = &[
    ("new", "Neu", &[1000]),
    ("new_other", "Neu (Sonstige)", &[1500]),
    ("refurbished", "Generalüberholt", &[2000, 2010, 2020, 2030, 2500]),
    ("like_new", "Wie neu", &[2750]),
    ("very_good", "Sehr gut", &[4000]),
    ("good", "Gut", &[5000]),
    ("acceptable", "Gebraucht/Akzeptabel", &[3000, 6000]),
];

fn condition_of(id: u32) -> Option<(&'static str, &'static str)> {
    CONDITIONS.iter().find(|(_, _, ids)| ids.contains(&id)).map(|(k, l, _)| (*k, *l))
}

/// Erlaubte Zustands-IDs bis einschließlich `min` (z. B. „new_other“ → Neu und Neu (Sonstige)).
fn allowed_conditions(min: &str) -> Vec<u32> {
    let last = CONDITIONS.iter().position(|(k, _, _)| *k == min).unwrap_or(1);
    CONDITIONS[..=last].iter().flat_map(|(_, _, ids)| ids.iter().copied()).collect()
}

/// Ein passendes Angebot aus der Suche (ohne Verkäufernamen).
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub price: f64,
    /// `None` = Versandkosten unbekannt (Angebot wird gezeigt, löst aber keinen Alarm aus)
    pub shipping: Option<f64>,
    pub condition: &'static str,
    pub condition_label: &'static str,
    pub business: bool,
    pub feedback_percent: Option<f64>,
    pub feedback_score: Option<i64>,
    pub url: String,
}

impl Item {
    pub fn total(&self) -> Option<f64> {
        self.shipping.map(|s| self.price + s)
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', ".").parse().ok(),
        _ => None,
    }
}

/// Liest `itemSummaries` einer Suchantwort. Varianten-Angebote (Preisspanne, `itemGroupHref`) und Angebote
/// ohne Euro-Preis fallen heraus.
pub fn parse_items(data: &Value) -> Vec<Item> {
    let mut out = vec![];
    for it in data["itemSummaries"].as_array().into_iter().flatten() {
        if it.get("itemGroupHref").is_some_and(|v| !v.is_null()) {
            continue;
        }
        if it["price"]["currency"].as_str().is_some_and(|c| c != "EUR") {
            continue;
        }
        let Some(price) = number(&it["price"]["value"]) else { continue };
        let id = it["itemId"].as_str().unwrap_or_default().to_string();
        let condition_id = it["conditionId"].as_str().and_then(|c| c.parse().ok()).or_else(|| it["conditionId"].as_u64().map(|c| c as u32));
        let Some((condition, condition_label)) = condition_id.and_then(condition_of) else { continue };
        // Versand: günstigste Option mit Kosten; „CALCULATED“ ohne Betrag = unbekannt
        let shipping = it["shippingOptions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| number(&o["shippingCost"]["value"]))
            .min_by(|a, b| a.total_cmp(b));
        let seller = &it["seller"];
        out.push(Item {
            id,
            title: it["title"].as_str().unwrap_or_default().to_string(),
            price,
            shipping,
            condition,
            condition_label,
            business: seller["sellerAccountType"].as_str() == Some("BUSINESS"),
            feedback_percent: number(&seller["feedbackPercentage"]),
            feedback_score: seller["feedbackScore"].as_i64(),
            url: it["itemWebUrl"].as_str().unwrap_or_default().to_string(),
        });
    }
    out
}

/// Filter je Gerät (Optionen der Quelle).
#[derive(Clone, Debug)]
pub struct Filters {
    pub min_condition: String,
    pub include_private: bool,
    pub min_feedback_percent: f64,
    pub min_feedback_score: i64,
    pub only_germany: bool,
    pub price_floor_percent: f64,
    pub exclude_words: Vec<String>,
}

impl Filters {
    pub fn of(watch: &Watch) -> Self {
        let cfg = watch.source("ebay");
        Filters {
            min_condition: cfg.opt_str("min_condition", "new_other").to_string(),
            include_private: cfg.opt_bool("include_private", true),
            min_feedback_percent: cfg.opt_f64("min_feedback_percent", 98.0),
            min_feedback_score: cfg.opt_f64("min_feedback_score", 10.0) as i64,
            only_germany: cfg.opt_bool("only_germany", true),
            price_floor_percent: cfg.opt_f64("price_floor_percent", 40.0).clamp(0.0, 100.0),
            exclude_words: cfg
                .opt_str("exclude_words", "")
                .split([',', ';'])
                .map(|w| w.trim().to_lowercase())
                .filter(|w| !w.is_empty())
                .collect(),
        }
    }
}

/// Passt das Angebot zum Gerät und zu den Filtern? Name: wie bei den Shops (Modellnummer, Speichergröße,
/// Zubehör/Defekt/Miete ausgeschlossen), zusätzlich eigene Ausschlusswörter, Verkäufer und Preisuntergrenze.
pub fn accept(item: &Item, names: &[String], filters: &Filters, target: f64) -> bool {
    let title = item.title.to_lowercase();
    if filters.exclude_words.iter().any(|w| title.contains(w.as_str())) {
        return false;
    }
    if !names.iter().any(|n| !facts_conflict(n, &item.title) && name_match(n, &item.title) >= NAME_MATCH_MIN) {
        return false;
    }
    if !filters.include_private && !item.business {
        return false;
    }
    if item.feedback_percent.is_some_and(|p| p < filters.min_feedback_percent) || item.feedback_score.is_some_and(|s| s < filters.min_feedback_score) {
        return false;
    }
    if !allowed_conditions(&filters.min_condition).iter().any(|id| condition_of(*id).map(|c| c.0) == Some(item.condition)) {
        return false;
    }
    target <= 0.0 || item.price >= target * filters.price_floor_percent / 100.0
}

/// Filter-Ausdruck der Browse API.
pub fn filter_expr(filters: &Filters, target: f64) -> String {
    let conditions: Vec<String> = allowed_conditions(&filters.min_condition).iter().map(u32::to_string).collect();
    let mut parts = vec![
        "buyingOptions:{FIXED_PRICE|BEST_OFFER}".to_string(),
        format!("conditionIds:{{{}}}", conditions.join("|")),
        "deliveryCountry:DE".to_string(),
    ];
    if target > 0.0 && filters.price_floor_percent > 0.0 {
        parts.push(format!("price:[{:.0}..]", (target * filters.price_floor_percent / 100.0).floor()));
        parts.push("priceCurrency:EUR".to_string());
    }
    if filters.only_germany {
        parts.push("itemLocationCountry:DE".to_string());
    }
    parts.join(",")
}

struct Token {
    key: String,
    value: String,
    expires: Instant,
}

/// Angebote im Arbeitsspeicher je Gerät (für „Alle Angebote“), nie auf der Platte.
type Cache = Mutex<HashMap<String, (Instant, StoreState)>>;

pub struct Ebay {
    api: String,
    client: reqwest::Client,
    token: Mutex<Option<Token>>,
    cache: Cache,
}

impl Default for Ebay {
    fn default() -> Self {
        Self::new(API)
    }
}

impl Ebay {
    pub fn new(api: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("deal-alarm/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("HTTP-Client");
        Ebay { api: api.trim_end_matches('/').to_string(), client, token: Mutex::new(None), cache: Mutex::new(HashMap::new()) }
    }

    fn limiter(&self) -> Arc<AdaptiveLimiter> {
        // Standardlimit 5.000 Aufrufe pro Tag; 30 je Minute reichen für viele Geräte und bleiben weit darunter
        ratelimit::get_limiter("api.ebay.com", 30.0, 2.0)
    }

    pub fn configured(settings: &Settings) -> bool {
        !settings.ebay_client_id.trim().is_empty() && !settings.ebay_client_secret.trim().is_empty()
    }

    /// Erkennt typische Verwechslungen an der Form der Schlüssel, bevor eBay gefragt wird.
    /// App-ID: `Name-App-PRD-…`, Cert-ID: `PRD-…`, Dev-ID: eine UUID (wird hier nicht gebraucht).
    pub fn key_problem(settings: &Settings) -> Option<String> {
        let (id, secret) = (settings.ebay_client_id.trim(), settings.ebay_client_secret.trim());
        let uuid = |v: &str| v.len() == 36 && v.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && v.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        if id.contains("-SBX-") || secret.starts_with("SBX-") {
            return Some("Das ist ein Sandbox-Schlüssel (SBX). Deal-Alarm braucht den Produktionsschlüssel: im eBay-Developer-Konto unter \
                 „Application Keys“ die rechte Spalte „Production“ verwenden (App-ID enthält „-PRD-“, Cert-ID beginnt mit „PRD-“)."
                .into());
        }
        if (id.starts_with("PRD-") || id.starts_with("SBX-")) && secret.contains("-PRD-") {
            return Some("App-ID und Cert-ID sind vertauscht: Die App-ID (Client ID) enthält „-PRD-“, die Cert-ID (Client Secret) beginnt mit „PRD-“.".into());
        }
        if uuid(id) || uuid(secret) {
            return Some("Das sieht nach der Dev-ID aus – die wird nicht gebraucht. Eintragen: App-ID (Client ID, enthält „-PRD-“) \
                 und Cert-ID (Client Secret, beginnt mit „PRD-“)."
                .into());
        }
        if id.chars().any(char::is_whitespace) || secret.chars().any(char::is_whitespace) {
            return Some("In App-ID oder Cert-ID steckt ein Leerzeichen oder Zeilenumbruch – bitte ohne Leerzeichen neu einfügen.".into());
        }
        None
    }

    /// App-Token (Client-Credentials), im Speicher bis kurz vor Ablauf.
    async fn token(&self, settings: &Settings, fresh: bool) -> Result<String, CheckError> {
        let key = format!("{}:{}", settings.ebay_client_id.trim(), settings.ebay_client_secret.trim());
        if !fresh {
            if let Some(t) = self.token.lock().unwrap().as_ref().filter(|t| t.key == key && t.expires > Instant::now()) {
                return Ok(t.value.clone());
            }
        }
        let limiter = self.limiter();
        let url = format!("{}/identity/v1/oauth2/token", self.api);
        let body = format!("grant_type=client_credentials&scope={}", urlencoding::encode(SCOPE));
        let response = ratelimit::send(
            &limiter,
            || {
                self.client
                    .post(&url)
                    .basic_auth(settings.ebay_client_id.trim(), Some(settings.ebay_client_secret.trim()))
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(body.clone())
            },
            ratelimit::THROTTLE_STATUS,
            2,
        )
        .await
        .map_err(|_| CheckError::RateLimited("eBay drosselt die Anmeldung (HTTP 429/503) – später erneut versuchen.".into()))?;
        let status = response.status().as_u16();
        if status == 400 || status == 401 {
            // eBays eigene Begründung mitgeben (z. B. invalid_client, invalid_scope), Schlüssel stehen darin nie
            let data: Value = response.json().await.unwrap_or_default();
            let code = data["error"].as_str().unwrap_or_default().to_string();
            let reason = data["error_description"].as_str().unwrap_or_default().chars().take(200).collect::<String>();
            let hint = match code.as_str() {
                "invalid_client" => "eBay kennt diese Kombination aus App-ID und Cert-ID nicht. Häufige Ursachen: Cert-ID nicht \
                    vollständig kopiert, Schlüssel einer anderen App, oder der Produktionsschlüssel ist noch nicht freigeschaltet \
                    (eBay schaltet ihn erst frei, wenn unter „Alerts & Notifications“ die Benachrichtigung über Kontolöschungen \
                    eingerichtet oder die Befreiung davon bestätigt ist).",
                "invalid_scope" => "Der Schlüssel hat keinen Zugriff auf die öffentlichen Buy-Daten (Scope api_scope) – im \
                    Developer-Konto prüfen, ob der Produktionsschlüssel aktiv ist.",
                _ => "App-ID oder Cert-ID stimmen nicht, oder der Produktionsschlüssel ist noch nicht freigeschaltet.",
            };
            let detail = match (code.is_empty(), reason.is_empty()) {
                (true, _) => format!("HTTP {status}"),
                (false, true) => format!("HTTP {status}, {code}"),
                (false, false) => format!("HTTP {status}, {code}: {reason}"),
            };
            return Err(CheckError::Other(format!("eBay lehnt die Anmeldung ab ({detail}). {hint}")));
        }
        if !response.status().is_success() {
            return Err(CheckError::Other(format!("eBay-Anmeldung fehlgeschlagen (HTTP {status})")));
        }
        let data: Value = response.json().await.map_err(|e| CheckError::Other(format!("eBay-Anmeldung: {e}")))?;
        let value = data["access_token"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| CheckError::Other("eBay-Anmeldung ohne Token".into()))?;
        let secs = data["expires_in"].as_u64().unwrap_or(7200).saturating_sub(120).max(60);
        *self.token.lock().unwrap() = Some(Token { key, value: value.to_string(), expires: Instant::now() + Duration::from_secs(secs) });
        Ok(value.to_string())
    }

    /// Eine Suche; bei abgelaufenem Token (HTTP 401) genau einmal neu anmelden.
    pub async fn search(&self, settings: &Settings, q: &str, filter: &str, limit: u32) -> Result<Vec<Item>, CheckError> {
        let url = format!("{}/buy/browse/v1/item_summary/search", self.api);
        let limit = limit.to_string();
        let context = match settings.plz.trim() {
            plz if plz.len() == 5 => format!("contextualLocation=country%3DDE%2Czip%3D{plz}"),
            _ => "contextualLocation=country%3DDE".to_string(),
        };
        let limiter = self.limiter();
        for attempt in 0..2 {
            let token = self.token(settings, attempt > 0).await?;
            let query = [("q", q), ("filter", filter), ("sort", "price"), ("limit", limit.as_str())];
            let response = ratelimit::send(
                &limiter,
                || {
                    self.client
                        .get(&url)
                        .query(&query)
                        .bearer_auth(&token)
                        .header("X-EBAY-C-MARKETPLACE-ID", MARKETPLACE)
                        .header("X-EBAY-C-ENDUSERCTX", &context)
                },
                ratelimit::THROTTLE_STATUS,
                2,
            )
            .await
            .map_err(|_| CheckError::RateLimited("eBay drosselt die Anfragen (HTTP 429/503) – später erneut versuchen.".into()))?;
            match response.status().as_u16() {
                401 if attempt == 0 => continue,
                403 => {
                    return Err(CheckError::Other(
                        "eBay verweigert die Suche (HTTP 403): Der Schlüssel ist gültig, aber für die Browse API nicht freigegeben. \
                         Im eBay Developers Program die Kontolöschungs-Benachrichtigung einrichten bzw. davon befreien lassen \
                         und ggf. die Freigabe für die Buy APIs beantragen."
                            .into(),
                    ))
                }
                s if !(200..300).contains(&s) => return Err(CheckError::Other(format!("eBay-Suche fehlgeschlagen (HTTP {s})"))),
                _ => {}
            }
            let data: Value = response.json().await.map_err(|e| CheckError::Other(format!("eBay-Antwort unlesbar: {e}")))?;
            return Ok(parse_items(&data));
        }
        Err(CheckError::Other("eBay lehnt das Token ab (HTTP 401) – App-ID und Cert-ID prüfen.".into()))
    }

    /// Verbindungstest für die Einstellungen: Anmeldung und eine Suche.
    pub async fn test(&self, settings: &Settings) -> Result<String, String> {
        if !Self::configured(settings) {
            return Err("App-ID und Cert-ID eintragen und speichern".into());
        }
        if let Some(problem) = Self::key_problem(settings) {
            return Err(problem);
        }
        let items = self.search(settings, "Samsung SSD", "buyingOptions:{FIXED_PRICE},deliveryCountry:DE", 3).await.map_err(|e| e.message().to_string())?;
        Ok(format!("Verbindung steht – Browse API antwortet ({} Testangebote für „Samsung SSD“).", items.len()))
    }

    fn remember(&self, watch_id: &str, state: StoreState) {
        let mut cache = self.cache.lock().unwrap();
        cache.retain(|_, (t, _)| t.elapsed().as_secs_f64() < MAX_AGE_HOURS * 3600.0);
        cache.insert(watch_id.to_string(), (Instant::now(), state));
    }
}

/// Suchbegriffe: EAN (als Freitext, `gtin` nimmt nur UPC), Gerätename und – falls eingetragen – Modellreihe.
pub fn queries(watch: &Watch) -> Vec<String> {
    let cfg = watch.source("ebay");
    if !cfg.query.trim().is_empty() {
        return vec![cfg.query.trim().to_string()];
    }
    let mut out: Vec<String> = vec![];
    let mut push = |q: &str| {
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if q.len() >= 3 && !out.iter().any(|x| x.eq_ignore_ascii_case(&q)) {
            out.push(q);
        }
    };
    push(watch.ean.trim());
    push(watch.name.trim());
    if let Some(f) = super::family::search_term(&watch.family) {
        push(&f);
    }
    out
}

fn offer_of(item: &Item) -> Offer {
    let seller = match (item.business, item.feedback_percent) {
        (b, Some(p)) => format!("{} · {}% positiv", if b { "gewerblich" } else { "privat" }, format!("{p:.1}").replace('.', ",")),
        (b, None) => (if b { "gewerblich" } else { "privat" }).to_string(),
    };
    Offer {
        price: item.price,
        shipping: item.shipping,
        total_price: item.total().unwrap_or(item.price),
        availability: Some(format!(
            "{} · {seller}{} · {}",
            item.condition_label,
            if item.shipping.is_none() { " · Versand unbekannt" } else { "" },
            item.title
        )),
        title: Some(item.title.clone()),
        url: Some(item.url.clone()),
        condition: Some(item.condition.to_string()),
        ..Default::default()
    }
}

fn euro(v: f64) -> String {
    format!("{v:.2} €").replace('.', ",")
}

#[async_trait]
impl Source for Ebay {
    fn id(&self) -> &'static str {
        "ebay"
    }
    fn label(&self) -> &'static str {
        "eBay"
    }
    fn query_label(&self) -> &'static str {
        "Eigener Suchbegriff (optional)"
    }
    fn query_placeholder(&self) -> &'static str {
        "leer = EAN und Gerätename"
    }
    fn is_marketplace(&self) -> bool {
        true
    }
    fn ready(&self, settings: &Settings) -> bool {
        Self::configured(settings)
    }
    fn own_interval_minutes(&self, settings: &Settings) -> Option<i64> {
        Some(settings.ebay_interval_minutes.clamp(15, 24 * 60))
    }
    fn max_age_hours(&self) -> Option<f64> {
        Some(MAX_AGE_HOURS)
    }
    fn keeps_offers(&self) -> bool {
        false
    }
    async fn test_connection(&self, settings: &Settings) -> Option<Result<String, String>> {
        Some(self.test(settings).await)
    }
    fn volatile_state(&self, watch_id: &str) -> Option<StoreState> {
        let cache = self.cache.lock().unwrap();
        cache.get(watch_id).filter(|(t, _)| t.elapsed().as_secs_f64() < MAX_AGE_HOURS * 3600.0).map(|(_, s)| s.clone())
    }

    fn options(&self) -> Vec<OptionDef> {
        vec![
            OptionDef::select("min_condition", "Zustand mindestens", "new_other", CONDITIONS.iter().map(|(k, l, _)| (*k, *l)).collect()),
            OptionDef::bool("include_private", "Auch private Verkäufer", true),
            OptionDef::number("min_feedback_percent", "Verkäuferbewertung mindestens (% positiv)", 98.0),
            OptionDef::number("min_feedback_score", "Verkäufer mit mindestens so vielen Bewertungen", 10.0),
            OptionDef::bool("only_germany", "Nur Artikel mit Standort Deutschland", true),
            OptionDef::number("price_floor_percent", "Preisuntergrenze (% vom Wunschpreis, hält Zubehör fern)", 40.0),
            OptionDef::text("exclude_words", "Ausschlusswörter (mit Komma getrennt)", ""),
        ]
    }

    fn is_active(&self, watch: &Watch) -> bool {
        let cfg = watch.source("ebay");
        cfg.enabled && (!cfg.query.trim().is_empty() || !watch.ean.trim().is_empty() || watch.name.trim().chars().count() >= 3)
    }

    async fn check(&self, watch: &Watch, settings: &Settings, _state: StoreState, _progress: &mut ScanReporter) -> Result<(ShopResult, StoreState), CheckError> {
        if !Self::configured(settings) {
            return Err(CheckError::Other("eBay ist nicht eingerichtet (App-ID und Cert-ID in den Einstellungen)".into()));
        }
        let filters = Filters::of(watch);
        let filter = filter_expr(&filters, watch.target_price);
        let names: Vec<String> = std::iter::once(watch.name.clone())
            .chain(super::mydealz::confirmed_title(watch))
            .chain(super::family::search_term(&watch.family))
            .filter(|n| !n.trim().is_empty())
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut items: Vec<Item> = vec![];
        let mut found = 0;
        for q in queries(watch) {
            let hits = self.search(settings, &q, &filter, 100).await?;
            found += hits.len();
            for item in hits {
                if seen.insert(item.id.clone()) && accept(&item, &names, &filters, watch.target_price) {
                    items.push(item);
                }
            }
        }
        items.sort_by(|a, b| a.total().unwrap_or(f64::INFINITY).total_cmp(&b.total().unwrap_or(f64::INFINITY)).then(a.price.total_cmp(&b.price)));
        crate::info!("eBay · {}: {found} Treffer, {} passend", watch.name, items.len());

        let checked = now_iso();
        let mut state = StoreState::default();
        for item in &items {
            let entry = StoreEntry { name: "eBay".into(), checked: checked.clone(), coordinates: None, offer: Some(offer_of(item)) };
            state.stores.insert(format!("ebay_{}", item.id), entry);
        }
        self.remember(&watch.id, state.clone());

        // Nur Angebote mit bekannten Versandkosten zählen für Preis und Alarm
        let priced: Vec<&Item> = items.iter().filter(|i| i.shipping.is_some()).collect();
        let Some(best) = priced.first() else {
            let detail = if items.is_empty() { "Kein passendes Angebot".to_string() } else { format!("{} Angebote ohne Versandangabe", items.len()) };
            return Ok((ShopResult { available: false, detail, ..Default::default() }, StoreState::default()));
        };
        let total = best.total().unwrap_or(best.price);
        let mut detail = format!(
            "{}, {}{}",
            best.condition_label,
            if best.business { "gewerblich" } else { "privat" },
            if items.len() > 1 { format!(" · {} passende Angebote", items.len()) } else { String::new() }
        );
        // Im Alarm bis zu drei Angebote unter dem Wunschpreis nennen
        let more: Vec<String> = priced
            .iter()
            .skip(1)
            .filter(|i| watch.target_price > 0.0 && i.total().unwrap_or(f64::INFINITY) <= watch.target_price)
            .take(ALARM_OFFERS - 1)
            .map(|i| format!("{} ({})", euro(i.total().unwrap_or(i.price)), i.condition_label))
            .collect();
        if !more.is_empty() {
            detail.push_str(&format!(" · weitere unter Wunschpreis: {}", more.join(", ")));
        }
        let result = ShopResult {
            title: best.title.clone(),
            url: best.url.clone(),
            price: Some(total),
            available: true,
            detail,
            offer_id: Some(best.id.clone()),
            ..Default::default()
        };
        Ok((result, StoreState::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::SourceConfig;
    use axum::{extract::Query, http::HeaderMap, routing::{get, post}, Json, Router};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Testdaten sind erfunden (keine echten API-Antworten im öffentlichen Repo).
    fn summary(id: &str, title: &str, price: f64, shipping: Option<f64>, condition: &str, business: bool, feedback: f64) -> Value {
        let mut v = json!({"itemId": id, "title": title, "price": {"value": format!("{price:.2}"), "currency": "EUR"},
            "conditionId": condition, "itemWebUrl": format!("https://www.ebay.de/itm/{id}"),
            "seller": {"username": "geheim_123", "feedbackPercentage": format!("{feedback:.1}"), "feedbackScore": 250,
                       "sellerAccountType": if business { "BUSINESS" } else { "INDIVIDUAL" }}});
        if let Some(s) = shipping {
            v["shippingOptions"] = json!([{"shippingCostType": "FIXED", "shippingCost": {"value": format!("{s:.2}"), "currency": "EUR"}}]);
        }
        v
    }

    fn ssd_watch() -> Watch {
        let mut w = Watch { id: "w1".into(), name: "Samsung 990 PRO 1TB".into(), ean: "8806094215038".into(), target_price: 200.0, ..Default::default() };
        w.sources.insert("ebay".into(), SourceConfig { enabled: true, ..Default::default() });
        w
    }

    #[test]
    fn parses_filters_and_never_keeps_seller_names() {
        let data = json!({"itemSummaries": [
            summary("1", "Samsung 990 PRO 1TB NVMe M.2 SSD", 189.0, Some(0.0), "1000", true, 99.5),
            summary("2", "Samsung 990 PRO 1TB", 170.0, None, "1500", false, 100.0),
            summary("3", "Samsung 990 PRO 1TB defekt", 50.0, Some(5.0), "7000", false, 100.0),
            {"itemId": "4", "title": "Samsung 990 PRO 1TB & 4TB", "price": {"value": "200.00", "currency": "EUR"}, "conditionId": "1000",
             "itemGroupHref": "https://api.ebay.com/buy/browse/v1/item/get_items_by_item_group?item_group_id=4"},
        ]});
        let items = parse_items(&data);
        assert_eq!(items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["1", "2"], "defekt (7000) und Varianten-Angebot fallen heraus");
        assert_eq!((items[0].total(), items[0].business, items[0].condition), (Some(189.0), true, "new"));
        assert_eq!((items[1].shipping, items[1].condition_label), (None, "Neu (Sonstige)"));
        assert!(!format!("{items:?}").contains("geheim_123"), "kein eBay-Nutzername");
        assert!(!format!("{:?}", offer_of(&items[1])).contains("geheim_123"));

        let w = ssd_watch();
        let names = vec![w.name.clone()];
        let f = Filters::of(&w);
        assert!(accept(&items[0], &names, &f, 200.0));
        let rent = Item { title: "Samsung 990 PRO 1TB mieten".into(), ..items[0].clone() };
        let other = Item { title: "Samsung 980 PRO 1TB".into(), ..items[0].clone() };
        let cheap = Item { price: 60.0, ..items[0].clone() };
        let bad_seller = Item { feedback_percent: Some(95.0), ..items[0].clone() };
        let used = Item { condition: "good", condition_label: "Gut", ..items[0].clone() };
        for (item, why) in [(&rent, "Miete"), (&other, "anderes Modell"), (&cheap, "unter 40 % vom Wunschpreis"), (&bad_seller, "Bewertung"), (&used, "Zustand")] {
            assert!(!accept(item, &names, &f, 200.0), "{why}");
        }
        let mut w2 = w.clone();
        w2.sources.get_mut("ebay").unwrap().options = json!({"exclude_words": "heatsink, ps5", "include_private": false}).as_object().unwrap().clone();
        let f2 = Filters::of(&w2);
        assert!(!accept(&Item { title: "Samsung 990 PRO 1TB Heatsink".into(), ..items[0].clone() }, &names, &f2, 200.0));
        assert!(!accept(&items[1], &names, &f2, 200.0), "privat ausgeschlossen");

        assert_eq!(
            filter_expr(&f, 200.0),
            "buyingOptions:{FIXED_PRICE|BEST_OFFER},conditionIds:{1000|1500},deliveryCountry:DE,price:[80..],priceCurrency:EUR,itemLocationCountry:DE"
        );
        assert_eq!(queries(&w), ["8806094215038", "Samsung 990 PRO 1TB"]);
    }

    async fn fake_api(items: Value, token_calls: Arc<AtomicUsize>, reject_first_search: bool) -> String {
        let searches = Arc::new(AtomicUsize::new(0));
        let router = Router::new()
            .route("/identity/v1/oauth2/token", post(move |headers: HeaderMap, body: String| {
                let calls = token_calls.clone();
                async move {
                    assert!(headers["authorization"].to_str().unwrap().starts_with("Basic "));
                    assert!(body.contains("grant_type=client_credentials"));
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"access_token": format!("tok{n}"), "expires_in": 7200, "token_type": "Application Access Token"}))
                }
            }))
            .route("/buy/browse/v1/item_summary/search", get(move |headers: HeaderMap, Query(q): Query<HashMap<String, String>>| {
                let (items, searches) = (items.clone(), searches.clone());
                async move {
                    assert_eq!(headers["x-ebay-c-marketplace-id"], MARKETPLACE);
                    assert!(q["filter"].starts_with("buyingOptions:{FIXED_PRICE"), "nur Festpreis");
                    let n = searches.fetch_add(1, Ordering::SeqCst);
                    if reject_first_search && n == 0 {
                        assert_eq!(headers["authorization"], "Bearer tok0");
                        return (axum::http::StatusCode::UNAUTHORIZED, Json(json!({"errors": []})));
                    }
                    (axum::http::StatusCode::OK, Json(json!({"itemSummaries": items})))
                }
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        base
    }

    fn keyed() -> Settings {
        Settings { ebay_client_id: "app-id".into(), ebay_client_secret: "cert-id".into(), ..Default::default() }
    }

    #[test]
    fn recognises_mixed_up_keys() {
        let keys = |id: &str, secret: &str| Settings { ebay_client_id: id.into(), ebay_client_secret: secret.into(), ..Default::default() };
        // erfundene Schlüssel in der Form, die eBay vergibt
        let ok = keys("Erika-DealAlar-PRD-a1b2c3d4e-0f1e2d3c", "PRD-1a2b3c4d5e6f-7a8b-9c0d-1e2f-3a4b");
        assert_eq!(Ebay::key_problem(&ok), None);
        assert!(Ebay::key_problem(&keys("Erika-DealAlar-SBX-a1b2c3d4e-0f1e2d3c", "SBX-1a2b3c4d5e6f-7a8b")).unwrap().contains("Sandbox"));
        assert!(Ebay::key_problem(&keys("PRD-1a2b3c4d5e6f-7a8b-9c0d-1e2f-3a4b", "Erika-DealAlar-PRD-a1b2c3d4e-0f1e2d3c")).unwrap().contains("vertauscht"));
        assert!(Ebay::key_problem(&keys("12345678-abcd-ef01-2345-6789abcdef01", "PRD-1a2b")).unwrap().contains("Dev-ID"));
        assert!(Ebay::key_problem(&keys("Erika-DealAlar-PRD-a1b2 c3d4e", "PRD-1a2b")).unwrap().contains("Leerzeichen"));
    }

    #[tokio::test]
    async fn rejected_login_names_ebays_reason() {
        let router = Router::new().route("/identity/v1/oauth2/token", post(|| async {
            (axum::http::StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_client", "error_description": "client authentication failed"})))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let err = Ebay::new(&base).test(&keyed()).await.unwrap_err();
        assert!(err.contains("invalid_client: client authentication failed") && err.contains("Kontolöschungen"), "{err}");
    }

    #[tokio::test]
    async fn without_keys_there_are_no_requests() {
        let ebay = Ebay::new("http://127.0.0.1:9");
        assert!(!ebay.ready(&Settings::default()));
        let mut reporter = ScanReporter::new("eb", "eBay", "x", None);
        let err = ebay.check(&ssd_watch(), &Settings::default(), StoreState::default(), &mut reporter).await.unwrap_err();
        assert!(err.message().contains("nicht eingerichtet"));
        assert!(ebay.test(&Settings::default()).await.unwrap_err().contains("App-ID"));
    }

    #[tokio::test]
    async fn finds_cheapest_matching_offer_and_keeps_it_in_memory_only() {
        let items = json!([
            summary("11", "Samsung 990 PRO 1TB NVMe M.2 SSD MZ-V9P1T0BW", 199.0, Some(0.0), "1000", true, 99.8),
            summary("12", "Samsung 990 PRO 1 TB M.2 neu OVP", 175.0, Some(4.99), "1500", false, 100.0),
            summary("13", "Samsung 990 PRO 1TB", 150.0, None, "1000", true, 100.0),
            summary("14", "Leerkarton Samsung 990 PRO 1TB", 90.0, Some(2.0), "1000", false, 100.0),
        ]);
        let base = fake_api(items, Arc::new(AtomicUsize::new(0)), false).await;
        let ebay = Ebay::new(&base);
        let mut reporter = ScanReporter::new("eb", "eBay", "x", None);
        let (result, state) = ebay.check(&ssd_watch(), &keyed(), StoreState::default(), &mut reporter).await.unwrap();
        assert_eq!((result.price, result.offer_id.as_deref()), (Some(179.99), Some("12")), "ohne Versandangabe zählt nicht");
        assert!(result.detail.contains("Neu (Sonstige), privat") && result.detail.contains("weitere unter Wunschpreis: 199,00 €"), "{}", result.detail);
        assert!(state.stores.is_empty(), "nichts für die dauerhafte Speicherung");
        let cached = ebay.volatile_state("w1").unwrap();
        assert_eq!(cached.stores.len(), 3, "Leerkarton ausgeschlossen, Angebot ohne Versand sichtbar");
        assert!(ebay.test(&keyed()).await.unwrap().contains("Verbindung steht"));
    }

    #[tokio::test]
    async fn expired_token_is_renewed_exactly_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let base = fake_api(json!([]), calls.clone(), true).await;
        let ebay = Ebay::new(&base);
        let items = ebay.search(&keyed(), "x", "buyingOptions:{FIXED_PRICE|BEST_OFFER}", 10).await.unwrap();
        assert!(items.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2, "erst Token, nach 401 genau ein neues");
        // danach bleibt das Token im Speicher
        ebay.search(&keyed(), "y", "buyingOptions:{FIXED_PRICE|BEST_OFFER}", 10).await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}
