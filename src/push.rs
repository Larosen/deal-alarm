//! Web-Push direkt an die App auf dem Home-Bildschirm (iPhone ab iOS 16.4, Android, Desktop-Browser).
//!
//! Der Deal-Alarm hat ein eigenes VAPID-Schlüsselpaar (einmal erzeugt, im Datenordner gespeichert). Browser
//! melden sich mit diesem öffentlichen Schlüssel an und liefern eine Push-Adresse (`endpoint`) samt Schlüsseln;
//! die Nachricht wird nach RFC 8291 verschlüsselt an den Push-Dienst des Browsers geschickt (Apple, Google,
//! Mozilla). Funktioniert nur, wenn die Oberfläche über HTTPS aufgerufen wird.

use crate::storage::PushSubscription;
use base64::Engine as _;
use serde_json::json;
use std::sync::OnceLock;
use std::time::Duration;
use web_push_native::jwt_simple::algorithms::{ECDSAP256PublicKeyLike, ES256KeyPair};
use web_push_native::{p256, Auth, WebPushBuilder};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

fn key_file() -> std::path::PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("deal-alarm-test-push-key-{}.txt", std::process::id()));
    }
    std::path::PathBuf::from(std::env::var("DATA_DIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "./data".into())).join("push-key.txt")
}

/// Wurde der Schlüssel bei diesem Start neu erzeugt? Dann gelten bestehende Anmeldungen nicht mehr.
static CREATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn key_was_created() -> bool {
    keypair();
    CREATED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Schlüsseldatei sicher schreiben: nur für den Eigentümer lesbar, über eine Zwischendatei (kein halber Schlüssel
/// nach einem Absturz).
fn write_key(text: &str) -> std::io::Result<()> {
    let path = key_file();
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

/// Das VAPID-Schlüsselpaar: aus dem Datenordner oder neu erzeugt (und dort gespeichert).
fn keypair() -> &'static ES256KeyPair {
    static KEY: OnceLock<ES256KeyPair> = OnceLock::new();
    KEY.get_or_init(|| {
        if let Some(kp) = std::fs::read_to_string(key_file())
            .ok()
            .and_then(|t| B64.decode(t.trim()).ok())
            .and_then(|b| ES256KeyPair::from_bytes(&b).ok())
        {
            return kp;
        }
        let kp = ES256KeyPair::generate();
        CREATED.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Err(e) = write_key(&B64.encode(kp.to_bytes())) {
            crate::warn!("Push: Schlüssel konnte nicht gespeichert werden ({e}) – Anmeldungen gelten nur bis zum Neustart");
        }
        kp
    })
}

/// Öffentlicher Schlüssel für `pushManager.subscribe({ applicationServerKey })` (Base64url, unkomprimiert).
pub fn public_key() -> String {
    B64.encode(keypair().public_key().public_key().to_bytes_uncompressed())
}

/// Abgelaufene Anmeldungen aus den letzten Versänden (werden vom Aufrufer aus den Einstellungen entfernt).
static EXPIRED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn remember_expired(endpoints: &[String]) {
    EXPIRED.lock().unwrap().extend(endpoints.iter().cloned());
}

pub fn take_expired() -> Vec<String> {
    std::mem::take(&mut *EXPIRED.lock().unwrap())
}

/// Ergebnis eines Versands an alle angemeldeten Geräte.
#[derive(Debug, Default)]
pub struct Outcome {
    pub delivered: usize,
    pub errors: Vec<String>,
    /// Abgelaufene Anmeldungen (HTTP 404/410): sollten entfernt werden
    pub expired: Vec<String>,
}

/// Inhalt der Push-Nachricht (wird vom Service Worker angezeigt).
pub struct Payload<'a> {
    pub title: &'a str,
    pub body: &'a str,
    /// Wohin ein Tipp auf die Nachricht führt (Angebot bzw. Oberfläche)
    pub url: Option<&'a str>,
    pub tag: &'a str,
}

pub async fn send_all(client: &reqwest::Client, subs: &[PushSubscription], contact: &str, payload: &Payload<'_>) -> Outcome {
    let body = json!({"title": payload.title, "body": payload.body, "url": payload.url, "tag": payload.tag}).to_string();
    let mut out = Outcome::default();
    for sub in subs {
        match send_one(client, sub, contact, &body).await {
            Ok(()) => out.delivered += 1,
            Err(SendError::Expired) => out.expired.push(sub.endpoint.clone()),
            Err(SendError::Other(e)) => out.errors.push(format!("{}: {e}", sub.label_or_host())),
        }
    }
    out
}

enum SendError {
    Expired,
    Other(String),
}

async fn send_one(client: &reqwest::Client, sub: &PushSubscription, contact: &str, body: &str) -> Result<(), SendError> {
    let other = |e: String| SendError::Other(e);
    let endpoint: http::Uri = sub.endpoint.parse().map_err(|_| other("ungültige Push-Adresse".into()))?;
    let ua_public = B64
        .decode(sub.p256dh.trim())
        .ok()
        .and_then(|b| p256::PublicKey::from_sec1_bytes(&b).ok())
        .ok_or_else(|| other("ungültiger Schlüssel der Anmeldung".into()))?;
    let auth_bytes = B64.decode(sub.auth.trim()).map_err(|_| other("ungültiger Schlüssel der Anmeldung".into()))?;
    if auth_bytes.len() != 16 {
        return Err(other("ungültiger Schlüssel der Anmeldung".into()));
    }
    let request = WebPushBuilder::new(endpoint, ua_public, Auth::clone_from_slice(&auth_bytes))
        // Push-Dienste lehnen Tokens ab, die mehr als 24 h gültig sind – mit Abstand darunter bleiben
        .with_valid_duration(Duration::from_secs(12 * 3600))
        .with_vapid(keypair(), contact)
        .build(body.as_bytes().to_vec())
        .map_err(|e| other(e.to_string()))?;
    let mut builder = client.post(&sub.endpoint).timeout(Duration::from_secs(20));
    for (name, value) in request.headers() {
        if name != "content-length" {
            builder = builder.header(name.as_str(), value.as_bytes());
        }
    }
    // Hohe Dringlichkeit, damit iOS die Nachricht sofort zustellt
    let response = builder.header("Urgency", "high").body(request.into_body()).send().await.map_err(|e| other(e.to_string()))?;
    match response.status().as_u16() {
        200..=299 => Ok(()),
        404 | 410 => Err(SendError::Expired),
        code => Err(other(format!("Push-Dienst antwortet mit HTTP {code}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_key_is_uncompressed_p256() {
        let key = B64.decode(public_key()).unwrap();
        assert_eq!(key.len(), 65);
        assert_eq!(key[0], 4);
    }

    #[tokio::test]
    async fn sends_encrypted_message_and_detects_expired_subscriptions() {
        use axum::{routing::post, Router};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let store = seen.clone();
        let router = Router::new()
            .route("/ok", post(move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                let store = store.clone();
                async move {
                    store.lock().unwrap().push((headers, body.len()));
                    axum::http::StatusCode::CREATED
                }
            }))
            .route("/gone", post(|| async { axum::http::StatusCode::GONE }));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        // Schlüssel eines „Browsers“
        let ua = p256::SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        let p256dh = B64.encode(ua.public_key().to_encoded_point(false).as_bytes());
        let auth = B64.encode([7u8; 16]);
        let sub = |path: &str| PushSubscription { endpoint: format!("{base}{path}"), p256dh: p256dh.clone(), auth: auth.clone(), ..Default::default() };
        let payload = Payload { title: "T", body: "B", url: Some("https://x"), tag: "t" };
        let out = send_all(&reqwest::Client::new(), &[sub("/ok"), sub("/gone")], "mailto:test@example.org", &payload).await;
        assert_eq!(out.delivered, 1);
        assert_eq!(out.expired, vec![format!("{base}/gone")]);
        let (headers, len) = seen.lock().unwrap()[0].clone();
        assert_eq!(headers["content-encoding"], "aes128gcm");
        assert!(headers["authorization"].to_str().unwrap().starts_with("vapid t="));
        assert!(len > 86, "verschlüsselte Nachricht mit Kopf");
        // kaputte Anmeldung: Fehler statt Absturz
        let bad = PushSubscription { endpoint: format!("{base}/ok"), p256dh: "xx".into(), auth: auth.clone(), ..Default::default() };
        let out = send_all(&reqwest::Client::new(), &[bad], "mailto:test@example.org", &payload).await;
        assert_eq!((out.delivered, out.errors.len()), (0, 1));
    }
}
