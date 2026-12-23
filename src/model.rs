//! Gemeinsame Datentypen: Angebote, Filialstatus, Prüfergebnisse.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub type Coords = (f64, f64);

/// Ein Angebot einer Filiale / eines Marktes / einer Anbieter-Kategorie.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Offer {
    pub price: f64,
    pub shipping: Option<f64>,
    pub total_price: f64,
    pub online_stock: i64,
    pub store_stock: i64,
    pub on_display: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub availability: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webcode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_km: Option<i64>,
    /// Zustand bei Quellen mit Gebrauchtware (Amazon: new, like_new, very_good, good, acceptable)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    // Beim Auslesen ergänzt (siehe scan::fresh_offers)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<Coords>,
    /// Abholung in einer Filiale im Abhol-Umkreis: Gesamtpreis ohne Versand (siehe scan::apply_pickup)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pickup: bool,
    /// Markt bietet das Angebot nur zum Kauf vor Ort bzw. zur Abholung an, ohne Versand (Prüfbericht B8)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pickup_only: bool,
}

impl Offer {
    pub fn simple(price: f64) -> Self {
        Offer { price, total_price: price, ..Default::default() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct StoreEntry {
    pub name: String,
    pub checked: String,
    pub coordinates: Option<Coords>,
    #[serde(deserialize_with = "offer_or_none")]
    pub offer: Option<Offer>,
}

/// Angebot aus der Datei; eines ohne Preis (null) gilt als „kein Angebot“ statt den Start zu verhindern – ein
/// Preis 0 würde sonst als günstigstes Angebot einen Alarm auslösen.
fn offer_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Offer>, D::Error> {
    match Option::<Value>::deserialize(d)? {
        Some(v) if !v.is_null() && !["price", "total_price"].iter().any(|k| v.get(k).is_some_and(Value::is_null)) => {
            serde_json::from_value(v).map(Some).map_err(serde::de::Error::custom)
        }
        _ => Ok(None),
    }
}

/// Gemerkte Preise je Filiale plus Metadaten des Scans (z. B. Webcodes, Produktpfad).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct StoreState {
    pub meta: Map<String, Value>,
    pub stores: BTreeMap<String, StoreEntry>,
}

impl StoreState {
    pub fn meta_str(&self, key: &str) -> Option<&str> {
        self.meta.get(key).and_then(Value::as_str)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Stats {
    pub planned: usize,
    pub checked: usize,
    pub failed: usize,
    pub aborted: bool,
    pub offers: usize,
    pub total: usize,
    pub known: usize,
    /// Filialen mit Preis, die diesmal nicht abgefragt wurden (Schnellprüfung): letzter Preis gilt weiter
    pub reused: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Suggestion {
    pub url: String,
    pub title: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ShopResult {
    pub title: String,
    pub url: String,
    pub ean: String,
    pub price: Option<f64>,
    pub available: bool,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan: Option<Stats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
    pub checked_at: String,
    pub is_deal: bool,
    pub alerted: bool,
    pub alert_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notified_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify_error: Option<String>,
    /// Letzte Prüfung wurde gesperrt/gedrosselt; Preis und `checked_at` sind vom letzten gültigen Stand (Prüfbericht B7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// Kennung des günstigsten Einzelangebots (eBay-Artikelnummer) – bei Marktplätzen ist jedes Angebot ein Einzelstück
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<String>,
    /// Bereits gemeldete Einzelangebote (höchstens [`ALERTED_OFFERS_MAX`]); ein anderes Angebot meldet sich erneut
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerted_offers: Vec<String>,
}

pub const ALERTED_OFFERS_MAX: usize = 50;

impl ShopResult {
    /// Was von einem Ergebnis ohne dauerhafte Speicherung (eBay) bleibt: nur der Alarmstatus.
    pub fn alarm_state_only(&self) -> ShopResult {
        ShopResult {
            alerted: self.alerted,
            alert_price: self.alert_price,
            alerted_offers: self.alerted_offers.clone(),
            offer_id: self.offer_id.clone(),
            ..Default::default()
        }
    }
}

impl ShopResult {
    pub fn error(message: impl Into<String>) -> Self {
        ShopResult { error: Some(message.into()), ..Default::default() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryEntry {
    pub time: String,
    pub shop: String,
    #[serde(deserialize_with = "crate::util::f64_or_zero")]
    pub price: f64,
}

/// Fehler einer Shop-Prüfung.
#[derive(Debug, Clone)]
pub enum CheckError {
    /// Produkt nicht (eindeutig) gefunden – alte Filialpreise gehören evtl. zu einem anderen Produkt.
    Lookup { message: String, suggestion: Option<Suggestion> },
    /// Der Shop blockiert oder drosselt.
    RateLimited(String),
    Other(String),
}

impl CheckError {
    pub fn lookup(message: impl Into<String>) -> Self {
        CheckError::Lookup { message: message.into(), suggestion: None }
    }
    pub fn message(&self) -> &str {
        match self {
            CheckError::Lookup { message, .. } => message,
            CheckError::RateLimited(m) | CheckError::Other(m) => m,
        }
    }
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl From<reqwest::Error> for CheckError {
    fn from(e: reqwest::Error) -> Self {
        CheckError::Other(e.to_string())
    }
}

impl From<crate::ratelimit::RateLimited> for CheckError {
    fn from(e: crate::ratelimit::RateLimited) -> Self {
        CheckError::RateLimited(e.0)
    }
}
