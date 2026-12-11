//! Weitere Benachrichtigungswege neben ntfy, Home Assistant und Web-Push: E-Mail (SMTP), Gotify, Telegram,
//! Discord, Matrix und ein allgemeiner Webhook (z. B. für n8n, Node-RED, Slack-kompatible Dienste).
//!
//! Jeder Weg liefert `Ok(kurze Beschreibung)` oder `Err(verständlicher Grund)`; das Zusammenführen und die
//! Testnachricht je Weg übernimmt `notifier`.

use crate::notifier::Message;
use crate::storage::Settings;
use serde_json::json;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(20);

/// Text der Nachricht mit Links (für Wege ohne eigene Knöpfe).
fn text_with_links(msg: &Message<'_>) -> String {
    let mut text = msg.message.to_string();
    if let Some(url) = msg.click.filter(|c| !c.is_empty()) {
        text.push_str(&format!("\n\nZum Angebot: {url}"));
    }
    if let Some(app) = msg.app_link.as_deref().filter(|a| !a.is_empty()) {
        text.push_str(&format!("\nDeal-Alarm öffnen: {app}"));
    }
    text
}

/// HTTP-Antwort prüfen: Erfolg oder verständlicher Fehler (mit Hinweis bei 401/403/404).
async fn check(response: Result<reqwest::Response, reqwest::Error>, what: &str) -> Result<reqwest::Response, String> {
    let response = response.map_err(|e| {
        if e.is_timeout() { format!("{what}: keine Antwort innerhalb von 20 Sekunden") } else { format!("{what} nicht erreichbar ({e})") }
    })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body: String = response.text().await.unwrap_or_default().chars().take(200).collect();
    let hint = match status.as_u16() {
        401 | 403 => " – Token bzw. Zugangsdaten prüfen",
        404 => " – Adresse, Chat bzw. Raum prüfen",
        _ => "",
    };
    Err(format!("{what} antwortet mit HTTP {}{hint}{}", status.as_u16(), if body.is_empty() { String::new() } else { format!(" ({})", body.trim()) }))
}

// ---------- E-Mail ----------

pub fn email_configured(s: &Settings) -> bool {
    !s.smtp_host.trim().is_empty() && !s.mail_to.trim().is_empty()
}

pub async fn send_email(s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    use lettre::message::header::ContentType;
    use lettre::transport::smtp::authentication::Credentials;
    use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};

    let from_text = if s.mail_from.trim().is_empty() { s.smtp_user.trim() } else { s.mail_from.trim() };
    let from: lettre::message::Mailbox = format!("Deal-Alarm <{from_text}>")
        .parse()
        .or_else(|_| from_text.parse())
        .map_err(|_| format!("Absender „{from_text}“ ist keine gültige E-Mail-Adresse"))?;
    let mut builder = lettre::Message::builder().from(from).subject(msg.title).header(ContentType::TEXT_PLAIN);
    let mut count = 0;
    for to in s.mail_to.split([',', ';', ' ']).map(str::trim).filter(|t| !t.is_empty()) {
        builder = builder.to(to.parse().map_err(|_| format!("Empfänger „{to}“ ist keine gültige E-Mail-Adresse"))?);
        count += 1;
    }
    let email = builder.body(text_with_links(msg)).map_err(|e| format!("E-Mail konnte nicht erstellt werden ({e})"))?;

    let host = s.smtp_host.trim();
    let port = if s.smtp_port > 0 { s.smtp_port as u16 } else { 587 };
    let transport = match s.smtp_security.trim() {
        // direkt verschlüsselt (meist Port 465)
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(host),
        // unverschlüsselt (nur im eigenen Netz, z. B. ein lokaler Mailserver)
        "none" => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)),
        // Standard: STARTTLS (meist Port 587)
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(host),
    }
    .map_err(|e| format!("SMTP-Server „{host}“: {e}"))?
    .port(port)
    .timeout(Some(TIMEOUT));
    let transport = if s.smtp_user.trim().is_empty() {
        transport
    } else {
        transport.credentials(Credentials::new(s.smtp_user.trim().to_string(), s.smtp_password.clone()))
    };
    transport.build().send(email).await.map_err(|e| {
        let text = e.to_string();
        let lower = text.to_lowercase();
        if lower.contains("authentication") || lower.contains("535") {
            "SMTP-Anmeldung abgelehnt – Benutzer und Passwort (bei Gmail ein App-Passwort) prüfen".to_string()
        } else {
            format!("Versand über {host}:{port} fehlgeschlagen ({text})")
        }
    })?;
    Ok(format!("an {count} Empfänger"))
}

// ---------- Gotify ----------

pub fn gotify_configured(s: &Settings) -> bool {
    !s.gotify_url.trim().is_empty() && !s.gotify_token.trim().is_empty()
}

pub async fn send_gotify(client: &reqwest::Client, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let base = s.gotify_url.trim().trim_end_matches('/');
    let mut body = json!({
        "title": msg.title,
        "message": text_with_links(msg),
        "priority": if s.ntfy_priority > 0 { s.ntfy_priority * 2 } else { 8 },
    });
    if let Some(url) = msg.click.filter(|c| !c.is_empty()).map(str::to_string).or_else(|| msg.app_link.clone()) {
        body["extras"] = json!({"client::notification": {"click": {"url": url}}});
    }
    let response = client.post(format!("{base}/message")).header("X-Gotify-Key", s.gotify_token.trim()).json(&body).timeout(TIMEOUT).send().await;
    check(response, "Gotify").await?;
    Ok("angenommen".into())
}

// ---------- Telegram ----------

pub fn telegram_configured(s: &Settings) -> bool {
    !s.telegram_token.trim().is_empty() && !s.telegram_chat_id.trim().is_empty()
}

pub async fn send_telegram(client: &reqwest::Client, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    send_telegram_to(client, "https://api.telegram.org", s, msg).await
}

pub async fn send_telegram_to(client: &reqwest::Client, api: &str, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let mut buttons = vec![];
    if let Some(url) = msg.click.filter(|c| c.starts_with("http")) {
        buttons.push(json!({"text": "Zum Angebot", "url": url}));
    }
    if let Some(app) = msg.app_link.as_deref().filter(|a| a.starts_with("https://")) {
        buttons.push(json!({"text": "Deal-Alarm öffnen", "url": app}));
    }
    let mut body = json!({
        "chat_id": s.telegram_chat_id.trim(),
        "text": format!("{}\n\n{}", msg.title, msg.message),
        "disable_web_page_preview": true,
    });
    if !buttons.is_empty() {
        body["reply_markup"] = json!({"inline_keyboard": [buttons]});
    }
    let url = format!("{api}/bot{}/sendMessage", s.telegram_token.trim());
    let response = check(client.post(url).json(&body).timeout(TIMEOUT).send().await, "Telegram").await?;
    let data: serde_json::Value = response.json().await.unwrap_or_default();
    if data["ok"] != true {
        return Err(format!("Telegram: {}", data["description"].as_str().unwrap_or("Nachricht nicht angenommen")));
    }
    Ok(format!("Nachricht {}", data["result"]["message_id"]))
}

// ---------- Discord ----------

pub fn discord_configured(s: &Settings) -> bool {
    s.discord_webhook.trim().starts_with("https://")
}

pub async fn send_discord(client: &reqwest::Client, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let mut embed = json!({"title": msg.title, "description": msg.message, "color": 0x20c070});
    if let Some(url) = msg.click.filter(|c| c.starts_with("http")) {
        embed["url"] = json!(url);
    }
    let body = json!({"username": "Deal-Alarm", "content": if msg.app_link.is_some() { msg.app_link.clone().unwrap_or_default() } else { String::new() }, "embeds": [embed]});
    check(client.post(s.discord_webhook.trim()).json(&body).timeout(TIMEOUT).send().await, "Discord").await?;
    Ok("angenommen".into())
}

// ---------- Matrix ----------

pub fn matrix_configured(s: &Settings) -> bool {
    !s.matrix_homeserver.trim().is_empty() && !s.matrix_token.trim().is_empty() && !s.matrix_room.trim().is_empty()
}

pub async fn send_matrix(client: &reqwest::Client, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let base = s.matrix_homeserver.trim().trim_end_matches('/');
    let room = urlencoding::encode(s.matrix_room.trim());
    let txn = format!("deal-alarm-{}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default());
    let body = json!({"msgtype": "m.text", "body": format!("{}\n\n{}", msg.title, text_with_links(msg))});
    let url = format!("{base}/_matrix/client/v3/rooms/{room}/send/m.room.message/{txn}");
    check(client.put(url).bearer_auth(s.matrix_token.trim()).json(&body).timeout(TIMEOUT).send().await, "Matrix").await?;
    Ok("angenommen".into())
}

// ---------- Webhook ----------

pub fn webhook_configured(s: &Settings) -> bool {
    let u = s.webhook_url.trim();
    u.starts_with("https://") || u.starts_with("http://")
}

/// JSON an eine eigene Adresse: `{title, message, url, app_url, tags, text}` (`text` für Slack-/Mattermost-kompatible Empfänger).
pub async fn send_webhook(client: &reqwest::Client, s: &Settings, msg: &Message<'_>) -> Result<String, String> {
    let body = json!({
        "title": msg.title,
        "message": msg.message,
        "url": msg.click.filter(|c| !c.is_empty()),
        "app_url": msg.app_link,
        "tags": msg.tags,
        "text": format!("*{}*\n{}", msg.title, text_with_links(msg)),
    });
    check(client.post(s.webhook_url.trim()).json(&body).timeout(TIMEOUT).send().await, "Webhook").await?;
    Ok("angenommen".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::Request, Router};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<(String, String, Option<String>, serde_json::Value)>>>;

    /// Test-Server: merkt sich Methode, Pfad, Authorization/X-Gotify-Key und JSON; antwortet mit `answer`.
    async fn serve(answer: serde_json::Value) -> (String, Seen) {
        let seen: Seen = Arc::default();
        let store = seen.clone();
        let router = Router::new().fallback(move |req: Request| {
            let (store, answer) = (store.clone(), answer.clone());
            async move {
                let method = req.method().to_string();
                let path = req.uri().to_string();
                let auth = req.headers().get("authorization").or(req.headers().get("x-gotify-key")).and_then(|v| v.to_str().ok()).map(str::to_string);
                let bytes = axum::body::to_bytes(req.into_body(), 1 << 20).await.unwrap();
                store.lock().unwrap().push((method, path, auth, serde_json::from_slice(&bytes).unwrap_or_default()));
                axum::Json(answer)
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (base, seen)
    }

    fn msg() -> Message<'static> {
        Message { title: "Gerät: 1.379,00 € bei expert", message: "21,00 € unter Wunsch", click: Some("https://shop/x"), tags: &["moneybag"], app_link: Some("https://deals.example/#geraet=w1".into()) }
    }

    #[tokio::test]
    async fn gotify_telegram_discord_matrix_webhook_send_the_right_requests() {
        let client = reqwest::Client::new();
        let (base, seen) = serve(json!({"ok": true, "result": {"message_id": 42}})).await;
        let s = Settings {
            gotify_url: format!("{base}/"),
            gotify_token: "gtok".into(),
            telegram_token: "123:abc".into(),
            telegram_chat_id: "4711".into(),
            discord_webhook: format!("{base}/discord"),
            matrix_homeserver: base.clone(),
            matrix_token: "mtok".into(),
            matrix_room: "!raum:example.org".into(),
            webhook_url: format!("{base}/hook"),
            ..Default::default()
        };
        assert!(gotify_configured(&s) && telegram_configured(&s) && matrix_configured(&s) && webhook_configured(&s));
        assert!(!discord_configured(&s), "Discord nur mit https");
        send_gotify(&client, &s, &msg()).await.unwrap();
        assert_eq!(send_telegram_to(&client, &base, &s, &msg()).await.unwrap(), "Nachricht 42");
        send_discord(&client, &s, &msg()).await.unwrap();
        send_matrix(&client, &s, &msg()).await.unwrap();
        send_webhook(&client, &s, &msg()).await.unwrap();
        let calls = seen.lock().unwrap().clone();
        let (_, path, auth, body) = &calls[0];
        assert_eq!((path.as_str(), auth.as_deref()), ("/message", Some("gtok")));
        assert_eq!(body["extras"]["client::notification"]["click"]["url"], "https://shop/x");
        let (_, path, _, body) = &calls[1];
        assert_eq!(path, "/bot123:abc/sendMessage");
        assert_eq!(body["chat_id"], "4711");
        assert_eq!(body["reply_markup"]["inline_keyboard"][0][0]["url"], "https://shop/x");
        assert_eq!(calls[2].3["embeds"][0]["url"], "https://shop/x");
        let (method, path, auth, body) = &calls[3];
        assert_eq!(method, "PUT");
        assert!(path.starts_with("/_matrix/client/v3/rooms/%21raum%3Aexample.org/send/m.room.message/deal-alarm-"), "{path}");
        assert_eq!(auth.as_deref(), Some("Bearer mtok"));
        assert!(body["body"].as_str().unwrap().contains("Zum Angebot: https://shop/x"));
        assert_eq!(calls[4].3["url"], "https://shop/x");
        assert_eq!(calls[4].3["app_url"], "https://deals.example/#geraet=w1");
    }

    #[tokio::test]
    async fn errors_are_explained() {
        let client = reqwest::Client::new();
        // Telegram meldet ok:false
        let (base, _) = serve(json!({"ok": false, "description": "Bad Request: chat not found"})).await;
        let s = Settings { telegram_token: "1:x".into(), telegram_chat_id: "1".into(), ..Default::default() };
        assert!(send_telegram_to(&client, &base, &s, &msg()).await.unwrap_err().contains("chat not found"));
        // nicht erreichbar
        let s = Settings { webhook_url: "http://127.0.0.1:9/x".into(), ..Default::default() };
        assert!(send_webhook(&client, &s, &msg()).await.unwrap_err().contains("Webhook nicht erreichbar"));
    }

    /// Winziger SMTP-Server für den Test: nimmt eine Mail an und gibt den DATA-Teil zurück.
    async fn smtp_server() -> (u16, tokio::sync::oneshot::Receiver<String>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"220 test ESMTP\r\n").await.unwrap();
            let mut data = String::new();
            let mut in_data = false;
            while let Ok(Some(line)) = lines.next_line().await {
                if in_data {
                    if line == "." {
                        in_data = false;
                        write.write_all(b"250 OK\r\n").await.unwrap();
                    } else {
                        data.push_str(&line);
                        data.push('\n');
                    }
                    continue;
                }
                let upper = line.to_uppercase();
                let reply: &[u8] = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                    b"250-test\r\n250 AUTH PLAIN LOGIN\r\n"
                } else if upper.starts_with("DATA") {
                    in_data = true;
                    b"354 go\r\n"
                } else if upper.starts_with("QUIT") {
                    let _ = write.write_all(b"221 bye\r\n").await;
                    break;
                } else if upper.starts_with("AUTH") {
                    b"235 ok\r\n"
                } else {
                    b"250 OK\r\n"
                };
                write.write_all(reply).await.unwrap();
            }
            let _ = tx.send(data);
        });
        (port, rx)
    }

    #[tokio::test]
    async fn email_is_sent_via_smtp() {
        let (port, rx) = smtp_server().await;
        let s = Settings {
            smtp_host: "127.0.0.1".into(),
            smtp_port: port as i64,
            smtp_security: "none".into(),
            mail_from: "alarm@example.org".into(),
            mail_to: "ich@example.org, partner@example.org".into(),
            ..Default::default()
        };
        assert!(email_configured(&s));
        assert_eq!(send_email(&s, &msg()).await.unwrap(), "an 2 Empfänger");
        let data = rx.await.unwrap();
        assert!(data.contains("Subject: =?utf-8?") || data.contains("Subject: Ger"), "{data}");
        assert!(data.contains("Zum Angebot: https://shop/x"), "{data}");
        // ungültiger Empfänger: verständlicher Fehler
        let bad = Settings { mail_to: "keine-adresse".into(), ..s };
        assert!(send_email(&bad, &msg()).await.unwrap_err().contains("keine gültige E-Mail-Adresse"));
    }
}
