//! Weboberfläche und REST-API des Deal-Alarms.

use crate::checker::{Engine, Scheduler};
use crate::model::Offer;
use crate::shops::{self, common::plz_coordinates, expert, ResolveError};
use crate::storage::{Settings, SourceConfig, Storage, Watch};
use crate::util::age_hours;
use crate::clientip::{self, ClientIp, LoginCheck, LoginGuard, TrustedProxies};
use crate::{activity, notifier, ratelimit, scan, warn};
use axum::extract::connect_info::MockConnectInfo;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

const INDEX_HTML: &str = include_str!("../assets/index.html");
/// Module der Oberfläche (assets/js), werden beim Bauen eingebettet.
const JS_MODULES: &[(&str, &str)] = &[
    ("main.js", include_str!("../assets/js/main.js")),
    ("core.js", include_str!("../assets/js/core.js")),
    ("board.js", include_str!("../assets/js/board.js")),
    ("stores.js", include_str!("../assets/js/stores.js")),
    ("watch.js", include_str!("../assets/js/watch.js")),
    ("settings.js", include_str!("../assets/js/settings.js")),
    ("log.js", include_str!("../assets/js/log.js")),
];

/// Schriften (IBM Plex, SIL Open Font License, siehe assets/fonts/OFL.txt).
const FONTS: &[(&str, &[u8])] = &[
    ("ibm-plex-sans-latin-400-normal.woff2", include_bytes!("../assets/fonts/ibm-plex-sans-latin-400-normal.woff2")),
    ("ibm-plex-sans-latin-500-normal.woff2", include_bytes!("../assets/fonts/ibm-plex-sans-latin-500-normal.woff2")),
    ("ibm-plex-sans-latin-600-normal.woff2", include_bytes!("../assets/fonts/ibm-plex-sans-latin-600-normal.woff2")),
    ("ibm-plex-sans-condensed-latin-500-normal.woff2", include_bytes!("../assets/fonts/ibm-plex-sans-condensed-latin-500-normal.woff2")),
    ("ibm-plex-sans-condensed-latin-600-normal.woff2", include_bytes!("../assets/fonts/ibm-plex-sans-condensed-latin-600-normal.woff2")),
];

/// App-Icons (Home-Bildschirm, Favicon) und Web-App-Manifest.
const ICONS: &[(&str, &[u8])] = &[
    ("apple-touch-icon.png", include_bytes!("../assets/icons/apple-touch-icon.png")),
    ("icon-192.png", include_bytes!("../assets/icons/icon-192.png")),
    ("icon-512.png", include_bytes!("../assets/icons/icon-512.png")),
    ("icon-maskable-512.png", include_bytes!("../assets/icons/icon-maskable-512.png")),
    ("favicon-32.png", include_bytes!("../assets/icons/favicon-32.png")),
];
const MANIFEST: &str = include_str!("../assets/manifest.webmanifest");
const SERVICE_WORKER: &str = include_str!("../assets/sw.js");

async fn icon_file(Path(name): Path<String>) -> Response {
    match ICONS.iter().find(|(n, _)| *n == name) {
        Some((_, bytes)) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")], *bytes).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn font_file(Path(name): Path<String>) -> Response {
    match FONTS.iter().find(|(n, _)| *n == name) {
        // Schriftdateien ändern sich nie unter demselben Namen: ein Jahr im Browser behalten
        Some((_, bytes)) => ([(header::CONTENT_TYPE, "font/woff2"), (header::CACHE_CONTROL, "public, max-age=31536000, immutable")], *bytes).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn js_module(Path(name): Path<String>) -> Response {
    match JS_MODULES.iter().find(|(n, _)| *n == name) {
        Some((_, code)) => ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], *code).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
const STYLE_CSS: &str = include_str!("../assets/style.css");
const TOKEN_MASK: &str = "••••";

/// Einstellungen mit Zugangsdaten: werden verdeckt angezeigt und bleiben beim Speichern von „••••“ unverändert.
const SECRET_SETTINGS: &[&str] = &["ntfy_token", "ha_token", "smtp_password", "gotify_token", "telegram_token", "matrix_token", "discord_webhook", "ebay_client_secret"];

#[derive(Clone)]
pub struct AppState {
    pub storage: Arc<Storage>,
    pub engine: Arc<Engine>,
    pub scheduler: Arc<Scheduler>,
    pub client: reqwest::Client,
    /// Basic Auth (Benutzer, Passwort), wenn `UI_PASSWORD` gesetzt ist
    pub auth: Option<(String, String)>,
    /// Reverse-Proxys, deren `X-Forwarded-For` ausgewertet wird (`TRUSTED_PROXIES`)
    pub trusted_proxies: Arc<TrustedProxies>,
    pub login_guard: Arc<LoginGuard>,
}

pub struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(message: impl Into<String>) -> Self {
        ApiError(StatusCode::BAD_REQUEST, message.into())
    }
    fn not_found() -> Self {
        ApiError(StatusCode::NOT_FOUND, "Nicht gefunden".into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

/// Ermittelt die echte Besucher-IP (auch hinter Pangolin & Co.) und legt sie in die Request-Extensions.
async fn client_ip(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let extensions = request.extensions();
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip())
        // In Tests setzt MockConnectInfo die Verbindungsadresse
        .or_else(|| extensions.get::<MockConnectInfo<SocketAddr>>().map(|info| info.0.ip()))
        .unwrap_or_else(clientip::unspecified);
    let client = clientip::resolve(peer, request.headers(), &state.trusted_proxies);
    request.extensions_mut().insert(client);
    next.run(request).await
}

async fn basic_auth(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let Some((user, password)) = &state.auth else { return next.run(request).await };
    // Ohne Anmeldung: Gesundheitscheck sowie Icons und Manifest (iOS lädt sie ohne Zugangsdaten)
    let path = request.uri().path();
    if path == "/healthz" || path == "/manifest.webmanifest" || path == "/apple-touch-icon.png" || path == "/favicon.ico" || path.starts_with("/static/icons/") {
        return next.run(request).await;
    }
    let ip = request.extensions().get::<ClientIp>().map(|c| c.ip).unwrap_or_else(clientip::unspecified);
    if let LoginCheck::Locked(remaining) = state.login_guard.check(ip) {
        let minutes = remaining.as_secs().div_ceil(60);
        return (StatusCode::TOO_MANY_REQUESTS, format!("Zu viele fehlgeschlagene Anmeldungen – bitte in {minutes} Min. erneut versuchen"))
            .into_response();
    }
    let given = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|v| base64::engine::general_purpose::STANDARD.decode(v.trim()).ok())
        .and_then(|v| String::from_utf8(v).ok());
    if let Some((u, p)) = given.as_deref().and_then(|g| g.split_once(':')) {
        // Beide Vergleiche immer ausführen
        let (user_ok, password_ok) = (constant_time_eq(u, user), constant_time_eq(p, password));
        if user_ok && password_ok {
            state.login_guard.succeeded(ip);
            return next.run(request).await;
        }
        // Nur echte Fehlversuche zählen, nicht die erste Anfrage des Browsers ohne Zugangsdaten
        warn!("Anmeldung fehlgeschlagen (Benutzer „{u}“) von {ip}");
        if state.login_guard.failed(ip) {
            warn!("{ip} nach wiederholten Fehlversuchen für 15 Minuten gesperrt");
        }
    }
    (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Basic realm=\"Deal-Alarm\"")], "Anmeldung erforderlich").into_response()
}

/// Schutz vor CSRF: Schreibende Anfragen, die ein Browser von einer fremden Website aus schickt, werden
/// abgewiesen (`Sec-Fetch-Site: cross-site`). Außerdem muss ein Inhalt als JSON gekennzeichnet sein – ein
/// fremdes Formular kann nur `text/plain` & Co. senden, ohne vorher um Erlaubnis zu fragen.
async fn same_site_writes(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    if !matches!(method, axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS) {
        let headers = request.headers();
        if headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) == Some("cross-site") {
            return (StatusCode::FORBIDDEN, Json(json!({"error": "Anfrage von einer fremden Website abgelehnt"}))).into_response();
        }
        let has_body = headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .map_or(headers.contains_key(header::TRANSFER_ENCODING), |n| n > 0);
        let is_json = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.to_ascii_lowercase().starts_with("application/json"));
        if has_body && !is_json {
            return (StatusCode::UNSUPPORTED_MEDIA_TYPE, Json(json!({"error": "Bitte Daten als JSON senden (Content-Type: application/json)"}))).into_response();
        }
    }
    next.run(request).await
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { Json(json!({"ok": true})) }))
        .route("/api/version", get(|| async { Json(crate::util::build_info()) }))
        .route("/", get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], INDEX_HTML) }))
        .route("/static/js/{name}", get(js_module))
        .route("/static/fonts/{name}", get(font_file))
        .route("/static/icons/{name}", get(icon_file))
        .route("/manifest.webmanifest", get(|| async { ([(header::CONTENT_TYPE, "application/manifest+json")], MANIFEST) }))
        // Service Worker unter der Wurzel, damit er die ganze Oberfläche abdeckt; nie lange zwischenspeichern
        .route("/sw.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], SERVICE_WORKER) }))
        .route("/apple-touch-icon.png", get(|| async { icon_file(Path("apple-touch-icon.png".to_string())).await }))
        .route("/favicon.ico", get(|| async { icon_file(Path("favicon-32.png".to_string())).await }))
        .route("/static/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLE_CSS) }))
        .route("/api/state", get(get_state_cached))
        .route("/api/family", get(family_suggestion))
        .route("/api/sources", get(|| async { Json(json!(shops::all().iter().map(|s| s.info()).collect::<Vec<_>>())) }))
        .route("/api/watches", post(create_watch))
        .route("/api/watches/{id}", put(edit_watch).delete(remove_watch))
        .route("/api/watches/{id}/stores", get(store_prices))
        .route("/api/settings", put(put_settings))
        .route("/api/check", post(check_now))
        .route("/api/logs", get(logs))
        .route("/api/test-notify", post(test_notify))
        .route("/api/euronics/stores/preview", post(euronics_preview))
        .route("/api/settings/check", post(check_settings))
        .route("/api/sources/{id}/test", post(test_source))
        .route("/api/sources/{id}/enable", post(enable_source))
        .route("/api/article/resolve", get(resolve_article))
        .route("/api/article/locate", get(locate_article))
        .route("/api/whoami", get(whoami))
        .route("/api/backup", get(backup).post(restore))
        .route("/api/push", get(push_info))
        .route("/api/push/subscribe", post(push_subscribe))
        .route("/api/push/unsubscribe", post(push_unsubscribe))
        .layer(middleware::from_fn(same_site_writes))
        .layer(middleware::from_fn_with_state(state.clone(), basic_auth))
        // äußerste Schicht: Die Besucher-IP steht allen weiteren Schichten zur Verfügung
        .layer(middleware::from_fn_with_state(state.clone(), client_ip))
        .with_state(state)
}

/// Welche IP der Deal-Alarm für die aktuelle Anfrage sieht – zur Kontrolle der Proxy-Einstellung.
async fn whoami(State(state): State<AppState>, request: Request) -> Json<Value> {
    let client = request.extensions().get::<ClientIp>().copied();
    Json(json!({
        "ip": client.map(|c| c.ip.to_string()),
        "peer": client.map(|c| c.peer.to_string()),
        "via_proxy": client.is_some_and(|c| c.via_proxy),
        "header_ignored": client.is_some_and(|c| c.header_ignored),
        "trusted_proxies": state.trusted_proxies.spec(),
    }))
}

// ---------- Eingaben bereinigen ----------

fn number_of(value: &Value) -> Result<f64, ()> {
    match value {
        Value::Number(n) => n.as_f64().ok_or(()),
        Value::String(s) => {
            let s: String = s.trim().trim_end_matches('€').trim().chars().filter(|c| !c.is_whitespace()).collect();
            if s.is_empty() {
                return Ok(0.0);
            }
            // Deutsche Schreibweise: „1.299,50“, „1299,50“, „1.299“; englisch „1299.50“
            let normalized = if s.contains(',') {
                s.replace('.', "").replace(',', ".")
            } else if s.matches('.').count() > 1 || s.split('.').nth(1).is_some_and(|d| d.len() == 3) {
                s.replace('.', "") // Tausenderpunkt(e)
            } else {
                s
            };
            // „NaN“, „inf“ und Überläufe wie „1e400“ sind keine Preise (gespeichert würden sie zu null)
            normalized.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or(())
        }
        Value::Bool(b) => Ok(*b as u8 as f64),
        Value::Null => Ok(0.0),
        _ => Err(()),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::String(s) => matches!(s.trim().to_lowercase().as_str(), "true" | "1" | "on" | "ja"),
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => false,
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Wert passend zum Typ des bisherigen Werts umwandeln (Zahl, Wahrheitswert, Text).
fn coerce_like(existing: &Value, input: &Value, key: &str) -> Result<Value, ApiError> {
    let invalid = || ApiError::bad(format!("Ungültiger Wert für {key}"));
    Ok(match existing {
        Value::Bool(_) => json!(truthy(input)),
        Value::Number(n) if n.is_i64() || n.is_u64() => json!(number_of(input).map_err(|_| invalid())?.round() as i64),
        Value::Number(_) => json!(number_of(input).map_err(|_| invalid())?),
        // Listen (z. B. disabled_sources): Liste von Texten oder kommagetrennter Text
        Value::Array(_) => {
            let items: Vec<String> = match input {
                Value::Array(list) => list.iter().map(text_of).collect(),
                other => text_of(other).split(',').map(str::to_string).collect(),
            };
            json!(items.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>())
        }
        _ => json!(text_of(input)),
    })
}

async fn json_body(request: Request) -> Result<Value, ApiError> {
    let bytes = axum::body::to_bytes(request.into_body(), 1 << 20).await.map_err(|e| ApiError::bad(e.to_string()))?;
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&bytes).map_err(|_| ApiError::bad("Ungültiges JSON"))
}

fn merge_settings(current: &Settings, body: &Value) -> Result<Settings, ApiError> {
    let mut merged = serde_json::to_value(current).unwrap();
    for (key, value) in body.as_object().into_iter().flatten() {
        if SECRET_SETTINGS.contains(&key.as_str()) && value == TOKEN_MASK {
            continue;
        }
        // Push-Anmeldungen nur über /api/push
        if key == "push_subscriptions" {
            continue;
        }
        if let Some(existing) = merged.get(key).cloned() {
            merged[key] = coerce_like(&existing, value, key)?;
        }
    }
    serde_json::from_value(merged).map_err(|e| ApiError::bad(e.to_string()))
}

/// Übernimmt die Angaben aus einem Geräte-Formular (`sources` je Quelle: enabled, query, options).
fn apply_watch_values(watch: &mut Watch, body: &Value) -> Result<(), ApiError> {
    if let Some(v) = body.get("name") {
        watch.name = text_of(v);
    }
    if let Some(v) = body.get("ean") {
        watch.ean = text_of(v);
    }
    if let Some(v) = body.get("enabled") {
        watch.enabled = truthy(v);
    }
    if let Some(v) = body.get("family") {
        let family = text_of(v).trim().to_uppercase();
        let core: String = family.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if !family.is_empty() && core.len() < shops::family::MIN_LEN {
            return Err(ApiError::bad(format!(
                "Die Modellreihe „{family}“ ist zu kurz – bitte mit Größe angeben, z. B. OLED65G6 oder GQ65S95H"
            )));
        }
        // Reihe muss das Gerät selbst treffen (Prüfbericht B4: 980 PRO beim Gerät 990 PRO), sonst wird nach dem
        // falschen Modell gesucht. Gerätenamen ohne Modellnummer („Fernseher Wohnzimmer“) lassen sich nicht prüfen.
        let name_has_model = watch.name.split(|c: char| !c.is_alphanumeric()).any(|w| w.len() >= 3 && w.chars().any(|c| c.is_ascii_digit()));
        if !family.is_empty() && name_has_model && !shops::family::matches(&family, &watch.name) {
            return Err(ApiError::bad(format!(
                "Die Modellreihe „{family}“ passt nicht zum Gerätenamen „{}“ – bitte prüfen (z. B. Größe oder Modellnummer)",
                watch.name
            )));
        }
        watch.family = family;
    }
    if let Some(v) = body.get("target_price") {
        watch.target_price = number_of(v).map_err(|_| ApiError::bad("Bitte einen gültigen Wunschpreis eingeben, z. B. 199,00"))?;
        if watch.target_price < 0.0 {
            return Err(ApiError::bad("Der Wunschpreis muss größer als 0 sein"));
        }
    }
    for (id, values) in body.get("sources").and_then(Value::as_object).into_iter().flatten() {
        let Some(source) = shops::get(id) else { continue };
        let cfg: &mut SourceConfig = watch.sources.entry(id.clone()).or_default();
        if let Some(v) = values.get("enabled") {
            cfg.enabled = truthy(v);
        }
        if let Some(v) = values.get("query") {
            cfg.query = text_of(v);
        }
        // „Als …-Produkt übernehmen“ bei abweichender EAN: diese Angabe gilt als bestätigte Händler-Variante
        if values.get("confirmed").is_some_and(truthy) {
            cfg.confirmed = cfg.query.clone();
        }
        for def in source.options() {
            if let Some(v) = values.get("options").and_then(|o| o.get(def.key)) {
                let key = format!("{id}.{}", def.key);
                let value = match def.kind {
                    "bool" => json!(truthy(v)),
                    "number" => json!(number_of(v).map_err(|_| ApiError::bad(format!("Ungültiger Wert für {key}")))?),
                    "text" => json!(text_of(v).chars().take(500).collect::<String>()),
                    _ => {
                        let text = text_of(v);
                        if def.choices.iter().any(|(c, _)| *c == text) { json!(text) } else { def.default.clone() }
                    }
                };
                cfg.options.insert(def.key.to_string(), value);
            }
        }
    }
    Ok(())
}

// ---------- Routen ----------

/// Zustand mit ETag: Der Browser fragt mit `If-None-Match` nach und bekommt bei unverändertem Stand
/// nur „304 Not Modified“ – die Oberfläche fragt alle 3 Sekunden, solange Prüfungen laufen.
async fn get_state_cached(State(app): State<AppState>, headers: axum::http::HeaderMap) -> Response {
    let Ok(Json(data)) = get_state(State(app)).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let body = data.to_string();
    let etag = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        body.hash(&mut hasher);
        format!("\"{:016x}\"", hasher.finish())
    };
    let cache = [(header::ETAG, etag.clone()), (header::CACHE_CONTROL, "no-cache".to_string())];
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return (StatusCode::NOT_MODIFIED, cache).into_response();
    }
    (cache, [(header::CONTENT_TYPE, "application/json".to_string())], body).into_response()
}

async fn get_state(State(app): State<AppState>) -> ApiResult {
    let state = app.storage.get_state_summary();
    let mut data = serde_json::to_value(&state).unwrap();
    // Zugangsdaten nie an die Oberfläche: gesetzte Werte werden als „••••“ gezeigt
    for key in SECRET_SETTINGS {
        if data["settings"][key].as_str().is_some_and(|v| !v.is_empty()) {
            data["settings"][key] = json!(TOKEN_MASK);
        }
    }
    // Ganz ausgeschaltete Quellen (Prüfbericht B9): kein alter Fehlertext oder Preis mehr, sondern „ausgeschaltet“
    for watch in data["watches"].as_array_mut().into_iter().flatten() {
        for source in &state.settings.disabled_sources {
            if let Some(r) = watch["results"].get_mut(source.as_str()).and_then(Value::as_object_mut) {
                r.remove("error");
                r.remove("suggestion");
                r.insert("price".into(), Value::Null);
                r.insert("available".into(), json!(false));
                r.insert("is_deal".into(), json!(false));
                r.insert("detail".into(), json!("In den Einstellungen ausgeschaltet"));
                r.insert("disabled".into(), json!(true));
            }
        }
    }
    // Nicht eingerichtete Quellen (eBay ohne Schlüssel) und abgelaufene Preise von Quellen mit Höchstalter (eBay: 6 Std.)
    for watch in data["watches"].as_array_mut().into_iter().flatten() {
        for source in shops::all() {
            let Some(r) = watch["results"].get_mut(source.id()).and_then(Value::as_object_mut) else { continue };
            let ready = source.ready(&state.settings);
            let expired = source.max_age_hours().is_some_and(|h| {
                r.get("checked_at").and_then(Value::as_str).is_none_or(|t| t.is_empty() || crate::util::age_hours(t) > h)
            });
            if !ready || expired {
                r.remove("error");
                r.remove("suggestion");
                r.insert("price".into(), Value::Null);
                r.insert("available".into(), json!(false));
                r.insert("is_deal".into(), json!(false));
                r.insert("url".into(), json!(""));
                r.insert("title".into(), json!(""));
                if !ready {
                    r.insert("detail".into(), json!("Nicht eingerichtet (Einstellungen → eBay)"));
                    r.insert("disabled".into(), json!(true));
                } else {
                    r.insert("detail".into(), json!(format!("Kein aktuelles Angebot (älter als {} Std.)", source.max_age_hours().unwrap_or(0.0))));
                }
            }
        }
    }
    data["sources_ready"] = json!(shops::all().iter().filter(|s| s.ready(&state.settings)).map(|s| s.id()).collect::<Vec<_>>());
    // Push-Anmeldungen ohne Adressen und Schlüssel: nur Bezeichnung und Datum
    data["settings"]["push_subscriptions"] = json!(state
        .settings
        .push_subscriptions
        .iter()
        .map(|p| json!({"label": p.label_or_host(), "created": p.created}))
        .collect::<Vec<_>>());
    data["scheduler"]["running"] = json!(app.engine.is_running());
    data["scheduler"]["warnings"] = json!(state.settings.schedule_warnings());
    data["build"] = crate::util::build_info();
    data["activity"] = app.engine.status();
    data["limiters"] = json!(ratelimit::snapshots());
    for watch in data["watches"].as_array_mut().into_iter().flatten() {
        // Filialpreise gibt es gesammelt über /api/watches/<id>/stores, der Verlauf wird nicht angezeigt
        if let Some(w) = watch.as_object_mut() {
            w.remove("store_prices");
            w.remove("history");
        }
    }
    Ok(Json(data))
}

#[derive(serde::Deserialize)]
struct StoresQuery {
    shop: Option<String>,
}

async fn store_prices(State(app): State<AppState>, Path(id): Path<String>, Query(q): Query<StoresQuery>) -> ApiResult {
    let watch = app.storage.get_watch(&id).ok_or_else(ApiError::not_found)?;
    let settings = app.storage.get_settings();
    let shop = q.shop.unwrap_or_else(|| shops::all()[0].id().to_string());
    let source = shops::get(&shop).ok_or_else(|| ApiError::bad("Unbekannter Shop"))?;
    let state = if source.keeps_offers() {
        watch.store_prices.get(&shop).cloned().unwrap_or_default()
    } else {
        source.volatile_state(&watch.id).unwrap_or_default()
    };
    let user_coords = plz_coordinates(&settings.plz).await;
    let all_offers = scan::fresh_offers(&state, f64::INFINITY);
    // Abholung im Umkreis: Gesamtpreis ohne Versand (gleiche Regel wie bei der Prüfung)
    let picked: HashMap<String, Offer> = scan::apply_pickup(all_offers.clone(), settings.pickup_km, user_coords)
        .into_iter()
        .filter(|o| o.pickup)
        .filter_map(|o| Some((o.store_id.clone()?, o)))
        .collect();
    let accepted: HashMap<String, Offer> = source
        .filter_offers(all_offers, &watch, &settings, user_coords)
        .into_iter()
        .filter_map(|o| Some((o.store_id.clone()?, o)))
        .collect();
    let max_age = settings.price_max_age_hours.max(1) as f64;
    let mut rows: Vec<(f64, Value)> = vec![];
    let mut unavailable = 0;
    for (store_id, entry) in &state.stores {
        let Some(offer) = &entry.offer else {
            unavailable += 1;
            continue;
        };
        let url = offer.url.clone().or_else(|| source.offer_url(&state, store_id));
        let distance = accepted.get(store_id).and_then(|o| o.distance_km).or(offer.distance_km);
        let mut row = serde_json::to_value(offer).unwrap();
        row["store_id"] = json!(store_id);
        row["store_name"] = json!(entry.name);
        row["checked"] = json!(entry.checked);
        row["stale"] = json!(age_hours(&entry.checked) > max_age);
        row["matches_filter"] = json!(accepted.contains_key(store_id));
        row["distance_km"] = json!(distance);
        row["url"] = json!(url);
        let total = match picked.get(store_id) {
            Some(p) => {
                row["total_price"] = json!(p.total_price);
                row["pickup"] = json!(true);
                if distance.is_none() {
                    row["distance_km"] = json!(p.distance_km);
                }
                p.total_price
            }
            None => offer.total_price,
        };
        rows.push((total, row));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(Json(json!({
        "stores": rows.into_iter().map(|r| r.1).collect::<Vec<_>>(),
        "unavailable": unavailable,
        "target_price": watch.target_price,
        "label": source.label(),
        "pickup_km": settings.pickup_km,
    })))
}

async fn put_settings(State(app): State<AppState>, request: Request) -> ApiResult {
    let body = json_body(request).await?;
    let settings = merge_settings(&app.storage.get_settings(), &body)?;
    settings.check_limits().map_err(ApiError::bad)?;
    if settings.interval_minutes < 15 {
        return Err(ApiError::bad("Intervall muss mindestens 15 Minuten betragen"));
    }
    if settings.near_interval_minutes != 0 && settings.near_interval_minutes < 15 {
        return Err(ApiError::bad("Die Zusatzprüfung nahe am Wunschpreis braucht mindestens 15 Minuten Abstand (0 = aus)"));
    }
    if !(15..=24 * 60).contains(&settings.ebay_interval_minutes) {
        return Err(ApiError::bad("eBay-Takt: 15 bis 1440 Minuten"));
    }
    if settings.full_scan_hours < 0 || settings.near_wish_percent < 0 {
        return Err(ApiError::bad("Schnellprüfung und „nahe am Wunschpreis“ dürfen nicht negativ sein"));
    }
    let mut settings = settings;
    settings.public_url = settings.public_url.trim().trim_end_matches('/').to_string();
    let url = settings.public_url.to_lowercase();
    if !url.is_empty() && !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(ApiError::bad("Adresse der Oberfläche muss mit https:// oder http:// beginnen"));
    }
    settings.ebay_client_id = settings.ebay_client_id.trim().to_string();
    settings.ebay_client_secret = settings.ebay_client_secret.trim().to_string();
    settings.ha_url = settings.ha_url.trim().trim_end_matches('/').to_string();
    let ha = settings.ha_url.to_lowercase();
    if !ha.is_empty() && !(ha.starts_with("https://") || ha.starts_with("http://")) {
        return Err(ApiError::bad("Home-Assistant-Adresse muss mit http:// oder https:// beginnen, z. B. http://192.168.1.10:8123"));
    }
    app.storage.set_settings(settings);
    app.scheduler.reschedule();
    Ok(Json(json!({"ok": true})))
}

async fn create_watch(State(app): State<AppState>, request: Request) -> Result<(StatusCode, Json<Value>), ApiError> {
    let body = json_body(request).await?;
    let mut watch = Watch::default();
    apply_watch_values(&mut watch, &body)?;
    // Ohne EAN und Produkt-Angabe wird über den Gerätenamen gesucht – der muss dann aussagekräftig sein
    if watch.ean.is_empty() && watch.sources.values().all(|c| c.query.is_empty()) && watch.name.trim().chars().count() < 3 {
        return Err(ApiError::bad("Bitte einen Artikel auswählen"));
    }
    if watch.target_price <= 0.0 {
        return Err(ApiError::bad("Bitte einen Wunschpreis angeben"));
    }
    let watch = app.storage.add_watch(watch);
    if watch.enabled {
        app.engine.run_all(Some(&watch.id)); // neues Gerät sofort prüfen
    }
    Ok((StatusCode::CREATED, Json(serde_json::to_value(watch).unwrap())))
}

async fn edit_watch(State(app): State<AppState>, Path(id): Path<String>, request: Request) -> ApiResult {
    let body = json_body(request).await?;
    let mut error = None;
    let watch = app.storage.update_watch(&id, |watch| {
        let mut candidate = watch.clone();
        match apply_watch_values(&mut candidate, &body) {
            Ok(()) => *watch = candidate,
            Err(e) => error = Some(e),
        }
    });
    if let Some(e) = error {
        return Err(e);
    }
    Ok(Json(serde_json::to_value(watch.ok_or_else(ApiError::not_found)?).unwrap()))
}

async fn remove_watch(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult {
    Ok(Json(json!({"ok": app.storage.delete_watch(&id)})))
}

async fn check_now(State(app): State<AppState>, request: Request) -> Result<(StatusCode, Json<Value>), ApiError> {
    let body = json_body(request).await.unwrap_or(Value::Null);
    let watch_id = body.get("watch_id").and_then(Value::as_str);
    app.engine.run_all(watch_id);
    Ok((StatusCode::ACCEPTED, Json(json!({"ok": true}))))
}

/// Sicherung: der vollständige Zustand (Geräte mit Filialpreisen und Verlauf, Einstellungen) als Datei.
/// Zugangsdaten (ntfy-/HA-Token) sind enthalten – die Datei vertraulich behandeln.
async fn backup(State(app): State<AppState>) -> Response {
    let state = app.storage.get_state().without_volatile_offers();
    let body = serde_json::to_string_pretty(&state).unwrap_or_default();
    let name = format!("deal-alarm-sicherung-{}.json", chrono::Local::now().format("%Y-%m-%d"));
    (
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        body,
    )
        .into_response()
}

/// Sicherung einspielen (ersetzt alle Geräte und Einstellungen).
async fn restore(State(app): State<AppState>, request: Request) -> ApiResult {
    let bytes = axum::body::to_bytes(request.into_body(), 64 << 20).await.map_err(|e| ApiError::bad(e.to_string()))?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| ApiError::bad("Die Datei ist keine JSON-Datei"))?;
    if value.get("watches").is_none() && value.get("settings").is_none() {
        return Err(ApiError::bad("Die Datei ist keine Deal-Alarm-Sicherung (Geräte und Einstellungen fehlen)"));
    }
    let count = app.storage.restore(value).map_err(ApiError::bad)?;
    app.scheduler.reschedule();
    crate::warn!("Sicherung eingespielt: {count} Geräte");
    Ok(Json(json!({"ok": true, "watches": count})))
}

/// Öffentlicher Schlüssel für die Push-Anmeldung im Browser; mit `?endpoint=…` auch, ob dieser Browser
/// beim Deal-Alarm angemeldet ist.
async fn push_info(State(app): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let registered = q.get("endpoint").map(|e| app.storage.get_settings().push_subscriptions.iter().any(|p| &p.endpoint == e));
    Ok(Json(json!({"public_key": crate::push::public_key(), "registered": registered})))
}

/// Browser für Web-Push anmelden: `{endpoint, keys: {p256dh, auth}, label}` (wie `PushSubscription.toJSON()`).
async fn push_subscribe(State(app): State<AppState>, request: Request) -> ApiResult {
    let body = json_body(request).await?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").trim().to_string();
    let endpoint = text(body.get("endpoint"));
    let keys = body.get("keys");
    let (p256dh, auth) = (text(keys.and_then(|k| k.get("p256dh"))), text(keys.and_then(|k| k.get("auth"))));
    if !endpoint.starts_with("https://") || p256dh.is_empty() || auth.is_empty() {
        return Err(ApiError::bad("Unvollständige Push-Anmeldung"));
    }
    let label = text(body.get("label")).chars().take(60).collect::<String>();
    app.storage.add_push(crate::storage::PushSubscription { endpoint, p256dh, auth, label, created: crate::util::now_iso() });
    crate::info!("Push: Gerät angemeldet");
    Ok(Json(json!({"ok": true, "devices": app.storage.get_settings().push_subscriptions.len()})))
}

/// Abmelden: `{endpoint}` dieses Browsers, oder `{all: true}` für alle Geräte.
async fn push_unsubscribe(State(app): State<AppState>, request: Request) -> ApiResult {
    let body = json_body(request).await?;
    let endpoints: Vec<String> = if body.get("all").is_some_and(truthy) {
        app.storage.get_settings().push_subscriptions.into_iter().map(|p| p.endpoint).collect()
    } else {
        body.get("endpoint").and_then(Value::as_str).map(|e| vec![e.to_string()]).unwrap_or_default()
    };
    let removed = app.storage.remove_push(&endpoints);
    Ok(Json(json!({"ok": true, "removed": removed})))
}

/// Vorschlag für die Modellreihe zu einem Gerätenamen bzw. Produkttitel (`?text=…`).
async fn family_suggestion(Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let text = q.get("text").map(String::as_str).unwrap_or("");
    Ok(Json(json!({"family": shops::family::suggest(text)})))
}

async fn logs(Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let after = q.get("after").and_then(|a| a.parse().ok()).unwrap_or(0);
    Ok(Json(json!(activity::recent(after, 2000))))
}

/// Verbindungstest einer Quelle (eBay: Anmeldung und eine Suche) mit den gespeicherten Einstellungen.
async fn test_source(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult {
    let source = shops::get(&id).ok_or_else(ApiError::not_found)?;
    let settings = app.storage.get_settings();
    match source.test_connection(&settings).await {
        None => Err(ApiError::bad("Für diese Quelle gibt es keinen Verbindungstest")),
        Some(Ok(info)) => Ok(Json(json!({"ok": true, "info": info}))),
        Some(Err(error)) => {
            crate::warn!("{}: Verbindungstest fehlgeschlagen – {error}", source.label());
            Ok(Json(json!({"ok": false, "info": error})))
        }
    }
}

/// Quelle bei allen Geräten einschalten (z. B. eBay nach der Einrichtung). Liefert die Zahl geänderter Geräte.
async fn enable_source(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult {
    shops::get(&id).ok_or_else(ApiError::not_found)?;
    let mut changed = 0;
    for watch in app.storage.list_watches() {
        if !watch.source(&id).enabled {
            app.storage.update_watch(&watch.id, |w| w.sources.entry(id.clone()).or_default().enabled = true);
            changed += 1;
        }
    }
    if changed > 0 {
        app.engine.run_source(&id);
    }
    Ok(Json(json!({"ok": true, "changed": changed})))
}

async fn test_notify(State(app): State<AppState>) -> Result<Json<Value>, Response> {
    let settings = app.storage.get_settings();
    let message = notifier::Message {
        title: "Deal-Alarm Test",
        message: "Wenn du das liest, funktionieren die Benachrichtigungen. 🎉",
        click: None,
        tags: &["white_check_mark"],
        app_link: crate::checker::app_link(&settings, None),
    };
    // Jeder Kanal einzeln, damit ein funktionierender Weg einen kaputten nicht verdeckt
    let results = notifier::send_each(&app.client, &settings, message).await;
    crate::checker::remove_expired_push(&app.storage);
    if results.is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({"error": "Kein Benachrichtigungsweg eingerichtet – z. B. Push, E-Mail, Telegram oder ntfy eintragen"}))).into_response());
    }
    let channels: Vec<Value> = results
        .iter()
        .map(|(channel, r)| {
            let name = channel.name();
            if let Err(e) = r {
                crate::warn!("Testnachricht über {name} fehlgeschlagen: {e}");
            }
            json!({"channel": name, "ok": r.is_ok(), "info": r.as_ref().map_or_else(|e| e.clone(), |o| o.clone())})
        })
        .collect();
    Ok(Json(json!({"ok": results.iter().any(|(_, r)| r.is_ok()), "channels": channels})))
}

/// Zeigt, welche Märkte mit den eingegebenen Einstellungen geprüft würden.
/// Hinweise zu Zeitplan-Werten aus dem noch nicht gespeicherten Formular (`{settings: {...}}`).
async fn check_settings(State(app): State<AppState>, request: Request) -> ApiResult {
    let body = json_body(request).await?;
    let mut overrides = Map::new();
    for key in ["interval_minutes", "jitter_minutes", "price_max_age_hours", "full_scan_hours"] {
        if let Some(v) = body.get("settings").and_then(|s| s.get(key)) {
            overrides.insert(key.to_string(), v.clone());
        }
    }
    let settings = merge_settings(&app.storage.get_settings(), &Value::Object(overrides))?;
    Ok(Json(json!({"warnings": settings.schedule_warnings(), "refresh_hours": settings.refresh_hours()})))
}

async fn euronics_preview(State(app): State<AppState>, request: Request) -> ApiResult {
    let body = json_body(request).await?;
    let mut overrides = Map::new();
    for key in ["euronics_stores", "euronics_use_directory", "plz"] {
        if let Some(v) = body.get("settings").and_then(|s| s.get(key)) {
            overrides.insert(key.to_string(), v.clone());
        }
    }
    let settings = merge_settings(&app.storage.get_settings(), &Value::Object(overrides))?;
    let euronics = shops::euronics();
    let manual = shops::euronics::parse_store_list(&settings.euronics_stores);
    let directory = if settings.euronics_use_directory { Some(euronics.load_directory().await) } else { None };
    let markets = euronics.select_markets(true, 0.0, &settings).await;
    let mut per_host: HashMap<&str, usize> = HashMap::new();
    for store in &markets {
        *per_host.entry(store.id.split('/').next().unwrap_or("")).or_default() += 1;
    }
    Ok(Json(json!({
        "manual": manual.iter().map(|s| json!({"name": s.name, "url": s.base})).collect::<Vec<_>>(),
        "directory_source": directory.as_ref().map(|d| d.source.clone()),
        "directory_count": directory.as_ref().map_or(0, |d| d.shops.len()),
        "total": markets.len(),
        "per_host": per_host,
    })))
}

/// Doppelte Treffer zusammenfassen: expert führt denselben Artikel teils unter mehreren
/// Artikelnummern – die Liste soll ihn nur einmal zeigen (gleiche EAN, sonst gleicher Titel).
fn dedupe_hits(hits: Vec<shops::Hit>) -> Vec<shops::Hit> {
    let mut seen = std::collections::HashSet::new();
    hits.into_iter()
        .filter(|h| {
            let key = if h.ean.trim().is_empty() { format!("t:{}", h.title.trim().to_lowercase()) } else { format!("e:{}", h.ean.trim_start_matches('0')) };
            seen.insert(key)
        })
        .collect()
}

/// Ordnet eine Eingabe (URL eines Shops, EAN oder Suchbegriff) einem Artikel in allen Quellen zu.
async fn resolve_article(Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let query = q.get("q").map(|s| s.trim().to_string()).unwrap_or_default();
    if query.is_empty() {
        return Err(ApiError::bad("Bitte Suchbegriff, URL oder EAN eingeben"));
    }
    let sources = shops::all();
    let origin = sources.iter().find(|s| s.matches_input(&query));
    let Some(origin) = origin else {
        // Freitext: Quellen mit Suche der Reihe nach, bis eine etwas findet (Prüfbericht B6: expert führt
        // nicht alles). Eine gestörte Quelle bricht die Suche nicht ab.
        let mut errors = vec![];
        for source in sources {
            match source.search(&query).await {
                Some(Ok(hits)) if !hits.is_empty() => {
                    return Ok(Json(json!({"results": dedupe_hits(hits).into_iter().take(10).collect::<Vec<_>>()})));
                }
                Some(Err(e)) => errors.push(format!("{}: {e}", source.label())),
                _ => {}
            }
        }
        if !errors.is_empty() {
            return Err(ApiError(StatusCode::BAD_GATEWAY, format!("Suche fehlgeschlagen – {}", errors.join("; "))));
        }
        return Ok(Json(json!({"results": []})));
    };
    let identity = match origin.identify(&query).await {
        Ok(identity) => identity,
        Err(ResolveError::NotFound(_)) if expert::is_ean(&query) => {
            // Nicht bei der Quelle – die anderen suchen trotzdem über die EAN
            return Ok(Json(json!({"article": {"title": "", "ean": query, "queries": {}, "found": {}}})));
        }
        Err(ResolveError::NotFound(m)) => return Err(ApiError(StatusCode::NOT_FOUND, m)),
        Err(ResolveError::Invalid(m)) => return Err(ApiError::bad(m)),
        Err(ResolveError::Failed(m)) => return Err(ApiError(StatusCode::BAD_GATEWAY, format!("Suche fehlgeschlagen: {m}"))),
    };
    let mut queries = Map::new();
    let mut found = Map::new();
    let mut title = identity.title.clone();
    queries.insert(origin.id().to_string(), json!(identity.query));
    found.insert(origin.id().to_string(), json!(true));
    if !identity.ean.is_empty() {
        for source in sources.iter().filter(|s| s.id() != origin.id()) {
            if let Ok(Some(hit)) = source.lookup_ean(&identity.ean).await {
                if !hit.title.is_empty() {
                    title = hit.title;
                }
                queries.insert(source.id().to_string(), json!(hit.query));
                found.insert(source.id().to_string(), json!(true));
            }
        }
    }
    Ok(Json(json!({"article": {"title": title, "ean": identity.ean, "queries": queries, "found": found}})))
}

/// Sucht ein Gerät (EAN und/oder Name) gleichzeitig bei allen Quellen – für die Übersicht beim Anlegen.
///
/// `skip` (kommagetrennt) lässt Quellen aus, die schon zugeordnet sind.
async fn locate_article(State(app): State<AppState>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let get = |k: &str| q.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
    let (ean, name) = (get("ean"), get("name"));
    if ean.is_empty() && name.chars().count() < 3 {
        return Err(ApiError::bad("Bitte EAN oder Gerätenamen angeben"));
    }
    let skip: Vec<String> = get("skip").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    // `only=<quelle>`: nur diese Quelle (die Oberfläche fragt jede Quelle einzeln und zeigt den Fortschritt)
    let only = get("only");
    let watch = Watch { name, ean, ..Default::default() };
    let settings = app.storage.get_settings();
    let jobs = shops::all()
        .iter()
        .filter(|s| !s.is_marketplace() && !skip.iter().any(|x| x == s.id()) && (only.is_empty() || s.id() == only))
        .map(|source| {
        let (source, watch, settings) = (source.clone(), watch.clone(), settings.clone());
        async move {
            let result = tokio::time::timeout(LOCATE_TIMEOUT, source.locate(&watch, &settings))
                .await
                .unwrap_or_else(|_| Err("Zeitüberschreitung bei der Suche".into()));
            (source.id(), result)
        }
    });
    let (mut found, mut missing, mut errors) = (Map::new(), vec![], Map::new());
    for (id, result) in futures::future::join_all(jobs).await {
        match result {
            Ok(Some(hit)) => {
                found.insert(id.to_string(), json!(hit));
            }
            Ok(None) => missing.push(id),
            Err(e) => {
                errors.insert(id.to_string(), json!(e));
            }
        }
    }
    Ok(Json(json!({"found": found, "missing": missing, "errors": errors})))
}

/// Höchstdauer der Suche je Quelle (Amazon ist bewusst langsam).
const LOCATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Offer, ShopResult, StoreEntry, StoreState};
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct Harness {
        app: Router,
        storage: Arc<Storage>,
        _dir: tempfile::TempDir,
    }

    fn harness(auth: Option<(&str, &str)>) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(dir.path()).unwrap());
        let state = AppState {
            storage: storage.clone(),
            // Ohne gestartete Arbeiter: Prüfungen werden nur eingereiht
            engine: Engine::new(storage.clone()),
            scheduler: Scheduler::new(),
            client: reqwest::Client::new(),
            auth: auth.map(|(u, p)| (u.to_string(), p.to_string())),
            trusted_proxies: Arc::new(TrustedProxies::default()),
            login_guard: Arc::new(LoginGuard::default()),
        };
        Harness { app: router(state), storage, _dir: dir }
    }

    async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>, auth: Option<&str>) -> (StatusCode, Value) {
        let mut request = HttpRequest::builder().method(method).uri(uri);
        if body.is_some() {
            request = request.header("content-type", "application/json");
        }
        if let Some(auth) = auth {
            request = request.header("authorization", auth);
        }
        let request = request.body(body.map_or(Body::empty(), |b| Body::from(b.to_string()))).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    fn new_watch_body() -> Value {
        json!({
            "name": "AirPods", "target_price": "199,00", "ean": "0195950543742",
            "sources": {
                "expert": {"enabled": true, "query": "", "options": {"all_branches": true, "max_distance": "30"}},
                "euronics": {"enabled": true, "query": ""},
                "amazon": {"enabled": true, "query": "https://www.amazon.de/dp/B0DEMO1234",
                           "options": {"warehouse_min_condition": "very_good", "include_marketplace": true}},
            }
        })
    }

    #[tokio::test]
    async fn api_roundtrip() {
        let h = harness(None);
        let (status, state) = call(&h.app, "GET", "/api/state", None, None).await;
        assert_eq!(status, 200);
        assert_eq!(state["watches"], json!([]));
        assert_eq!(state["settings"]["interval_minutes"], 120);
        assert_eq!(state["activity"].as_object().unwrap().keys().cloned().collect::<Vec<_>>(), ["amazon", "ebay", "euronics", "expert", "idealo", "mediamarkt", "mydealz", "saturn"]);

        let (status, sources) = call(&h.app, "GET", "/api/sources", None, None).await;
        assert_eq!(status, 200);
        let ids: Vec<_> = sources.as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["expert", "euronics", "amazon", "mediamarkt", "saturn", "idealo", "mydealz", "ebay"]);
        assert!(sources[2]["options"].as_array().unwrap().iter().any(|o| o["key"] == "warehouse_min_condition" && o["kind"] == "select"));

        // Validierung
        let (status, err) = call(&h.app, "POST", "/api/watches", Some(json!({"name": "x", "target_price": 5})), None).await;
        assert_eq!((status.as_u16(), err["error"].as_str().unwrap()), (400, "Bitte einen Artikel auswählen"));
        let (status, err) = call(&h.app, "POST", "/api/watches", Some(json!({"name": "x", "ean": "123"})), None).await;
        assert_eq!((status.as_u16(), err["error"].as_str().unwrap()), (400, "Bitte einen Wunschpreis angeben"));

        let (status, watch) = call(&h.app, "POST", "/api/watches", Some(new_watch_body()), None).await;
        assert_eq!(status, 201);
        assert_eq!(watch["target_price"], 199.0);
        assert_eq!(watch["sources"]["amazon"]["options"]["warehouse_min_condition"], "very_good");
        assert_eq!(watch["sources"]["expert"]["options"]["max_distance"], 30.0);
        let id = watch["id"].as_str().unwrap().to_string();

        // Neues Gerät wird bei allen Quellen eingereiht
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        assert_eq!(state["watches"].as_array().unwrap().len(), 1);
        assert!(state["watches"][0].get("store_prices").is_none());
        for shop in ["expert", "euronics", "amazon"] {
            assert_eq!(state["activity"][shop]["queue"], json!([id]), "{shop}");
        }
        assert_eq!(state["scheduler"]["running"], true);

        // Bearbeiten: nur angegebene Felder, ungültige Auswahl fällt auf den Standard zurück
        let (status, edited) = call(&h.app, "PUT", &format!("/api/watches/{id}"),
            Some(json!({"enabled": false, "sources": {"amazon": {"options": {"warehouse_min_condition": "kaputt"}}}})), None).await;
        assert_eq!(status, 200);
        assert_eq!(edited["enabled"], false);
        assert_eq!(edited["name"], "AirPods");
        assert_eq!(edited["sources"]["amazon"]["options"]["warehouse_min_condition"], "good");
        assert_eq!(edited["sources"]["amazon"]["query"], "https://www.amazon.de/dp/B0DEMO1234");
        let (status, _) = call(&h.app, "PUT", "/api/watches/gibtsnicht", Some(json!({})), None).await;
        assert_eq!(status, 404);
        let (status, bad) = call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"target_price": "abc"})), None).await;
        assert_eq!(status, 400);
        assert!(bad["error"].as_str().unwrap().contains("Wunschpreis"));
        for (input, expected) in [("1.299,50", 1299.5), ("1299,50", 1299.5), ("1.299", 1299.0), ("1299.50", 1299.5), ("299,90 €", 299.9)] {
            assert_eq!(number_of(&json!(input)), Ok(expected), "{input}");
        }
        let (status, bad) = call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"target_price": "-5"})), None).await;
        assert_eq!((status.as_u16(), bad["error"].as_str().unwrap()), (400, "Der Wunschpreis muss größer als 0 sein"));

        let (_, deleted) = call(&h.app, "DELETE", &format!("/api/watches/{id}"), None, None).await;
        assert_eq!(deleted["ok"], true);
        assert!(h.storage.list_watches().is_empty());
    }

    #[tokio::test]
    async fn non_finite_wish_price_is_rejected_and_state_reloads() {
        // Rust liest „NaN“, „inf“ und „1e400“ als Zahl – gespeichert würde daraus null, und der nächste Start schlüge fehl
        for input in ["NaN", "nan", "inf", "-inf", "Infinity", "1e400"] {
            assert_eq!(number_of(&json!(input)), Err(()), "{input}");
        }
        let h = harness(None);
        let (status, err) = call(&h.app, "POST", "/api/watches", Some(json!({"name": "Fernseher X1000", "target_price": "NaN"})), None).await;
        assert_eq!(status, 400);
        assert!(err["error"].as_str().unwrap().contains("Wunschpreis"));
        let (_, watch) = call(&h.app, "POST", "/api/watches", Some(new_watch_body()), None).await;
        let id = watch["id"].as_str().unwrap();
        let (status, _) = call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"target_price": "inf"})), None).await;
        assert_eq!(status, 400);
        assert_eq!(h.storage.get_watch(id).unwrap().target_price, 199.0);
        h.storage.flush();
        assert!(Storage::open(h._dir.path()).is_ok(), "gespeicherter Zustand lässt sich wieder laden");
    }

    #[tokio::test]
    async fn absurd_intervals_never_enter_the_state() {
        let h = harness(None);
        for (key, value) in [
            ("interval_minutes", json!("1e30")), ("near_interval_minutes", json!(1e30)), ("jitter_minutes", json!(1e30)),
            ("idealo_interval_minutes", json!(1e30)), ("full_scan_hours", json!(1e12)), ("no_offer_recheck_hours", json!(1e12)),
            ("price_max_age_hours", json!(1e12)),
        ] {
            let (status, err) = call(&h.app, "PUT", "/api/settings", Some(json!({key: value})), None).await;
            assert_eq!(status, 400, "{key}");
            assert!(err["error"].as_str().unwrap().contains("höchstens"), "{key}: {err}");
        }
        let saved = h.storage.get_settings();
        assert_eq!((saved.interval_minutes, saved.idealo_interval_minutes, saved.price_max_age_hours), (120, 30, 24));
        // ein Jahr ist noch erlaubt
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({"interval_minutes": 366 * 24 * 60})), None).await;
        assert_eq!(status, 200);
        // Sicherung mit solchen Werten wird abgelehnt, der Zustand bleibt
        let (status, err) = call(&h.app, "POST", "/api/backup", Some(json!({"settings": {"interval_minutes": i64::MAX}, "watches": []})), None).await;
        assert_eq!(status, 400);
        assert!(err["error"].as_str().unwrap().contains("höchstens"), "{err}");
        assert_eq!(h.storage.get_settings().interval_minutes, 366 * 24 * 60);
    }

    #[tokio::test]
    async fn settings_are_coerced_validated_and_token_is_masked() {
        let h = harness(None);
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({
            "ntfy_topic": "  geheim ", "ntfy_token": "tk_123", "interval_minutes": "90", "euronics_rate_per_min": 12.0,
            "scheduler_enabled": false, "unbekannt": 1,
        })), None).await;
        assert_eq!(status, 200);
        let settings = h.storage.get_settings();
        assert_eq!((settings.ntfy_topic.as_str(), settings.interval_minutes, settings.euronics_rate_per_min, settings.scheduler_enabled),
                   ("geheim", 90, 12, false));
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        assert_eq!(state["settings"]["ntfy_token"], "••••");
        // Maske zurückschicken ändert das Token nicht
        call(&h.app, "PUT", "/api/settings", Some(json!({"ntfy_token": "••••", "plz": "20095"})), None).await;
        assert_eq!(h.storage.get_settings().ntfy_token, "tk_123");
        call(&h.app, "PUT", "/api/settings", Some(json!({"ha_url": "http://10.0.0.5:8123/", "ha_token": "ha_geheim"})), None).await;
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        assert_eq!(state["settings"]["ha_token"], "••••");
        call(&h.app, "PUT", "/api/settings", Some(json!({"ha_token": "••••"})), None).await;
        let saved = h.storage.get_settings();
        assert_eq!((saved.ha_url.as_str(), saved.ha_token.as_str()), ("http://10.0.0.5:8123", "ha_geheim"));
        // Neue Kanäle: alle Geheimnisse maskiert, Maske ändert nichts, Port wird Zahl
        let secrets = json!({"smtp_password": "pw", "gotify_token": "gt", "telegram_token": "123:abc",
                             "matrix_token": "mx", "discord_webhook": "https://discord.com/api/webhooks/1/x",
                             "telegram_chat_id": "42", "smtp_port": "465"});
        call(&h.app, "PUT", "/api/settings", Some(secrets), None).await;
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        for key in ["smtp_password", "gotify_token", "telegram_token", "matrix_token", "discord_webhook"] {
            assert_eq!(state["settings"][key], "••••", "{key}");
        }
        assert_eq!(state["settings"]["telegram_chat_id"], "42");
        let masked: Value = SECRET_SETTINGS.iter().map(|k| (k.to_string(), json!("••••"))).collect::<serde_json::Map<_, _>>().into();
        call(&h.app, "PUT", "/api/settings", Some(masked), None).await;
        let saved = h.storage.get_settings();
        assert_eq!((saved.smtp_password.as_str(), saved.telegram_token.as_str(), saved.discord_webhook.as_str(), saved.smtp_port),
                   ("pw", "123:abc", "https://discord.com/api/webhooks/1/x", 465));
        // Quellen ganz aus: Liste bleibt Liste, Text wird aufgeteilt
        call(&h.app, "PUT", "/api/settings", Some(json!({"disabled_sources": ["idealo", " "]})), None).await;
        assert_eq!(h.storage.get_settings().disabled_sources, vec!["idealo".to_string()]);
        // alter Fehler der ausgeschalteten Quelle erscheint nicht mehr
        let id = h.storage.add_watch(Watch { name: "TV".into(), ..Default::default() }).id;
        h.storage.update_watch(&id, |w| {
            w.results.insert("idealo".into(), crate::model::ShopResult::error("idealo blockiert (HTTP 403)"));
        });
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        let r = state["watches"].as_array().unwrap().iter().find(|w| w["id"] == json!(id)).unwrap()["results"]["idealo"].clone();
        assert!(r.get("error").is_none() && r["disabled"] == json!(true) && r["detail"] == "In den Einstellungen ausgeschaltet", "{r}");
        assert!(!h.storage.get_settings().source_on("idealo") && h.storage.get_settings().source_on("expert"));
        call(&h.app, "PUT", "/api/settings", Some(json!({"disabled_sources": "idealo, mydealz"})), None).await;
        assert_eq!(h.storage.get_settings().disabled_sources, vec!["idealo".to_string(), "mydealz".to_string()]);
        call(&h.app, "PUT", "/api/settings", Some(json!({"disabled_sources": []})), None).await;
        assert!(h.storage.get_settings().disabled_sources.is_empty());
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({"ha_url": "10.0.0.5:8123"})), None).await;
        assert_eq!(status, 400);
        assert_eq!(h.storage.get_settings().plz, "20095");
        let (status, err) = call(&h.app, "PUT", "/api/settings", Some(json!({"interval_minutes": 5})), None).await;
        assert_eq!((status.as_u16(), err["error"].as_str().unwrap()), (400, "Intervall muss mindestens 15 Minuten betragen"));
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({"near_interval_minutes": 5})), None).await;
        assert_eq!(status, 400);
        call(&h.app, "PUT", "/api/settings", Some(json!({"near_interval_minutes": 0, "full_scan_hours": 6})), None).await;
        let saved = h.storage.get_settings();
        assert_eq!((saved.near_interval_minutes, saved.full_scan_hours), (0, 6));
        assert!((saved.refresh_hours() - 6.0).abs() < 1e-9);
        let (status, err) = call(&h.app, "PUT", "/api/settings", Some(json!({"public_url": "deals.example.org"})), None).await;
        assert_eq!(status, 400, "{err}");
        call(&h.app, "PUT", "/api/settings", Some(json!({"public_url": " https://deals.example.org/ "})), None).await;
        assert_eq!(h.storage.get_settings().public_url, "https://deals.example.org");
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({"interval_minutes": "x"})), None).await;
        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn healthz_is_reachable_with_password_but_ui_is_not() {
        let h = harness(Some(("admin", "geheim")));
        assert_eq!(call(&h.app, "GET", "/healthz", None, None).await.0, 200);
        // Icons und Manifest lädt iOS ohne Zugangsdaten
        assert_eq!(call(&h.app, "GET", "/manifest.webmanifest", None, None).await.0, 200);
        assert_eq!(call(&h.app, "GET", "/static/icons/icon-192.png", None, None).await.0, 200);
        assert_eq!(call(&h.app, "GET", "/apple-touch-icon.png", None, None).await.0, 200);
        assert_eq!(call(&h.app, "GET", "/sw.js", None, None).await.0, 401, "Service Worker nur mit Anmeldung");
        assert_eq!(call(&h.app, "GET", "/api/state", None, None).await.0, 401);
        let good = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("admin:geheim"));
        let bad = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("admin:falsch"));
        assert_eq!(call(&h.app, "GET", "/api/state", None, Some(&good)).await.0, 200);
        assert_eq!(call(&h.app, "GET", "/api/state", None, Some(&bad)).await.0, 401);
        assert_eq!(call(&h.app, "GET", "/api/state", None, Some("Basic !!!")).await.0, 401);
    }

    #[tokio::test]
    async fn push_subscriptions_are_stored_hidden_and_removable() {
        let h = harness(None);
        let (_, info) = call(&h.app, "GET", "/api/push", None, None).await;
        assert_eq!(info["public_key"].as_str().unwrap().len(), 87, "65 Bytes Base64url");
        let sub = json!({"endpoint": "https://web.push.apple.com/abc", "keys": {"p256dh": "BPk", "auth": "xyz"}, "label": "iPhone"});
        let (status, res) = call(&h.app, "POST", "/api/push/subscribe", Some(sub.clone()), None).await;
        assert_eq!((status.as_u16(), res["devices"].as_u64()), (200, Some(1)));
        // gleiche Adresse ersetzt statt doppelt
        call(&h.app, "POST", "/api/push/subscribe", Some(sub), None).await;
        assert_eq!(h.storage.get_settings().push_subscriptions.len(), 1);
        // Oberfläche sieht nur Bezeichnung und Datum
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        assert_eq!(state["settings"]["push_subscriptions"][0]["label"], "iPhone");
        assert!(state["settings"]["push_subscriptions"][0].get("endpoint").is_none());
        // Einstellungen speichern lässt die Anmeldungen unangetastet
        call(&h.app, "PUT", "/api/settings", Some(json!({"push_subscriptions": [], "plz": "10115"})), None).await;
        assert_eq!(h.storage.get_settings().push_subscriptions.len(), 1);
        // unvollständig oder ohne HTTPS: abgelehnt
        let (status, _) = call(&h.app, "POST", "/api/push/subscribe", Some(json!({"endpoint": "http://x", "keys": {"p256dh": "a", "auth": "b"}})), None).await;
        assert_eq!(status, 400);
        // Browser fragt, ob er noch angemeldet ist
        let (_, info) = call(&h.app, "GET", "/api/push?endpoint=https%3A%2F%2Fweb.push.apple.com%2Fabc", None, None).await;
        assert_eq!(info["registered"], true);
        let (_, info) = call(&h.app, "GET", "/api/push?endpoint=https%3A%2F%2Fanders", None, None).await;
        assert_eq!(info["registered"], false);
        let (_, res) = call(&h.app, "POST", "/api/push/unsubscribe", Some(json!({"endpoint": "https://web.push.apple.com/abc"})), None).await;
        assert_eq!(res["removed"], 1);
        assert!(h.storage.get_settings().push_subscriptions.is_empty());
    }

    #[tokio::test]
    async fn backup_and_restore_roundtrip() {
        let h = harness(None);
        call(&h.app, "POST", "/api/watches", Some(new_watch_body()), None).await;
        call(&h.app, "PUT", "/api/settings", Some(json!({"ntfy_topic": "mein-topic", "pickup_km": 30})), None).await;
        let response = h.app.clone().oneshot(HttpRequest::builder().uri("/api/backup").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), 200);
        assert!(response.headers()[header::CONTENT_DISPOSITION].to_str().unwrap().contains("deal-alarm-sicherung-"));
        let saved: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(saved["watches"].as_array().unwrap().len(), 1);
        // alles löschen, dann wiederherstellen
        let id = saved["watches"][0]["id"].as_str().unwrap().to_string();
        call(&h.app, "DELETE", &format!("/api/watches/{id}"), None, None).await;
        call(&h.app, "PUT", "/api/settings", Some(json!({"pickup_km": 0})), None).await;
        let (status, res) = call(&h.app, "POST", "/api/backup", Some(saved), None).await;
        assert_eq!((status.as_u16(), res["watches"].as_u64()), (200, Some(1)), "{res}");
        assert_eq!(h.storage.get_watch(&id).unwrap().name, "AirPods");
        assert_eq!(h.storage.get_settings().pickup_km, 30);
        // Unsinn wird abgelehnt, nichts geht verloren
        let (status, err) = call(&h.app, "POST", "/api/backup", Some(json!({"hallo": 1})), None).await;
        assert_eq!(status, 400, "{err}");
        let (status, _) = call(&h.app, "POST", "/api/backup", Some(json!({"watches": [{"id": "x"}, {"id": "x"}]})), None).await;
        assert_eq!(status, 400);
        assert_eq!(h.storage.list_watches().len(), 1);
    }

    #[tokio::test]
    async fn ebay_needs_keys_masks_secret_and_hides_old_or_backup_offers() {
        let h = harness(None);
        let (_, created) = call(&h.app, "POST", "/api/watches", Some(new_watch_body()), None).await;
        let id = created["id"].as_str().unwrap().to_string();
        let fresh = ShopResult { title: "Erfundenes eBay-Angebot".into(), price: Some(150.0), available: true, checked_at: crate::util::now_iso(), ..Default::default() };
        h.storage.save_result(&id, "ebay", fresh.clone(), None, None);
        // ohne Schlüssel: nicht eingerichtet, kein Preis
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        let r = &state["watches"][0]["results"]["ebay"];
        assert_eq!((r["price"].clone(), r["disabled"].clone()), (Value::Null, json!(true)), "{r}");
        assert!(r["detail"].as_str().unwrap().contains("Nicht eingerichtet"));
        assert!(!state["sources_ready"].as_array().unwrap().contains(&json!("ebay")));
        let (_, test) = call(&h.app, "POST", "/api/sources/ebay/test", None, None).await;
        assert_eq!(test["ok"], false);
        // mit Schlüssel: Preis sichtbar, Cert-ID maskiert
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({"ebay_client_id": " app-id ", "ebay_client_secret": "cert-id"})), None).await;
        assert_eq!(status, 200);
        assert_eq!(h.storage.get_settings().ebay_client_id, "app-id");
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        assert_eq!(state["watches"][0]["results"]["ebay"]["price"], 150.0);
        assert_eq!(state["settings"]["ebay_client_secret"], TOKEN_MASK);
        // Sicherung ohne eBay-Angebote
        let response = h.app.clone().oneshot(HttpRequest::builder().uri("/api/backup").body(Body::empty()).unwrap()).await.unwrap();
        let backup = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(!backup.contains("Erfundenes eBay-Angebot"));
        // älter als 6 Stunden: nicht mehr angezeigt
        let old = crate::util::iso_from_epoch(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() - 7.0 * 3600.0);
        h.storage.save_result(&id, "ebay", ShopResult { checked_at: old, ..fresh }, None, None);
        let (_, state) = call(&h.app, "GET", "/api/state", None, None).await;
        let r = &state["watches"][0]["results"]["ebay"];
        assert_eq!((r["price"].clone(), r["title"].clone()), (Value::Null, json!("")), "{r}");
        // bei allen Geräten einschalten
        let (_, enabled) = call(&h.app, "POST", "/api/sources/ebay/enable", None, None).await;
        assert_eq!(enabled["changed"], 1);
        assert!(h.storage.get_watch(&id).unwrap().source("ebay").enabled);
        let (status, _) = call(&h.app, "PUT", "/api/settings", Some(json!({"ebay_interval_minutes": 5})), None).await;
        assert_eq!(status, 400);
    }

    #[tokio::test]
    async fn family_is_suggested_saved_and_checked() {
        let h = harness(None);
        let (_, v) = call(&h.app, "GET", "/api/family?text=LG%20OLED65G68LW%20evo", None, None).await;
        assert_eq!(v["family"], "OLED65G6");
        let (_, v) = call(&h.app, "GET", "/api/family?text=Apple%20AirPods%20Pro%203", None, None).await;
        assert!(v["family"].is_null());
        let mut body = new_watch_body();
        body["family"] = json!(" oled65g6 ");
        let (status, created) = call(&h.app, "POST", "/api/watches", Some(body.clone()), None).await;
        assert_eq!(status, 201, "{created}");
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(h.storage.get_watch(&id).unwrap().family, "OLED65G6");
        let (status, err) = call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"family": "G6"})), None).await;
        assert_eq!(status, 400, "{err}");
        // Reihe trifft das eigene Gerät nicht (Prüfbericht B4): Hinweis statt falscher Suche
        let (status, err) = call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"name": "LG OLED65G68LW", "family": "OLED55G6"})), None).await;
        assert_eq!(status, 400, "{err}");
        assert!(err["error"].as_str().unwrap_or_default().contains("passt nicht zum Gerätenamen"), "{err}");
        let (status, err) = call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"family": "OLED65G6"})), None).await;
        assert_eq!(status, 200, "{err}");
        call(&h.app, "PUT", &format!("/api/watches/{id}"), Some(json!({"family": ""})), None).await;
        assert_eq!(h.storage.get_watch(&id).unwrap().family, "");
    }

    #[tokio::test]
    async fn serves_frontend_files() {
        let h = harness(None);
        for (path, needle) in [("/", "Deal-Alarm"), ("/static/js/main.js", "import"), ("/static/js/board.js", "export function renderBoard"), ("/static/style.css", "body")] {
            let response = h.app.clone().oneshot(HttpRequest::builder().uri(path).body(Body::empty()).unwrap()).await.unwrap();
            assert_eq!(response.status(), 200, "{path}");
            let body = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
            assert!(body.contains(needle), "{path}");
        }
        let missing = h.app.clone().oneshot(HttpRequest::builder().uri("/static/js/gibtsnicht.js").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(missing.status(), 404);
        let font = h.app.clone().oneshot(HttpRequest::builder().uri("/static/fonts/ibm-plex-sans-latin-400-normal.woff2").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(font.status(), 200);
        assert_eq!(font.headers()[header::CONTENT_TYPE], "font/woff2");
        let bytes = font.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&bytes[..4], b"wOF2");
    }

    #[tokio::test]
    async fn store_prices_table_marks_filter_matches_and_stale_entries() {
        let h = harness(None);
        let mut body = new_watch_body();
        body["target_price"] = json!(300);
        let (_, watch) = call(&h.app, "POST", "/api/watches", Some(body), None).await;
        let id = watch["id"].as_str().unwrap();
        let now = crate::util::now_iso();
        let entry = |name: &str, price: Option<f64>, condition: &str, checked: &str| StoreEntry {
            name: name.into(), checked: checked.into(), coordinates: None,
            offer: price.map(|p| Offer { price: p, total_price: p, condition: Some(condition.into()), ..Default::default() }),
        };
        let mut state = StoreState::default();
        state.stores.insert("new".into(), entry("Neuware", Some(399.0), "new", &now));
        state.stores.insert("warehouse_very_good".into(), entry("WH sehr gut", Some(280.0), "very_good", &now));
        state.stores.insert("warehouse_acceptable".into(), entry("WH akzeptabel", Some(200.0), "acceptable", "2020-01-01T00:00:00+00:00"));
        state.stores.insert("warehouse_like_new".into(), entry("WH wie neu", None, "like_new", &now));
        h.storage.save_result(id, "amazon", ShopResult::default(), None, Some(state));
        let (status, table) = call(&h.app, "GET", &format!("/api/watches/{id}/stores?shop=amazon"), None, None).await;
        assert_eq!(status, 200);
        assert_eq!(table["unavailable"], 1);
        let rows = table["stores"].as_array().unwrap();
        assert_eq!(rows.iter().map(|r| r["store_id"].as_str().unwrap()).collect::<Vec<_>>(), ["warehouse_acceptable", "warehouse_very_good", "new"]);
        let by_id = |id: &str| rows.iter().find(|r| r["store_id"] == id).unwrap().clone();
        assert_eq!(by_id("warehouse_very_good")["matches_filter"], true);
        assert_eq!(by_id("warehouse_acceptable")["matches_filter"], false); // unter „Sehr gut“
        assert_eq!(by_id("warehouse_acceptable")["stale"], true);
        assert_eq!(by_id("new")["matches_filter"], true);
        assert_eq!(call(&h.app, "GET", &format!("/api/watches/{id}/stores?shop=nope"), None, None).await.0, 400);
        assert_eq!(call(&h.app, "GET", "/api/watches/nope/stores", None, None).await.0, 404);
    }

    #[tokio::test]
    async fn store_prices_count_pickup_nearby_without_shipping() {
        let h = harness(None);
        crate::shops::common::seed_plz("10115", (52.52, 13.40));
        call(&h.app, "PUT", "/api/settings", Some(json!({"plz": "10115", "pickup_km": 50})), None).await;
        let (_, watch) = call(&h.app, "POST", "/api/watches", Some(new_watch_body()), None).await;
        let id = watch["id"].as_str().unwrap();
        let now = crate::util::now_iso();
        let entry = |name: &str, coords: (f64, f64)| StoreEntry {
            name: name.into(), checked: now.clone(), coordinates: Some(coords),
            offer: Some(Offer { price: 1699.0, shipping: Some(79.9), total_price: 1778.9, store_stock: 1, online_stock: 1, ..Default::default() }),
        };
        let mut state = StoreState::default();
        state.stores.insert("potsdam".into(), entry("expert Potsdam", (52.40, 13.06)));
        state.stores.insert("muenchen".into(), entry("expert München", (48.14, 11.58)));
        h.storage.save_result(id, "expert", ShopResult::default(), None, Some(state));
        let (_, table) = call(&h.app, "GET", &format!("/api/watches/{id}/stores?shop=expert"), None, None).await;
        let rows = table["stores"].as_array().unwrap();
        assert_eq!(rows[0]["store_id"], "potsdam");
        assert_eq!((rows[0]["total_price"].as_f64(), rows[0]["pickup"].as_bool()), (Some(1699.0), Some(true)));
        assert_eq!(rows[1]["total_price"].as_f64(), Some(1778.9));
        assert!(rows[1].get("pickup").is_none());
        assert_eq!(table["pickup_km"], 50);
    }

    #[tokio::test]
    async fn resolve_validates_input_and_recognises_shop_urls() {
        let h = harness(None);
        assert_eq!(call(&h.app, "GET", "/api/article/resolve?q=", None, None).await.0, 400);
        // Euronics-URL ohne EAN
        let (status, err) = call(&h.app, "GET", "/api/article/resolve?q=https%3A%2F%2Fwww.euronics.de%2Fkategorie%2Fprodukt", None, None).await;
        assert_eq!(status, 400);
        assert!(err["error"].as_str().unwrap().contains("keine Euronics-Produktseite"));
        // Amazon-URL ohne ASIN
        let (status, err) = call(&h.app, "GET", "/api/article/resolve?q=https%3A%2F%2Fwww.amazon.de%2Fgp%2Fhelp", None, None).await;
        assert_eq!(status, 400);
        assert!(err["error"].as_str().unwrap().contains("ASIN"));
    }

    #[tokio::test]
    async fn rejects_cross_site_and_non_json_writes() {
        let h = harness(None);
        let send = |headers: Vec<(&'static str, &'static str)>, body: &'static str| {
            let app = h.app.clone();
            async move {
                let mut request = HttpRequest::builder().method("POST").uri("/api/check").header("content-length", body.len().to_string());
                for (k, v) in headers {
                    request = request.header(k, v);
                }
                app.oneshot(request.body(Body::from(body)).unwrap()).await.unwrap().status()
            }
        };
        // Formular einer fremden Seite: text/plain
        assert_eq!(send(vec![("content-type", "text/plain")], "{}").await, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        // fremde Website (Browser kennzeichnet das)
        assert_eq!(send(vec![("content-type", "application/json"), ("sec-fetch-site", "cross-site")], "{}").await, StatusCode::FORBIDDEN);
        // eigene Oberfläche
        assert!(send(vec![("content-type", "application/json"), ("sec-fetch-site", "same-origin")], "{}").await.is_success());
        // ohne Inhalt (z. B. curl) weiterhin erlaubt
        assert!(send(vec![], "").await.is_success());
    }

    #[tokio::test]
    async fn state_supports_etag_revalidation() {
        let h = harness(None);
        let first = h.app.clone().oneshot(HttpRequest::builder().uri("/api/state").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(first.status(), StatusCode::OK);
        let etag = first.headers()[header::ETAG].to_str().unwrap().to_string();
        let again = h.app.clone()
            .oneshot(HttpRequest::builder().uri("/api/state").header("if-none-match", &etag).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    }

    #[test]
    fn search_hits_are_deduplicated() {
        let hit = |t: &str, e: &str, q: &str| shops::Hit { title: t.into(), ean: e.into(), query: q.into(), source: "expert".into(), price: None };
        let hits = vec![
            hit("Apple AirPods Pro 3", "0195950543742", "/a"),
            hit("Apple AirPods Pro 3", "195950543742", "/b"),
            hit("Apple AirPods Pro 3", "0195950543742", "/c"),
            hit("Ohne EAN", "", "/d"),
            hit("ohne ean", "", "/e"),
            hit("Apple AirPods 4", "0195950000000", "/f"),
        ];
        let out = dedupe_hits(hits);
        assert_eq!(out.iter().map(|h| h.query.as_str()).collect::<Vec<_>>(), ["/a", "/d", "/f"]);
    }

    #[test]
    fn constant_time_compare() {
        assert!(constant_time_eq("abc", "abc"));
        assert!(!constant_time_eq("abc", "abd") && !constant_time_eq("abc", "ab") && !constant_time_eq("", "a"));
    }

    fn proxied_app(auth: Option<(&str, &str)>, peer: &str) -> (Router, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open(dir.path()).unwrap());
        let state = AppState {
            storage: storage.clone(),
            engine: Engine::new(storage.clone()),
            scheduler: Scheduler::new(),
            client: reqwest::Client::new(),
            auth: auth.map(|(u, p)| (u.to_string(), p.to_string())),
            trusted_proxies: Arc::new(TrustedProxies::parse("172.18.0.0/16").unwrap()),
            login_guard: Arc::new(LoginGuard::new(3, std::time::Duration::from_secs(60), std::time::Duration::from_secs(60))),
        };
        let peer: SocketAddr = format!("{peer}:40000").parse().unwrap();
        (router(state).layer(MockConnectInfo(peer)), dir)
    }

    async fn whoami_with(app: &Router, forwarded: Option<&str>, auth: Option<&str>) -> (StatusCode, Value) {
        let mut request = HttpRequest::builder().uri("/api/whoami");
        if let Some(f) = forwarded {
            request = request.header("x-forwarded-for", f);
        }
        if let Some(a) = auth {
            request = request.header("authorization", a);
        }
        let response = app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn whoami_shows_visitor_ip_behind_trusted_proxy() {
        let (app, _dir) = proxied_app(None, "172.18.0.4");
        let (_, body) = whoami_with(&app, Some("6.6.6.6, 198.51.100.7"), None).await;
        assert_eq!(body["ip"], "198.51.100.7");
        assert_eq!(body["peer"], "172.18.0.4");
        assert_eq!(body["via_proxy"], true);
        // Direkter Zugriff von außen: gefälschter Header wird ignoriert und gemeldet
        let (app, _dir) = proxied_app(None, "203.0.113.9");
        let (_, body) = whoami_with(&app, Some("198.51.100.7"), None).await;
        assert_eq!(body["ip"], "203.0.113.9");
        assert_eq!(body["header_ignored"], true);
    }

    #[tokio::test]
    async fn failed_logins_lock_only_the_visitor_not_the_proxy() {
        let (app, _dir) = proxied_app(Some(("admin", "geheim")), "172.18.0.4");
        let wrong = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("admin:falsch"));
        let right = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("admin:geheim"));
        // Erste Anfrage des Browsers ohne Zugangsdaten zählt nicht als Fehlversuch
        assert_eq!(whoami_with(&app, Some("198.51.100.7"), None).await.0, StatusCode::UNAUTHORIZED);
        for _ in 0..3 {
            assert_eq!(whoami_with(&app, Some("198.51.100.7"), Some(&wrong)).await.0, StatusCode::UNAUTHORIZED);
        }
        // gesperrt – auch mit richtigem Passwort
        assert_eq!(whoami_with(&app, Some("198.51.100.7"), Some(&right)).await.0, StatusCode::TOO_MANY_REQUESTS);
        // andere Besucher hinter demselben Proxy sind nicht betroffen
        let (status, body) = whoami_with(&app, Some("198.51.100.8"), Some(&right)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ip"], "198.51.100.8");
    }
}
