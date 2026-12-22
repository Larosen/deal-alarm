//! Modellreihen: alle Varianten eines Geräts mit identischem Panel und identischer Technik.
//!
//! Hersteller hängen an die Modellnummer Kürzel für Fuß/Wandhalterung, Farbe oder Land an
//! (LG OLED65G6**8LW** / G6**9LS** / G6**6LS**, Samsung GQ65S95H**FTXZG**). Ist beim Gerät eine Modellreihe
//! eingetragen (z. B. `OLED65G6`), zählt jede Variante dieser Reihe als dasselbe Gerät.
//!
//! [`suggest`] leitet die Reihe aus einer Modellnummer ab – nur für Hersteller mit bekannter Regel.
//! Andere Reihen trägt der Nutzer selbst ein; [`matches`] prüft dann schlicht, ob die Reihe in der
//! Modellnummer des Treffers steckt.

use regex::Regex;
use std::sync::OnceLock;

/// Kürzester sinnvoller Eintrag: kürzere Angaben („G6“, „S95“) würden fremde Geräte erfassen.
pub const MIN_LEN: usize = 5;

struct Rule {
    re: Regex,
    build: fn(&regex::Captures) -> String,
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            // LG OLED/QNED/NANO: OLED65G68LW → OLED65G6 (Serie + Jahrgang, danach Variante/Land)
            Rule { re: Regex::new(r"^(OLED|QNED|NANO)(\d{2})([A-Z]{1,2}\d)[A-Z0-9]*$").unwrap(), build: |c| format!("{}{}{}", &c[1], &c[2], &c[3]) },
            // LG mit Größe vorn: 65QNED86A6A → 65QNED86
            Rule { re: Regex::new(r"^(\d{2})(QNED|NANO|UT|UR)(\d{2})[A-Z0-9]*$").unwrap(), build: |c| format!("{}{}{}", &c[1], &c[2], &c[3]) },
            // Samsung: GQ65S95HFTXZG / QE65S95HAT → GQ65S95H (QE/TQ sind Länderpräfixe derselben Geräte)
            Rule { re: Regex::new(r"^(?:GQ|QE|TQ)(\d{2})([A-Z]{1,3}\d{2,3}[A-Z])[A-Z0-9]*$").unwrap(), build: |c| format!("GQ{}{}", &c[1], &c[2]) },
            // Philips: 65OLED809/12 → 65OLED809
            Rule { re: Regex::new(r"^(\d{2})(OLED|PUS|PML)(\d{3,4})$").unwrap(), build: |c| format!("{}{}{}", &c[1], &c[2], &c[3]) },
            // Sony (Präfix wird vorher abgetrennt): 65XR80 / 65A95L / 65X85L
            Rule { re: Regex::new(r"^(\d{2})(XR\d{2}|A\d{2}[A-Z]?|X\d{2}[A-Z]?|BRAVIA\d)$").unwrap(), build: |c| format!("{}{}", &c[1], &c[2]) },
            // Panasonic: TX65MZ2000E → TX65MZ2000
            Rule { re: Regex::new(r"^TX(\d{2})([A-Z]{2,3}\d{3,4})[A-Z]?$").unwrap(), build: |c| format!("TX{}{}", &c[1], &c[2]) },
        ]
    })
}

/// Modellnummern-Kandidaten eines Texts in Großbuchstaben, Sony-/Panasonic-Präfixe angehängt („K-65XR80“ → „65XR80“).
fn candidates(text: &str) -> Vec<String> {
    let upper = text.to_uppercase();
    let words: Vec<&str> = upper.split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '/' | '"' | '„' | '“' | ';')).filter(|w| !w.is_empty()).collect();
    let mut out = vec![];
    for w in words {
        let clean: String = w.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        if let Some((prefix, rest)) = clean.split_once('-') {
            // Sony K-65XR80, XR-65A95L, KD-65X85L; Panasonic TX-65MZ2000E
            if matches!(prefix, "K" | "KD" | "XR" | "FWD") {
                out.push(rest.replace('-', ""));
                continue;
            }
            if prefix == "TX" {
                out.push(format!("TX{}", rest.replace('-', "")));
                continue;
            }
        }
        out.push(clean.replace('-', ""));
    }
    out
}

/// Schlägt die Modellreihe zu einer Modellnummer bzw. einem Produkttitel vor (nur bekannte Hersteller).
pub fn suggest(text: &str) -> Option<String> {
    candidates(text).into_iter().find_map(|w| rules().iter().find_map(|r| r.re.captures(&w).map(|c| (r.build)(&c))))
}

fn norm(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

/// Schreibweisen derselben Reihe (Samsung GQ = QE = TQ). Die Reihe wird wie die Treffer normalisiert,
/// Sony-/Panasonic-Präfixe fallen also auch hier weg („K-65XR8M2“ ≙ „65XR8M2“).
fn aliases(family: &str) -> Vec<String> {
    let f = candidates(family).into_iter().next().map(|c| norm(&c)).unwrap_or_default();
    if f.len() < MIN_LEN {
        return vec![];
    }
    for p in ["gq", "qe", "tq"] {
        if let Some(rest) = f.strip_prefix(p) {
            if rest.starts_with(|c: char| c.is_ascii_digit()) {
                return ["gq", "qe", "tq"].iter().map(|q| format!("{q}{rest}")).collect();
            }
        }
    }
    vec![f]
}

/// Gehört der Treffer (Titel, Modellnummer) zur Modellreihe? Leere oder zu kurze Reihe: nein.
pub fn matches(family: &str, text: &str) -> bool {
    variant_label(family, text).is_some()
}

/// Die Modellnummer im Text, die zur Reihe gehört (z. B. „OLED65G69LS“) – für die Anzeige der Variante.
pub fn variant_label(family: &str, text: &str) -> Option<String> {
    if family.split_whitespace().count() > 1 {
        return sequence_label(family, text);
    }
    let aliases = aliases(family);
    if aliases.is_empty() {
        return None;
    }
    candidates(text).into_iter().find(|w| {
        let n = norm(w);
        aliases.iter().any(|a| n.contains(a.as_str()))
    })
}

/// Mehrteilige Reihe („990 PRO 1TB“): ihre Wörter müssen im Text als Folge stehen, Leerzeichen dürfen
/// fehlen oder hinzukommen („990PRO 1 TB“). Liefert die gefundene Wortfolge.
fn sequence_label(family: &str, text: &str) -> Option<String> {
    let wanted = norm(family);
    if wanted.len() < MIN_LEN {
        return None;
    }
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    for i in 0..words.len() {
        let mut joined = String::new();
        for (j, w) in words.iter().enumerate().skip(i) {
            joined.push_str(&norm(w));
            if joined == wanted {
                return Some(words[i..=j].join(" ").to_uppercase());
            }
            if !wanted.starts_with(&joined) {
                break;
            }
        }
    }
    None
}

/// Wie [`variant_label`], aber auch aus einer Produkt-URL („…/lg-oled65g69ls-oled-tv-….html“).
pub fn variant_in(family: &str, title: &str, url: &str) -> Option<String> {
    variant_label(family, title).or_else(|| variant_label(family, &url.replace(['-', '/', '_', '.', '?', '='], " ")))
}

/// Text für die Anzeige, wenn der Preis von einer anderen Variante als dem eingetragenen Gerät stammt:
/// „Variante OLED65G69LS“. `None`, wenn es dieselbe Modellnummer ist oder keine Variante erkennbar ist.
pub fn variant_note(family: &str, watch_name: &str, title: &str, url: &str) -> Option<String> {
    let label = variant_in(family, title, url)?;
    (!norm(watch_name).contains(&norm(&label))).then(|| format!("Variante {label}"))
}

/// Suchbegriff für die Shop-Suchen nach allen Varianten.
pub fn search_term(family: &str) -> Option<String> {
    let f = family.trim();
    (norm(f).len() >= MIN_LEN).then(|| f.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_family_for_known_brands() {
        assert_eq!(suggest("LG OLED65G68LW evo AI G6 4K Smart TV 2026").as_deref(), Some("OLED65G6"));
        assert_eq!(suggest("LG OLED65G69LS OLED TV (65 Zoll)").as_deref(), Some("OLED65G6"));
        assert_eq!(suggest("LG OLED65G66LS LG OLED evo TV G6 (Flat, 65 Zoll)").as_deref(), Some("OLED65G6"));
        assert_eq!(suggest("Lg OLED65G6").as_deref(), Some("OLED65G6"));
        assert_eq!(suggest("LG OLED77C54LA").as_deref(), Some("OLED77C5"));
        assert_eq!(suggest("LG 65QNED86A6A").as_deref(), Some("65QNED86"));
        assert_eq!(suggest("Samsung GQ65S95HFTXZG S95H Vision AI Smart TV (2026)").as_deref(), Some("GQ65S95H"));
        assert_eq!(suggest("Samsung QE65S95HAT OLED").as_deref(), Some("GQ65S95H"));
        assert_eq!(suggest("Samsung GQ65QN90DATXZG").as_deref(), Some("GQ65QN90D"));
        assert_eq!(suggest("Philips 65OLED809/12").as_deref(), Some("65OLED809"));
        assert_eq!(suggest("Sony K-65XR80 BRAVIA 8").as_deref(), Some("65XR80"));
        assert_eq!(suggest("Sony XR-65A95L").as_deref(), Some("65A95L"));
        assert_eq!(suggest("Panasonic TX-65MZ2000E").as_deref(), Some("TX65MZ2000"));
        assert_eq!(suggest("Apple AirPods Pro 3"), None);
        assert_eq!(suggest("Sony WH-1000XM6"), None);
    }

    #[test]
    fn matches_all_variants_but_not_other_series_or_sizes() {
        let lg = "OLED65G6";
        for t in ["LG OLED65G68LW evo", "LG OLED65G69LS OLED TV", "LG OLED65G66LS LG OLED evo TV G6", "[eff. ~1429,-]LG OLED65G69LS OLED TV"] {
            assert!(matches(lg, t), "{t}");
        }
        assert!(!matches(lg, "LG OLED55G68LW"), "andere Größe");
        assert!(!matches(lg, "LG OLED65C68LA"), "andere Serie");
        assert!(!matches(lg, "LG OLED65G5"), "anderer Jahrgang");
        assert_eq!(variant_label(lg, "LG OLED65G69LS OLED TV").as_deref(), Some("OLED65G69LS"));

        let samsung = "GQ65S95H";
        assert!(matches(samsung, "Samsung GQ65S95HFTXZG"));
        assert!(matches(samsung, "Samsung QE65S95HATXXU OLED"));
        assert!(matches(samsung, "SAMSUNG 65 Zoll OLED 4K S95H Vision AI Smart TV (GQ65S95HFTXZG)"));
        assert!(!matches(samsung, "Samsung GQ65S94HAEXZG"), "S94H ist eine andere Reihe");
        assert!(!matches(samsung, "Samsung GQ55S95HFTXZG"));

        assert!(matches("65XR80", "Sony K-65XR80 BRAVIA 8 II"));
        // Prüfbericht B4: Sony-Präfix in der Reihe, mehrteilige Reihen
        assert!(matches("K-65XR8M2", "Sony K-65XR8M25B BRAVIA 8 II"));
        assert!(matches("65XR8M2", "Sony K-65XR8M25B BRAVIA 8 II"));
        assert!(matches("990 PRO 1TB", "Samsung 990 PRO 1TB NVMe M.2 SSD"));
        assert!(matches("990 PRO 1TB", "Samsung 990PRO 1 TB Heatsink"));
        assert!(!matches("990 PRO 1TB", "Samsung 990 PRO 2TB"));
        assert!(!matches("990 PRO 1TB", "Samsung 1990 PRO 1TB"));
        assert!(!matches("980 PRO 1TB", "Samsung 990 PRO 1 TB mit Heatsink"));
        assert!(matches("65OLED809", "Philips 65OLED809/12 Ambilight"));
        assert!(!matches("", "LG OLED65G68LW"));
        assert!(!matches("G6", "LG OLED65G68LW"), "zu kurz");
        assert_eq!(variant_in(lg, "", "https://www.expert.de/shop/lg-oled65g69ls-oled-tv-11128656509.html").as_deref(), Some("OLED65G69LS"));
        assert_eq!(variant_note(lg, "LG OLED65G68LW evo", "LG OLED65G69LS", "").as_deref(), Some("Variante OLED65G69LS"));
        assert_eq!(variant_note(lg, "LG OLED65G68LW evo", "LG OLED65G68LW", ""), None);
    }
}
