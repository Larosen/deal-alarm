//! Gemeinsame Hilfsfunktionen für die Shop-Abfragen.

use crate::model::Coords;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, USER_AGENT as UA};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:131.0) Gecko/20100101 Firefox/131.0";

/// HTTP-Client mit Browser-Kennung; `accept` setzt den Accept-Header.
pub fn http_client(accept: &str) -> reqwest::Client {
    let mut headers = HeaderMap::new();
    headers.insert(UA, HeaderValue::from_static(USER_AGENT));
    headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("de-DE,de;q=0.9,en;q=0.5"));
    headers.insert(ACCEPT, HeaderValue::from_str(accept).unwrap_or_else(|_| HeaderValue::from_static("*/*")));
    reqwest::Client::builder()
        .default_headers(headers)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("HTTP-Client")
}

static PLZ_CACHE: OnceLock<Mutex<HashMap<String, Option<Coords>>>> = OnceLock::new();

/// Geo-Koordinaten für eine deutsche PLZ (`None` bei Fehler; Erfolge werden gemerkt).
pub async fn plz_coordinates(plz: &str) -> Option<Coords> {
    let plz = plz.trim();
    if plz.len() != 5 || !plz.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let cache = PLZ_CACHE.get_or_init(Default::default);
    if let Some(Some(hit)) = cache.lock().unwrap().get(plz) {
        return Some(*hit);
    }
    let found = lookup_plz(plz).await;
    if found.is_some() {
        cache.lock().unwrap().insert(plz.to_string(), found);
    }
    found
}

async fn lookup_plz(plz: &str) -> Option<Coords> {
    let response = reqwest::Client::new()
        .get(format!("https://api.zippopotam.us/de/{plz}"))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let data: serde_json::Value = response.json().await.ok()?;
    let place = data["places"].get(0)?;
    Some((place["latitude"].as_str()?.parse().ok()?, place["longitude"].as_str()?.parse().ok()?))
}

#[cfg(test)]
pub fn seed_plz(plz: &str, coords: Coords) {
    PLZ_CACHE.get_or_init(Default::default).lock().unwrap().insert(plz.to_string(), Some(coords));
}

/// Wie [`http_client`], aber mit Cookie-Speicher (Shops, die eine Sitzung erwarten).
pub fn http_client_with_cookies(accept: &str) -> reqwest::Client {
    let mut headers = HeaderMap::new();
    headers.insert(UA, HeaderValue::from_static(USER_AGENT));
    headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("de-DE,de;q=0.9,en;q=0.5"));
    headers.insert(ACCEPT, HeaderValue::from_str(accept).unwrap_or_else(|_| HeaderValue::from_static("*/*")));
    reqwest::Client::builder()
        .default_headers(headers)
        .cookie_store(true)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("HTTP-Client")
}

/// Wörter, die bei der Namenssuche nichts über das Gerät aussagen.
const FILLER: &[&str] = &[
    "und", "mit", "für", "fur", "the", "and", "with", "von", "der", "die", "das", "inkl", "neu", "new", "ohne",
    "zoll", "inch", "schwarz", "weiss", "weiß", "silber", "grau", "black", "white", "silver", "edition",
];

/// Zerlegt einen Produktnamen in kleingeschriebene Wörter (Satzzeichen trennen).
pub fn name_tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() > 1 || t.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

/// Speichergrößen in GB („1TB“, „1 TB“, „1000GB“ und „1024GB“ sind gleich), sortiert und ohne Dubletten.
pub fn capacities(text: &str) -> Vec<u32> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(?i)(?:^|[^a-z0-9.,])(\d+(?:[.,]\d+)?)\s?(tb|gb)\b").unwrap());
    let mut out: Vec<u32> = re
        .captures_iter(text)
        .filter_map(|c| {
            let v: f64 = c[1].replace(',', ".").parse().ok()?;
            let gb = if c[2].eq_ignore_ascii_case("tb") { v * 1000.0 } else { v };
            // binäre Angaben (1024 GB, 2048 GB) auf die übliche Größe runden
            let gb = if gb >= 1000.0 && (gb / 1024.0).fract() == 0.0 { gb / 1024.0 * 1000.0 } else { gb };
            (gb >= 1.0).then_some(gb.round() as u32)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Text ohne Speichergrößen und Bauform-Angaben („M.2“, „2280“), damit sie nicht als Modellnummer zählen.
fn without_capacity_and_form(text: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(?i)\b\d+(?:[.,]\d+)?\s?(?:tb|gb)\b|\bm\.2\b|\b22(?:30|42|60|80|110)\b").unwrap());
    static JOINED: OnceLock<regex::Regex> = OnceLock::new();
    let joined = JOINED.get_or_init(|| regex::Regex::new(r"(?i)\b(\d{3,4})(pro|evo|qvo|plus)\b").unwrap());
    // „990PRO“ wie „990 PRO“
    joined.replace_all(&re.replace_all(text, " "), "$1 $2").into_owned()
}

/// Ausführungen von SSDs, die genau übereinstimmen müssen (990 PRO ≠ 990 EVO Plus).
const STORAGE_VARIANTS: &[&str] = &["pro", "evo", "plus", "qvo"];

/// Wörter, die ein anderes Produkt als das Gerät selbst kennzeichnen (Prüfbericht B5) – nur, wenn der
/// Gerätename sie nicht selbst enthält.
const EXCLUDE: &[&str] = &[
    "leerkarton", "defekt", "bastler", "bastlerware", "mieten", "miete", "mietgerät", "leihen", "leihgerät",
    "einzugsrolle", "einzugsrollen", "rollensatz", "verschleißteile", "verschleissteile", "ersatzteil", "ersatzteile",
    "papierfach",
];
/// Verbrauchsmaterial und Teile: nur ausgeschlossen, wenn der Titel sie als Zubehör „für“ das Gerät nennt
/// („Toner kompatibel für …“). „Drucker inkl. Toner“ bleibt ein Drucker.
const PARTS: &[&str] = &["toner", "trommel", "patrone", "patronen", "tinte", "tintenpatrone", "netzteil", "gehäuse", "gehaeuse"];
const FOR_WORDS: &[&str] = &["für", "fur", "fuer", "kompatibel", "compatible", "passend"];

/// Widersprechen sich Gerät und Treffer in harten Merkmalen? Zubehör/Defektes/Miete, andere oder mehrere
/// Speichergrößen, eine andere SSD-Ausführung oder mehrere Modelle in einem Titel.
pub fn facts_conflict(wanted: &str, candidate: &str) -> bool {
    let cand = name_tokens(candidate);
    let want = name_tokens(wanted);
    let has = |list: &[String], w: &str| list.iter().any(|t| t == w);
    if EXCLUDE.iter().any(|w| has(&cand, w) && !has(&want, w)) {
        return true;
    }
    if PARTS.iter().any(|w| has(&cand, w) && !has(&want, w)) && FOR_WORDS.iter().any(|w| has(&cand, w)) {
        return true;
    }
    let (wc, cc) = (capacities(wanted), capacities(candidate));
    if wc.is_empty() {
        return false;
    }
    // Speicher: genau eine, gleiche Größe; fehlt sie im Treffer, ist er nicht sicher dasselbe Gerät
    if cc.len() != 1 || !wc.contains(&cc[0]) {
        return true;
    }
    let (w_rest, c_rest) = (name_tokens(&without_capacity_and_form(wanted)), name_tokens(&without_capacity_and_form(candidate)));
    let variants = |list: &[String]| STORAGE_VARIANTS.iter().filter(|v| has(list, v)).copied().collect::<Vec<_>>();
    if variants(&w_rest) != variants(&c_rest) {
        return true;
    }
    // „980/990 PRO“: weitere, ähnliche Modellnummer neben der gesuchten
    let numbers = |list: &[String]| list.iter().filter(|t| (3..=4).contains(&t.len()) && t.chars().all(|c| c.is_ascii_digit())).cloned().collect::<Vec<_>>();
    let wanted_numbers = numbers(&w_rest);
    wanted_numbers.iter().any(|m| {
        numbers(&c_rest).iter().any(|c| c != m && c.len() == m.len() && c.as_bytes()[0] == m.as_bytes()[0] && !wanted_numbers.contains(c))
    })
}

/// Wie gut passt ein Treffer (`candidate`) zum gesuchten Gerätenamen? 0.0 – 1.0.
///
/// Modellbezeichnungen (Wörter aus Buchstaben **und** Ziffern, z. B. „WH-1000XM5“ → „1000xm5“,
/// „GQ65S95HFTXZG“) müssen **alle** im Treffer vorkommen, sonst ist es ein anderes Gerät (S93 statt
/// S94, 55 statt 65 Zoll) und das Ergebnis ist 0. Länderkürzel am Ende zählen nicht: „GQ65S95HFTXZG“
/// passt zu „GQ65S95HFT“. Reine Zahlen (65, 120, 2026) sind nur Pflicht, wenn der Name gar keine
/// Modellbezeichnung enthält (z. B. „AirPods Pro 3“), sonst zählen sie wie normale Wörter.
pub fn name_match(wanted: &str, candidate: &str) -> f64 {
    if facts_conflict(wanted, candidate) {
        return 0.0;
    }
    // Speichergrößen und Bauform sind oben geprüft und zählen nicht als Modellnummer („1TB“, „M.2“)
    let (wanted, candidate) = (&without_capacity_and_form(wanted), &without_capacity_and_form(candidate));
    let cand = name_tokens(candidate);
    let cand_joined: String = cand.concat();
    let wanted: Vec<String> = name_tokens(wanted).into_iter().filter(|t| !FILLER.contains(&t.as_str())).collect();
    if wanted.is_empty() || cand.is_empty() {
        return 0.0;
    }
    let has_digit = |t: &str| t.chars().any(|c| c.is_ascii_digit());
    let mixed = |t: &str| has_digit(t) && t.chars().any(|c| c.is_alphabetic());
    let has_mixed = wanted.iter().any(|t| mixed(t));
    let (models, words): (Vec<&String>, Vec<&String>) =
        wanted.iter().partition(|t| if has_mixed { mixed(t) } else { has_digit(t) });
    let model_found = |m: &str| {
        cand.iter().any(|c| c == m)
            // zusammengeschrieben („WH-1000XM5“ vs. „WH1000XM5“); kurze Angaben wie „3“ nur als eigenes Wort
            || (m.len() >= 4 && cand_joined.contains(m))
            // gleiche Modellnummer mit/ohne Länder- bzw. Farbkürzel („GQ65S95HFTXZG“ ≙ „GQ65S95HFT“)
            || cand.iter().any(|c| c.len() >= 8 && m.len() >= 8 && mixed(c) && (m.starts_with(c.as_str()) || c.starts_with(m)))
    };
    if !models.iter().all(|m| model_found(m)) {
        return 0.0;
    }
    // Zubehör (Hülle für …) ist nicht das Gerät selbst
    let accessory = cand.iter().any(|c| ACCESSORY.contains(&c.as_str())) && !wanted.iter().any(|w| ACCESSORY.contains(&w.as_str()));
    let penalty = if accessory { 0.5 } else { 0.0 };
    if words.is_empty() {
        return 1.0 - penalty;
    }
    let found = words
        .iter()
        .filter(|w| cand.iter().any(|c| c == **w || (w.len() >= 5 && c.starts_with(w.as_str()))) || (w.len() >= 4 && cand_joined.contains(w.as_str())))
        .count();
    let ratio = found as f64 / words.len() as f64;
    // Mit Modellnummer reicht ein Teil der Wörter (Händler formulieren Titel unterschiedlich)
    (if models.is_empty() { ratio } else { 0.5 + ratio / 2.0 }) - penalty
}

/// Suchbegriff für die Suchfelder der Shops: Modellnummern (Wörter aus Buchstaben und Ziffern) in
/// Großbuchstaben, wie die Shops sie führen („oled65g6“ → „OLED65G6“, „wh-1000xm6“ → „WH-1000XM6“);
/// überzählige Leerzeichen fallen weg. Reine Wörter und Zahlen bleiben, wie sie sind.
pub fn shop_query(term: &str) -> String {
    term.split_whitespace()
        .map(|w| {
            // Links und Pfade unverändert lassen
            if w.contains("://") || w.contains('/') {
                return w.to_string();
            }
            let letters = w.chars().any(|c| c.is_alphabetic());
            let digits = w.chars().any(|c| c.is_ascii_digit());
            if letters && digits { w.to_uppercase() } else { w.to_string() }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Andere Schreibweisen eines Suchbegriffs für Suchen, die Groß-/Kleinschreibung unterscheiden:
/// ganz klein und ganz groß (ohne Dubletten und ohne den Begriff selbst). Links bleiben außen vor.
pub fn case_variants(term: &str) -> Vec<String> {
    if term.contains("://") {
        return vec![];
    }
    let mut out: Vec<String> = vec![];
    for v in [term.to_lowercase(), term.to_uppercase()] {
        if v != term && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// Modellbezeichnungen in einem Text (Wörter aus Buchstaben und Ziffern, mind. 4 Zeichen).
pub fn model_tokens(text: &str) -> Vec<String> {
    name_tokens(text)
        .into_iter()
        .filter(|t| t.len() >= 4 && t.chars().any(|c| c.is_ascii_digit()) && t.chars().any(|c| c.is_alphabetic()))
        .collect()
}

const ACCESSORY: &[&str] = &[
    "hülle", "huelle", "case", "cover", "tasche", "schutzfolie", "panzerglas", "folie", "ladekabel", "kabel", "adapter",
    "halterung", "ersatz", "ersatzteil", "ohrpolster", "fernbedienung", "wandhalterung", "ständer", "zubehör",
];

/// Mindestwert von [`name_match`], ab dem ein Treffer als dasselbe Gerät gilt.
pub const NAME_MATCH_MIN: f64 = 0.6;

/// Bester passender Treffer: (Index, Wert) oder `None`, wenn keiner gut genug passt.
pub fn best_name_match<'a>(wanted: &str, titles: impl IntoIterator<Item = &'a str>) -> Option<(usize, f64)> {
    titles
        .into_iter()
        .enumerate()
        .map(|(i, t)| (i, name_match(wanted, t)))
        .filter(|(_, s)| *s >= NAME_MATCH_MIN)
        .fold(None, |best: Option<(usize, f64)>, cur| match best {
            Some(b) if b.1 >= cur.1 => Some(b),
            _ => Some(cur),
        })
}

/// Suchbegriffe für die Namenssuche eines Geräts: der Gerätename und – falls abweichend – der von
/// einem anderen Shop erkannte Produkttitel (ohne den Shop `exclude`). Fremde Titel zählen nur, wenn
/// deren Zuordnung über die EAN bestätigt ist – sonst würde ein falsch zugeordnetes Gerät weitergereicht.
pub fn name_terms(watch: &crate::storage::Watch, exclude: &str) -> Vec<String> {
    let mut terms: Vec<String> = vec![];
    let mut push = |t: &str| {
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.len() >= 3 && !terms.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
            terms.push(t);
        }
    };
    push(&watch.name);
    for (shop, result) in &watch.results {
        let confirmed = !watch.ean.trim().is_empty() && super::euronics::same_ean(&result.ean, &watch.ean);
        if shop != exclude && result.error.is_none() && !result.title.is_empty() && confirmed {
            push(&result.title);
        }
    }
    terms.truncate(2);
    // „Alle Varianten“: zusätzlich nach der Modellreihe suchen (findet G66LS, G68LW, G69LS …)
    if let Some(family) = super::family::search_term(&watch.family) {
        if !terms.iter().any(|t| t.eq_ignore_ascii_case(&family)) {
            terms.push(family);
        }
    }
    terms
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn shop_query_uppercases_model_numbers_only() {
        assert_eq!(shop_query("lg  oled65g6"), "lg OLED65G6");
        assert_eq!(shop_query("Sony wh-1000xm6 Kopfhörer"), "Sony WH-1000XM6 Kopfhörer");
        assert_eq!(shop_query("Apple AirPods Pro 3"), "Apple AirPods Pro 3");
        assert_eq!(shop_query("8806096686102"), "8806096686102");
        assert_eq!(shop_query("https://www.expert.de/shop/x-123.html"), "https://www.expert.de/shop/x-123.html");
        assert_eq!(case_variants("Ix 2500"), vec!["ix 2500".to_string(), "IX 2500".to_string()]);
        assert!(case_variants("https://x.de/A").is_empty());
        assert!(name_match("lg oled65g68lw", "LG OLED65G68LW evo") >= NAME_MATCH_MIN, "Abgleich ignoriert Groß-/Kleinschreibung");
    }

    #[test]
    fn matches_model_numbers_strictly() {
        assert!(name_match("Sony WH-1000XM5", "Sony WH-1000XM5 Kabellose Kopfhörer, Schwarz") >= NAME_MATCH_MIN);
        assert!(name_match("Sony WH-1000XM5", "Sony WH1000XM5 Bluetooth Kopfhörer") >= NAME_MATCH_MIN);
        assert_eq!(name_match("Sony WH-1000XM5", "Sony WH-1000XM4 Kopfhörer"), 0.0);
        assert_eq!(name_match("Samsung GQ65S94F", "Samsung GQ65S93F OLED"), 0.0);
        assert!(name_match("Apple AirPods Pro 3", "Apple AirPods Pro 3 mit USB-C") >= NAME_MATCH_MIN);
        assert!(name_match("Apple AirPods Pro", "Apple iPhone Hülle") < NAME_MATCH_MIN);
        assert_eq!(name_match("", "irgendwas"), 0.0);
        assert_eq!(name_match("Apple AirPods Pro 3", "Apple AirPods Pro 2 (2023)"), 0.0);
        assert!(name_match("Sony WH-1000XM5", "Hülle für Sony WH-1000XM5") < NAME_MATCH_MIN);
        // Echte Titel (Shop-Bericht 28.11.2026): Länderkürzel, Jahr und Größe dürfen fehlen bzw. anders stehen
        let wanted = "Samsung GQ65S95HFTXZG S95H Vision AI Smart TV (2026) OLED, 65\"";
        assert!(name_match(wanted, "Samsung GQ65S95HFT (65 Zoll)") >= NAME_MATCH_MIN);
        assert!(name_match(wanted, "Samsung GQ65S95HFT 163 cm (65\") OLED Vision AI Smart TV graphitschwarz, 4K Ultra HD") >= NAME_MATCH_MIN);
        assert!(name_match(wanted, "SAMSUNG 65 Zoll OLED 4K S95H Vision AI Smart TV (GQ65S95HFTXZG), Glare Free (2026)") >= NAME_MATCH_MIN);
        assert_eq!(name_match(wanted, "Samsung GQ-S95HFT"), 0.0); // Variantengruppe ohne Größe
        assert_eq!(name_match(wanted, "Samsung GQ55S95HFTXZG S95H"), 0.0); // 55 statt 65 Zoll
        assert_eq!(name_match(wanted, "Samsung GQ65S90H (65 Zoll)"), 0.0);
        assert_eq!(name_match(wanted, "Samsung OLED S95H 4K 65 Zoll (163 cm), UHD Fernseher"), 0.0); // ohne Modellnummer: nicht sicher
    }

    #[test]
    fn ssd_capacity_model_and_variant_must_match() {
        // Prüfbericht B3: Tabelle mit erwartetem Ergebnis
        let ssd = "Samsung 990 PRO 1TB";
        let app = "Samsung 990 PRO 1 TB mit Heatsink";
        let ok = |w: &str, c: &str| name_match(w, c) >= NAME_MATCH_MIN;
        assert!(!ok(ssd, "Samsung 980 PRO 1TB NVMe M.2 SSD"));
        assert!(!ok(ssd, "Samsung 990 EVO Plus 1TB NVMe"));
        assert!(!ok(ssd, "Samsung 970 EVO 1TB SATA SSD"));
        assert!(ok(ssd, "Samsung 990 PRO 1 TB NVMe M.2 SSD"));
        assert!(!ok(app, "Samsung 990 PRO NVMe M.2 SSD 2 TB mit Heatsink, 1 Stück"));
        assert!(ok(app, "Samsung 990 PRO Heatsink 1TB M.2 NVMe SSD MZ-V9P1T0CW"));
        assert!(ok("WD Black SN850X 2TB", "WD_BLACK SN850X 2 TB NVMe SSD"));
        assert!(ok("Kingston KC3000 1TB", "Kingston KC3000 1024GB"));
        // weitere Regeln
        assert!(ok(ssd, "Samsung 990PRO 1000GB M.2 2280"));
        assert!(!ok(ssd, "Samsung 980/990 PRO, 1TB & 4TB"), "mehrere Modelle und Größen");
        assert!(!ok(ssd, "Samsung 990 PRO NVMe SSD"), "Größe fehlt");
        assert_eq!(capacities("1TB, 1 TB, 1000GB, 1024 GB, 2,0 TB, 512GB"), vec![512, 1000, 2000]);
        // Fernseher und Kopfhörer unverändert
        assert!(ok("Sony WH-1000XM5", "Sony WH-1000XM5 Kabellose Kopfhörer, Schwarz"));
        assert!(ok("Apple AirPods Pro 3", "Apple AirPods Pro 3 mit USB-C"));
    }

    #[test]
    fn accessories_defects_and_rentals_are_not_the_device() {
        // Prüfbericht B5: alle sechs Titel werden abgelehnt
        let ok = |w: &str, c: &str| name_match(w, c) >= NAME_MATCH_MIN;
        assert!(!ok("Samsung 990 PRO 1TB", "Leerkarton OVP Samsung 990 PRO 1TB"));
        assert!(!ok("Samsung 990 PRO 1TB", "Samsung 990 PRO 1TB defekt Bastler"));
        assert!(!ok("Epson ES-590W", "Einzugsrollen Set für Epson ES-590W"));
        assert!(!ok("Epson ES-590W", "Netzteil für Epson ES-590W"));
        assert!(!ok("Brother DCP-L2530DW", "Toner kompatibel für Brother DCP-L2530DW TN-2420"));
        assert!(!ok("Fujitsu ScanSnap iX2500", "Dokumentenscanner MIETEN 1 Woche, Fujitsu ScanSnap iX2500"));
        // das Gerät selbst, auch mit Verbrauchsmaterial im Lieferumfang
        assert!(ok("Brother DCP-L2530DW", "Brother DCP-L2530DW Laserdrucker inkl. Toner"));
        assert!(ok("Epson ES-590W", "Epson WorkForce ES-590W Dokumentenscanner"));
        assert!(ok("Fujitsu ScanSnap iX2500", "Ricoh ScanSnap iX2500 weiß"));
    }

    #[test]
    fn only_ean_confirmed_titles_are_passed_on() {
        use crate::model::ShopResult;
        let mut w = crate::storage::Watch { name: "Samsung GQ65S94HAEXZG".into(), ean: "8806099106294".into(), ..Default::default() };
        w.results.insert("euronics".into(), ShopResult { title: "GQ65S93DAT 163 cm OLED".into(), ean: "4065327906011".into(), ..Default::default() });
        w.results.insert("expert".into(), ShopResult { title: "GQ65S94HAEXZG S94H Vision AI".into(), ean: "8806099106294".into(), ..Default::default() });
        assert_eq!(name_terms(&w, "amazon"), ["Samsung GQ65S94HAEXZG", "GQ65S94HAEXZG S94H Vision AI"]);
    }

    #[test]
    fn picks_best_title() {
        let titles = ["Sony WH-1000XM4", "Sony WH-1000XM5 Schwarz", "Hülle für Sony WH-1000XM5"];
        assert_eq!(best_name_match("Sony WH-1000XM5 Schwarz", titles).map(|x| x.0), Some(1));
        assert_eq!(best_name_match("Sony WH-1000XM5", ["Hülle für Sony WH-1000XM5", "Sony WH-1000XM5"]).map(|x| x.0), Some(1));
        assert!(best_name_match("Bosch Akkuschrauber", titles).is_none());
    }
}
