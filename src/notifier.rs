//! Versand von Benachrichtigungen über ntfy (https://ntfy.sh) und/oder Home Assistant.
//!
//! Es wird an jeden eingerichteten Kanal geschickt. Der Versand gilt als gelungen, sobald
//! mindestens ein Kanal die Nachricht angenommen hat; Fehler einzelner Kanäle werden protokolliert.

use crate::storage::Settings;
use serde_json::{json, Value};
use std::time::Duration;

pub struct Message<'a> {
    pub title: &'a str,
    pub message: &'a str,
    pub click: Option<&'a str>,
    pub tags: &'a [&'a str],
    /// Zweiter Knopf „Deal-Alarm öffnen“ (Adresse der Oberfläche), nur wenn eingerichtet
    pub app_link: Option<String>,
}

/// Ist ntfy eingerichtet (Topic eingetragen)?
pub fn ntfy_configured(settings: &Settings) -> bool {
    !settings.ntfy_topic.trim().is_empty()
}

/// Ist Home Assistant eingerichtet (Adresse plus Dienst mit Token oder Webhook)?
pub fn ha_configured(settings: &Settings) -> bool {
    !settings.ha_url.trim().is_empty()
        && (!settings.ha_webhook_id.trim().is_empty() || (!settings.ha_service.trim().is_empty() && !settings.ha_token.trim().is_empty()))
}

/// Sind Geräte für Web-Push angemeldet?
pub fn push_configured(settings: &Settings) -> bool {
    !settings.push_subscriptions.is_empty()
}

/// Kontakt im VAPID-Token: die eigene HTTPS-Adresse, sonst eine neutrale Platzhalter-Adresse
fn push_contact(settings: &Settings) -> String {
    let url = settings.public_url.trim();
    if url.starts_with("https://") { url.to_string() } else { "mailto:deal-alarm@example.org".to_string() }
}

/// Web-Push an alle angemeldeten Geräte. Abgelaufene Anmeldungen landen in [`crate::push::take_expired`].
pub async fn send_push(client: &reqwest::Client, settings: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let url = msg.click.filter(|c| !c.is_empty()).map(str::to_string).or_else(|| msg.app_link.clone());
    let payload = crate::push::Payload { title: msg.title, body: msg.message, url: url.as_deref(), tag: msg.title };
    let out = crate::push::send_all(client, &settings.push_subscriptions, &push_contact(settings), &payload).await;
    crate::push::remember_expired(&out.expired);
    if out.delivered == 0 {
        let mut reasons = out.errors;
        if !out.expired.is_empty() {
            reasons.push(format!("{} Anmeldung(en) abgelaufen – Push auf dem Gerät neu aktivieren", out.expired.len()));
        }
        return Err(reasons.join(" · "));
    }
    for e in &out.errors {
        crate::warn!("Push teilweise fehlgeschlagen – {e}");
    }
    Ok(format!("an {} Gerät{}", out.delivered, if out.delivered == 1 { "" } else { "e" }))
}

/// Sendet an alle eingerichteten Kanäle. Liefert eine kurze Beschreibung der Kanäle, die angenommen haben
/// (z. B. „ntfy-ID abc123, Telegram Nachricht 42“). Gelungen ist der Versand, sobald einer annimmt.
pub async fn send(client: &reqwest::Client, settings: &Settings, msg: Message<'_>) -> Result<String, String> {
    let channels: Vec<Channel> = Channel::ALL.iter().copied().filter(|c| c.configured(settings)).collect();
    if channels.is_empty() {
        return Err("Kein Benachrichtigungsweg eingerichtet – in den Einstellungen unter Benachrichtigungen z. B. Push, E-Mail, Telegram oder ntfy eintragen".into());
    }
    let mut ok = Vec::new();
    let mut errors = Vec::new();
    for channel in channels {
        match channel.send(client, settings, &msg).await {
            Ok(info) => ok.push(format!("{} {info}", channel.name())),
            Err(e) => errors.push(format!("{}: {e}", channel.name())),
        }
    }
    if ok.is_empty() {
        return Err(errors.join(" · "));
    }
    for e in &errors {
        crate::warn!("Benachrichtigung teilweise fehlgeschlagen – {e}");
    }
    Ok(ok.join(", "))
}

/// Verständlicher Grund, warum eine Adresse nicht erreichbar ist (Verbindung abgelehnt, keine Antwort, …).
fn reach_error(base: &str, e: &reqwest::Error) -> String {
    let mut chain = String::new();
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
    while let Some(s) = src {
        chain.push_str(&s.to_string().to_lowercase());
        chain.push(' ');
        src = s.source();
    }
    let why = if e.is_timeout() || chain.contains("timed out") {
        "keine Antwort innerhalb von 20 Sekunden – IP-Adresse und Port prüfen"
    } else if chain.contains("refused") {
        "Verbindung abgelehnt – unter dieser Adresse läuft nichts auf dem Port (IP oder Port falsch?)"
    } else if chain.contains("no route") || chain.contains("unreachable") {
        "Adresse im Netz nicht erreichbar – IP-Adresse prüfen"
    } else if chain.contains("dns") || chain.contains("resolve") || chain.contains("lookup") {
        "Name nicht auflösbar – lieber die IP-Adresse eintragen"
    } else if chain.contains("certificate") || chain.contains("tls") || chain.contains("ssl") {
        "TLS-Fehler – bei einer lokalen Adresse http:// statt https:// verwenden"
    } else {
        "Verbindung fehlgeschlagen"
    };
    format!("{base} nicht erreichbar: {why}")
}

/// Ein Benachrichtigungsweg.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    Push,
    Ntfy,
    HomeAssistant,
    Email,
    Telegram,
    Gotify,
    Discord,
    Matrix,
    Webhook,
}

impl Channel {
    pub const ALL: [Channel; 9] = [
        Channel::Push,
        Channel::Ntfy,
        Channel::HomeAssistant,
        Channel::Email,
        Channel::Telegram,
        Channel::Gotify,
        Channel::Discord,
        Channel::Matrix,
        Channel::Webhook,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Channel::Push => "Push",
            Channel::Ntfy => "ntfy",
            Channel::HomeAssistant => "Home Assistant",
            Channel::Email => "E-Mail",
            Channel::Telegram => "Telegram",
            Channel::Gotify => "Gotify",
            Channel::Discord => "Discord",
            Channel::Matrix => "Matrix",
            Channel::Webhook => "Webhook",
        }
    }

    pub fn configured(self, s: &Settings) -> bool {
        use crate::channels as c;
        match self {
            Channel::Push => push_configured(s),
            Channel::Ntfy => ntfy_configured(s),
            Channel::HomeAssistant => ha_configured(s),
            Channel::Email => c::email_configured(s),
            Channel::Telegram => c::telegram_configured(s),
            Channel::Gotify => c::gotify_configured(s),
            Channel::Discord => c::discord_configured(s),
            Channel::Matrix => c::matrix_configured(s),
            Channel::Webhook => c::webhook_configured(s),
        }
    }

    pub async fn send(self, client: &reqwest::Client, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
        use crate::channels as c;
        match self {
            Channel::Push => send_push(client, s, msg).await,
            Channel::Ntfy => send_ntfy(client, s, msg).await.map(|id| format!("Nachricht {id}")),
            Channel::HomeAssistant => send_home_assistant(client, s, msg).await,
            Channel::Email => c::send_email(s, msg).await,
            Channel::Telegram => c::send_telegram(client, s, msg).await,
            Channel::Gotify => c::send_gotify(client, s, msg).await,
            Channel::Discord => c::send_discord(client, s, msg).await,
            Channel::Matrix => c::send_matrix(client, s, msg).await,
            Channel::Webhook => c::send_webhook(client, s, msg).await,
        }
    }
}

/// Testnachricht über jeden eingerichteten Kanal einzeln: (Kanal, Ergebnis).
pub async fn send_each(client: &reqwest::Client, settings: &Settings, msg: Message<'_>) -> Vec<(Channel, Result<String, String>)> {
    let mut out = Vec::new();
    for channel in Channel::ALL.iter().copied().filter(|c| c.configured(settings)) {
        out.push((channel, channel.send(client, settings, &msg).await));
    }
    out
}

/// Home Assistant: entweder ein Benachrichtigungsdienst über die REST-API (Langzeit-Token) oder ein Webhook,
/// der eine Automation auslöst. Für die Companion-App werden Link und Knöpfe mitgeschickt.
pub async fn send_home_assistant(client: &reqwest::Client, settings: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let base = settings.ha_url.trim().trim_end_matches('/');
    let click = msg.click.filter(|c| !c.is_empty());
    let app = msg.app_link.as_deref().filter(|a| !a.is_empty());
    let mut actions = Vec::new();
    if let Some(url) = click {
        actions.push(json!({"action": "URI", "title": "Zum Angebot", "uri": url}));
    }
    if let Some(url) = app {
        actions.push(json!({"action": "URI", "title": "Deal-Alarm öffnen", "uri": url}));
    }
    let open = click.or(app);
    let urgent = settings.ntfy_priority >= 4 || settings.ntfy_priority <= 0;
    let mut data = json!({
        "tag": "deal-alarm",
        "group": "deal-alarm",
        "push": {"interruption-level": if urgent { "time-sensitive" } else { "active" }},
        "priority": if urgent { "high" } else { "normal" },
        "ttl": 0,
    });
    if let Some(url) = open {
        data["url"] = json!(url); // iOS
        data["clickAction"] = json!(url); // Android
    }
    if !actions.is_empty() {
        data["actions"] = json!(actions);
    }
    let webhook = settings.ha_webhook_id.trim();
    let (request, target) = if !webhook.is_empty() {
        // Webhook: die Automation in HA bekommt title, message, url und app_url als trigger.json
        let body = json!({"title": msg.title, "message": msg.message, "url": click, "app_url": app, "tags": msg.tags});
        (client.post(format!("{base}/api/webhook/{webhook}")).json(&body), "Webhook".to_string())
    } else {
        let service = settings.ha_service.trim().trim_start_matches("notify.");
        let body = json!({"title": msg.title, "message": msg.message, "data": data});
        (
            client.post(format!("{base}/api/services/notify/{service}")).bearer_auth(settings.ha_token.trim()).json(&body),
            format!("notify.{service}"),
        )
    };
    let response = request.timeout(Duration::from_secs(20)).send().await.map_err(|e| reach_error(base, &e))?;
    let status = response.status();
    if status == 401 || status == 403 {
        return Err(format!("HTTP {} – Langzeit-Zugriffstoken prüfen", status.as_u16()));
    }
    if status == 400 || status == 404 {
        return Err(format!("HTTP {} – Dienst „{target}“ gibt es nicht (Name in HA unter Entwicklerwerkzeuge → Aktionen prüfen)", status.as_u16()));
    }
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    crate::info!("Home Assistant: Nachricht an {target} angenommen");
    Ok(target)
}

/// Sendet eine Nachricht an ntfy und liefert die Nachrichten-ID, die der ntfy-Server vergeben hat.
pub async fn send_ntfy(client: &reqwest::Client, settings: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let server = if settings.ntfy_server.trim().is_empty() { "https://ntfy.sh" } else { settings.ntfy_server.trim() };
    let server = server.trim_end_matches('/');
    let topic = settings.ntfy_topic.trim();
    if topic.is_empty() {
        return Err("Kein ntfy-Topic konfiguriert".into());
    }
    let mut payload = json!({
        "topic": topic,
        "title": msg.title,
        "message": msg.message,
        "priority": if settings.ntfy_priority > 0 { settings.ntfy_priority } else { 4 },
        "tags": msg.tags,
    });
    let mut actions = Vec::new();
    if let Some(click) = msg.click.filter(|c| !c.is_empty()) {
        payload["click"] = json!(click);
        actions.push(json!({"action": "view", "label": "Zum Angebot", "url": click}));
    }
    if let Some(app) = msg.app_link.as_deref().filter(|a| !a.is_empty()) {
        if payload.get("click").is_none() {
            payload["click"] = json!(app);
        }
        actions.push(json!({"action": "view", "label": "Deal-Alarm öffnen", "url": app}));
    }
    if !actions.is_empty() {
        payload["actions"] = json!(actions);
    }
    // JSON-Publishing an die Server-Root erlaubt Umlaute in Titel und Text
    let mut request = client.post(server).json(&payload).timeout(Duration::from_secs(20));
    if !settings.ntfy_token.is_empty() {
        request = request.bearer_auth(&settings.ntfy_token);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    if status == 401 || status == 403 {
        return Err(format!("ntfy lehnt ab (HTTP {}) – Access-Token oder Schreibrecht auf Topic „{topic}“ prüfen", status.as_u16()));
    }
    if !status.is_success() {
        return Err(format!("ntfy antwortet mit HTTP {}", status.as_u16()));
    }
    let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("?").to_string();
    // Nur eine echte ntfy-Antwort enthält eine Nachrichten-ID. Ein 200 von etwas anderem
    // (z. B. Reverse-Proxy, falsche Server-URL) würde sonst als Erfolg durchgehen.
    let data: Option<Value> = response.json().await.ok();
    let id = data.as_ref().and_then(|d| d.get("id")).and_then(Value::as_str).filter(|id| !id.is_empty());
    let Some(id) = id else {
        return Err(format!(
            "Antwort von {server} ist keine ntfy-Antwort (HTTP {}, {content_type}) – Server-URL prüfen",
            status.as_u16()
        ));
    };
    if let Some(answered) = data.as_ref().and_then(|d| d.get("topic")).and_then(Value::as_str) {
        if answered != topic {
            return Err(format!("ntfy hat die Nachricht unter Topic „{answered}“ statt „{topic}“ angenommen"));
        }
    }
    crate::info!("ntfy: Nachricht {id} an {server}/{topic} angenommen");
    Ok(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};

    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}")
    }

    fn settings(server: String) -> Settings {
        Settings { ntfy_server: server, ntfy_topic: "demo".into(), ..Default::default() }
    }

    fn msg() -> Message<'static> {
        Message { title: "t", message: "m", click: Some("https://x"), tags: &["a"], app_link: None }
    }

    #[tokio::test]
    async fn accepts_real_ntfy_answer_and_rejects_others() {
        let client = reqwest::Client::new();
        let ok = serve(Router::new().route("/", post(|Json(v): Json<Value>| async move {
            Json(json!({"id": "abc123", "topic": v["topic"], "title": v["title"]}))
        }))).await;
        assert_eq!(send(&client, &settings(ok), msg()).await.unwrap(), "ntfy Nachricht abc123");

        // 200 ohne ntfy-Antwort (z. B. Reverse-Proxy) ist kein Erfolg
        let proxy = serve(Router::new().route("/", post(|| async { "<html>hi</html>" }))).await;
        let err = send(&client, &settings(proxy), msg()).await.unwrap_err();
        assert!(err.contains("keine ntfy-Antwort"), "{err}");

        // Falsches Topic in der Antwort
        let wrong = serve(Router::new().route("/", post(|| async { Json(json!({"id": "x", "topic": "other"})) }))).await;
        assert!(send(&client, &settings(wrong), msg()).await.unwrap_err().contains("other"));

        let denied = serve(Router::new().route("/", post(|| async { (axum::http::StatusCode::FORBIDDEN, "no") }))).await;
        assert!(send(&client, &settings(denied), msg()).await.unwrap_err().contains("HTTP 403"));

        // Zweiter Knopf zur Oberfläche
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Value::Null));
        let store = seen.clone();
        let echo = serve(Router::new().route("/", post(move |Json(v): Json<Value>| {
            let store = store.clone();
            async move {
                *store.lock().unwrap() = v.clone();
                Json(json!({"id": "a1", "topic": v["topic"]}))
            }
        }))).await;
        let with_app = Message { app_link: Some("https://deals.example/#geraet=w1".into()), ..msg() };
        send(&client, &settings(echo), with_app).await.unwrap();
        let sent = seen.lock().unwrap().clone();
        assert_eq!(sent["click"], "https://x");
        assert_eq!(sent["actions"][0]["label"], "Zum Angebot");
        assert_eq!(sent["actions"][1]["url"], "https://deals.example/#geraet=w1");

        let no_topic = Settings { ntfy_topic: " ".into(), ..Default::default() };
        assert!(send(&client, &no_topic, msg()).await.unwrap_err().contains("Kein Benachrichtigungsweg"));
    }

    async fn recording_server(status: u16) -> (String, std::sync::Arc<std::sync::Mutex<Vec<(String, Option<String>, Value)>>>) {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let store = seen.clone();
        let router = Router::new().fallback(move |req: axum::extract::Request| {
            let store = store.clone();
            async move {
                let path = req.uri().path().to_string();
                let auth = req.headers().get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string);
                let bytes = axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                store.lock().unwrap().push((path, auth, body));
                (axum::http::StatusCode::from_u16(status).unwrap(), Json(json!([])))
            }
        });
        (serve(router).await, seen)
    }

    #[tokio::test]
    async fn home_assistant_service_call_with_link_and_buttons() {
        let client = reqwest::Client::new();
        let (url, seen) = recording_server(200).await;
        let s = Settings { ntfy_topic: String::new(), ha_url: format!("{url}/"), ha_token: "tok".into(), ha_service: "notify.mobile_app_iphone".into(), ..Default::default() };
        let m = Message { app_link: Some("https://deals.example/#geraet=w1".into()), ..msg() };
        assert_eq!(send(&client, &s, m).await.unwrap(), "Home Assistant notify.mobile_app_iphone");
        let calls = seen.lock().unwrap().clone();
        let (path, auth, body) = &calls[0];
        assert_eq!(path, "/api/services/notify/mobile_app_iphone");
        assert_eq!(auth.as_deref(), Some("Bearer tok"));
        assert_eq!((body["title"].as_str(), body["message"].as_str()), (Some("t"), Some("m")));
        assert_eq!(body["data"]["url"], "https://x");
        assert_eq!(body["data"]["clickAction"], "https://x");
        assert_eq!(body["data"]["actions"][1]["uri"], "https://deals.example/#geraet=w1");
        assert_eq!(body["data"]["push"]["interruption-level"], "time-sensitive");
    }

    #[tokio::test]
    async fn home_assistant_webhook_and_fallback_between_channels() {
        let client = reqwest::Client::new();
        let (url, seen) = recording_server(200).await;
        // Webhook braucht kein Token; ntfy (nicht erreichbar) fällt aus, HA nimmt an: insgesamt Erfolg
        let s = Settings { ntfy_server: "http://127.0.0.1:9".into(), ntfy_topic: "demo".into(), ha_url: url.clone(), ha_webhook_id: "deal-alarm-geheim".into(), ..Default::default() };
        assert_eq!(send(&client, &s, msg()).await.unwrap(), "Home Assistant Webhook");
        let calls = seen.lock().unwrap().clone();
        assert_eq!(calls[0].0, "/api/webhook/deal-alarm-geheim");
        assert_eq!(calls[0].2["url"], "https://x");

        // Falscher Dienst: verständlicher Fehler, beide Kanäle im Text
        let (bad, _) = recording_server(400).await;
        let s = Settings { ntfy_server: "http://127.0.0.1:9".into(), ntfy_topic: "demo".into(), ha_url: bad, ha_token: "t".into(), ha_service: "mobile_app_x".into(), ..Default::default() };
        let err = send(&client, &s, msg()).await.unwrap_err();
        assert!(err.contains("ntfy:") && err.contains("notify.mobile_app_x"), "{err}");

        // Nicht erreichbar: verständlicher Grund statt Rohtext
        let s = Settings { ntfy_topic: String::new(), ha_url: "http://127.0.0.1:9".into(), ha_token: "t".into(), ha_service: "x".into(), ..Default::default() };
        let err = send(&client, &s, msg()).await.unwrap_err();
        assert!(err.contains("Verbindung abgelehnt"), "{err}");
        // Test je Kanal: beide Ergebnisse einzeln
        let s = Settings { ntfy_server: "http://127.0.0.1:9".into(), ntfy_topic: "demo".into(), ..s };
        let each = send_each(&client, &s, msg()).await;
        assert_eq!(each.len(), 2);
        assert!(each.iter().all(|(_, r)| r.is_err()));
    }
}
