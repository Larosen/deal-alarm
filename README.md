# 🔔 Deal-Alarm – expert, Euronics, Amazon, MediaMarkt, Saturn & idealo

Überwacht Geräte zyklisch (standardmäßig etwa alle 2 Stunden) bei **expert**, **Euronics/media@home**,
**Amazon** (inkl. **Amazon Warehouse**), **MediaMarkt**, **Saturn** und im Preisvergleich **idealo** und schickt per Push, E-Mail, Telegram, [ntfy](https://ntfy.sh) und anderen Wegen einen **Dealalarm**, sobald ein Gerät zum vorher festgelegten
Wunschpreis (oder günstiger) zu haben ist. Bedient wird alles über eine Weboberfläche. Das Programm ist in Rust geschrieben und ein einzelnes,
kleines Binary (die Weboberfläche und die Händlerlisten sind eingebettet).

Die expert-Abfrage basiert auf dem
[expert-checker reborn](https://github.com/DJGorex/expert-checker) (Credits: MyDealz @Barney & @Gorex)
und durchsucht auf Wunsch alle expert-Filialen inkl. Direktabzug/Aktionspreis und Versandkosten.

## Funktionen

- **Schnäppchenliste:** Geräte als Karten, gruppiert nach Dringlichkeit: „Jetzt zuschlagen“ (Wunschpreis erreicht),
  „Knapp dran“ (höchstens 5 % darüber), „Noch zu teuer“, „Noch ohne Preis“, „Pausiert“. Jede Karte zeigt den besten
  Preis mit Shop und Händler, den Abstand zum Wunschpreis als Leiste, das 3-Monats-Tief (idealo) und einen Link zum
  Angebot. Shop-Probleme stehen nur als Zahl auf der Karte; beim Aufklappen kommen Preisskala, alle Shops (günstigster
  zuerst) und die Aktionen.
- **Gerätedialog:** oben Artikel, Name, EAN und Wunschpreis; darunter jeder Shop als eine Zeile mit Haken und
  Kurzstatus (sucht über EAN, Name oder eigenen Link, geänderte Optionen, zuletzt gefundener Preis). Aufklappen
  zeigt Link und Optionen des Shops.
- **Alle Varianten einer Modellreihe:** Im Gerätedialog „Alle Varianten derselben Modellreihe“ anhaken. Dann zählt
  jede Variante mit identischem Panel und identischer Technik, z. B. LG `OLED65G6` für OLED65G66LS, G68LW und G69LS
  (Fuß/Wandmontage, Farbe, Land) oder Samsung `GQ65S95H` für GQ65S95HFTXZG und QE65S95HAT. Die Reihe wird für LG,
  Samsung, Philips, Sony und Panasonic vorgeschlagen, sonst selbst eintragen (mit Größe). Andere Größen und Serien
  (S94H ≠ S95H) zählen nicht. Führt ein Shop die eigene EAN nicht, zählt die gefundene Variante ohne Rückfrage. expert
  prüft in jeder Filiale alle Varianten, mydealz erkennt Deals zu jeder Variante. Tabelle und Alarm nennen die
  Variante, von der der Preis stammt („Variante OLED65G69LS“).
- **Versandkosten:** Bei expert, Amazon und idealo zählt der Gesamtpreis inklusive Versand. Mit **Abholung im
  Umkreis** (Einstellungen, zusammen mit der PLZ) zählen Filialen in diesem Umkreis, die das Gerät vorrätig haben,
  ohne Versand; in der Filialtabelle stehen sie mit „Abholung, ohne Versand“. Euronics, MediaMarkt und Saturn nennen
  keine Versandkosten, dort zählt der Artikelpreis.
- **Wunschpreis per Preisschiene:** Rabatt auf den aktuell besten Preis, mit Zonen, wie realistisch der Preis ist
  (aus dem idealo-Tiefstpreis oder per Faustregel), und Schnellwahl −5/−10/−15/−20 % bzw. Tiefstpreis
- **Alle Filialpreise:** sortierbar nach Preis, Entfernung oder Prüfzeit, mit Umkreis-Filter (25 bis 200 km) und
  Suche nach Filiale oder Ort. Die günstigste aktuelle Filiale ist markiert, darüber steht die günstigste im Umkreis
  von 50 km mit dem Aufpreis zur günstigsten insgesamt. Entfernungen gibt es, wenn eine PLZ eingetragen ist.

- **Ein Artikel, alle Shops:** Suchbegriff, EAN oder eine Produkt-URL von expert, Euronics, media@home oder Amazon
  eingeben – der Deal-Alarm ordnet den Artikel über die EAN automatisch den Shops zu und prüft sie zusammen
- Watchlist mit Wunschpreis pro Gerät, pausierbar, „Jetzt prüfen“ pro Gerät oder für alle
- **expert**: Produkt-URL, Webcode oder Suchbegriff (mit Suchauswahl in der Oberfläche)
  - **jede Filiale wird einzeln abgefragt** – jede Niederlassung hat ihre eigenen Preise
  - führt expert denselben Artikel unter mehreren Artikelnummern (Webcodes), werden alle geprüft –
    deren Preise unterscheiden sich teils deutlich
  - Vergleichstabelle „Alle Filialpreise“ mit Preis, Versand, Gesamtpreis, Bestand und Prüfzeitpunkt
  - optional Ausstellungsstücke und nur lokal verfügbare Angebote im Umkreis deiner PLZ
- **Euronics & media@home**: Onlineshop und **jeder Markt einzeln**
  - Produkt-URL (Onlineshop oder ein Markt) oder automatische Suche; ob es das richtige Gerät ist, entscheidet die
    Hersteller-EAN auf der Produktseite (die Zahl am Ende der Euronics-URL ist die Euronics-Artikelnummer)
  - Gesucht wird über die Live-Suche des Suchfelds (`/ajax_search`); die normale Suchseite liegt hinter einer
    Bot-Sperre (AWS WAF). Ist auch die Live-Suche gesperrt, den Euronics-Link beim Gerät eintragen
  - **Händlerverzeichnis mit allen 361 Shops** (300 euronics.de, 61 media@home) aus der Euronics-Händlersuche,
    wöchentlich aktualisiert; optional nur Märkte im Umkreis deiner PLZ
  - eigene Märkte zusätzlich eintragbar, z. B. `https://www.euronics.de/hamburg-buddenhagen`
  - eigenes Rate-Limit pro Domain (euronics.de und mediaathome.de)
- **Namenssuche als Fallback:** Findet ein Shop die EAN nicht (bei Amazon häufig), sucht der Deal-Alarm nach dem
  Gerätenamen bzw. dem Produkttitel aus einem anderen Shop. Übernommen wird nur ein Treffer, dessen **Modellnummer**
  übereinstimmt (z. B. `WH-1000XM6`, nicht `WH-1000XM4`; Zubehör wie Hüllen wird aussortiert). Ein Gerät kann auch ganz
  ohne EAN nur über den Namen beobachtet werden („per Namenssuche in allen Shops beobachten“ in der Suche).
- **idealo** (Preisvergleich): günstigstes Angebot über alle Händler (Gesamtpreis inkl. Versand), Tabelle „Alle
  Angebote“ mit allen Händlern, Tiefstpreis der letzten 3 Monate aus dem Preisverlauf; idealo-URL oder automatisch
  über EAN/Gerätename. Zwischen zwei Geräten liegt ein einstellbarer Abstand (Standard 30 Minuten, also bis zu
  48 Geräte am Tag). Lehnt idealo ab (HTTP 403), pausiert der Deal-Alarm idealo für 3 Stunden, statt die Sperre
  mit weiteren Anfragen zu verlängern; lehnt idealo direkt danach wieder ab, verdoppelt sich die Pause (bis zu
  24 Stunden). Die Pause ist im Datenordner gemerkt (`idealo-pause.json`) und gilt auch nach einem Neustart oder
  Update. Status, Größe und Titel der Antwort stehen im Protokoll. Lehnt idealo dauerhaft ab, idealo unter Einstellungen → **Quellen** ganz
  ausschalten (gilt für alle Geräte; die Angaben am Gerät bleiben erhalten). Jede andere Quelle lässt sich dort genauso
  abschalten. Eine Prüfung braucht ein bis drei Anfragen
  (Suche, Angebotsseite).
- **MediaMarkt** und **Saturn**: Onlinepreis, Produkt-URL oder automatisch über EAN/Gerätename (EAN wird auf der
  Produktseite geprüft). Preise je Markt bietet nur eine Schnittstelle, die ohne Anmeldung gesperrt ist.
- **mydealz**: Stichwortsuche nach dem Gerät (Marke + Serie, z. B. „Samsung S95H“, oder eigener Suchbegriff). Es zählen
  nur aktuelle, nicht abgelaufene Deals, deren Titel zum Gerät passt (Modell-/Serienbezeichnung, keine andere
  Bildschirmgröße). Auslands-Deals, Mehrfachpackungen und Sammeldeals zählen nicht, Deals mit Bedingungen (Cashback,
  Finanzierung, Gutschein) nur auf Wunsch. Optional mit Mindest-Temperatur. Tabelle „Alle Deals“.
  Hinweis: mydealz schließt die Suchseite (`/search`) in seiner robots.txt für automatische Abrufe aus. Der
  Deal-Alarm sucht deshalb höchstens einmal pro Stunde und Gerät; wer das nicht möchte, schaltet mydealz pro Gerät ab.
- **eBay**: Festpreis-Angebote über die offizielle Browse API, sobald ein eigener API-Schlüssel eingetragen ist
  (siehe [eBay einrichten](#ebay-einrichten)). Gesucht wird über EAN und Gerätenamen oder einen eigenen Suchbegriff.
- Bei bestehenden Geräten werden idealo, MediaMarkt, Saturn und mydealz beim ersten Start einmalig eingeschaltet. eBay wird nie
  automatisch eingeschaltet: nach der Einrichtung „Bei allen Geräten einschalten“ oder pro Gerät anhaken; neue Geräte
  haben eBay vorausgewählt.
- **Amazon** (amazon.de): ASIN, Produkt-URL oder Suche über die EAN, sonst über den Namen
  - **Amazon Warehouse** (Gebrauchtware) mit Mindestzustand (*Wie neu*, *Sehr gut*, *Gut*, *Akzeptabel*)
  - Neuware von Amazon, optional auch von Drittanbietern
  - Tabelle „Alle Angebote“ mit dem günstigsten Angebot je Zustand und Verkäufer
  - nur **eine** Anfrage pro Prüfung, bewusst niedriges Tempo (Amazon blockt schnell, siehe Hinweise)
- Zeitplan mit einstellbarem Intervall (Standard 120 Min.) und Zufallsabweichung (Standard ± 10 Min.)
- Benachrichtigung per Web-Push, E-Mail (SMTP), Telegram, Gotify, Discord, Matrix, ntfy, Home Assistant oder eigenem Webhook,
  beliebig kombinierbar; Testnachricht-Button zeigt das Ergebnis je Weg
- Kein Benachrichtigungs-Spam: Pro Gerät und Shop gibt es einen Alarm, wenn der Wunschpreis erreicht wird.
  Ein weiterer kommt erst, wenn der Preis nochmals fällt oder zwischenzeitlich wieder über dem Wunschpreis lag.
- **Ein Link, alle Shops:** Beim Anlegen sucht der Deal-Alarm das Gerät gleichzeitig in allen Shops und zeigt, was er
  gefunden hat – ✔ bei gleicher EAN bzw. passender Modellnummer (wird fest zugeordnet), ⚠ bei einem ähnlichen Gerät
  (Händler-Variante, z. B. Samsung S93 statt S94), das man mit einem Klick übernehmen kann.
- **Händler-Varianten nur nach Bestätigung:** Gehört eine eingetragene Produkt-URL zu einer anderen EAN als das Gerät
  (z. B. Samsung S93 statt S94), gibt es dort keinen Preis, keinen DEAL und keinen Alarm, bis man sie beim aufgeklappten Gerät mit
  „Als …-Produkt übernehmen“ bestätigt. Automatisch gefundene Zuordnungen werden nicht als Produkt-URL gespeichert,
  sondern bei jeder Prüfung neu gesucht und über die EAN abgesichert.
- **Neu suchen nach einer Woche:** Per Suche gefundene Zuordnungen werden wöchentlich erneuert, damit neue Angebote
  gefunden werden. Eingetragene Produkt-URLs bleiben fest.
- **Störungsmeldung:** Schlagen bei einem Shop 3 Prüfungen in Folge fehl (Seite nicht lesbar – meist ein geänderter
  Seitenaufbau), kommt einmalig eine ntfy-Nachricht. Drosselungen und „nicht gefunden“ zählen nicht.
- **Programmstand** in der Kopfzeile (Version und Git-Commit) und unter `/api/version`
- Schreibende Anfragen von fremden Websites werden abgewiesen (Schutz vor CSRF)
- Optionaler Passwortschutz (HTTP Basic Auth) über `UI_PASSWORD`, mit Sperre nach wiederholten Fehlversuchen
  (10 innerhalb von 15 Minuten sperren die IP für 15 Minuten; bei IPv6 das ganze /64-Netz des Anschlusses, weil dort
  jede Anfrage von einer neuen Adresse kommen kann)
- **Protokoll und Fortschritt:** Jeder Shop hat eine eigene Warteschlange – expert wartet nicht auf den
  langsamen Euronics-Scan, neue Geräte werden sofort geprüft. Preistabelle und Statusleiste zeigen den Fortschritt
  live („120/361 Filialen, bisher günstigster …“), das Protokoll (Button oben) zeigt, was gerade passiert,
  inklusive Drosselungen, Fehlern und ntfy-Versand. Dieselben Zeilen stehen im Docker-Log.

## Filial-Scanner und Rate-Limit

Jede Filiale wird einzeln abgefragt. Damit auch strenge Rate-Limits nicht zum Problem werden:

- **Adaptives Tempo pro Shop:** Anfragen werden gleichmäßig verteilt (einstellbar in Anfragen/Minute).
  Bei Drosselung (HTTP 429/503, bei Euronics auch WAF-403) halbiert sich das Tempo, `Retry-After`
  wird beachtet und es gibt eine wachsende Pause. Nach 25 erfolgreichen Anfragen steigt das Tempo wieder.
- **Gedächtnis pro Filiale:** Der letzte Preis jeder Filiale wird gespeichert. Bricht ein Scan wegen
  Drosselung ab, geht nichts verloren – der nächste Zyklus macht weiter.
- **Rotierendes Budget:** Optional nur *N* Filialen pro Zyklus. Bis zur Hälfte des Budgets geht an die
  bisher günstigsten Filialen (damit ein Deal auf aktuellen Daten beruht), der Rest rotiert durch
  ungeprüfte und am längsten nicht geprüfte Filialen. So sind über mehrere Zyklen alle Filialen abgedeckt.
- **Filialen ohne das Produkt** werden erst nach einer einstellbaren Zeit (Standard 12 Stunden) wieder abgefragt –
  bei Euronics führt gut die Hälfte der Märkte ein Gerät gar nicht. 0 = alle Filialen in jedem Lauf.
- **Schnellprüfung (Standard 12 Stunden):** Die meisten Filialen haben denselben Preis. Jeder Lauf fragt deshalb nur
  die 15 günstigsten Filialen (und alle bis 3 % darüber), nie geprüfte Filialen und den Onlineshop ab. Die übrigen
  behalten ihren letzten Preis und kommen erst wieder dran, wenn er älter als die eingestellte Zeit ist. Das spart den
  Großteil der Anfragen – dadurch lässt sich ohne Drosselung viel öfter prüfen (z. B. Intervall 120 Minuten). Im
  Detailtext steht „Schnellprüfung: X neu abgefragt, Y Preise übernommen“. 0 = jedes Mal alle Filialen.
- **Nahe am Wunschpreis öfter:** Geräte, deren bester Preis höchstens 10 % über dem Wunschpreis liegt (oder darunter),
  werden zusätzlich alle 60 Minuten geprüft (beides einstellbar, 0 = aus). Bei jeder Prüfung kommen die Geräte zuerst
  dran, die dem Wunschpreis am nächsten sind.
- **Gültigkeit:** Filialpreise, die älter als die eingestellte Zeit sind (Standard 24 h), zählen nicht
  mehr für den Dealalarm und werden in der Tabelle als „veraltet“ markiert.

Bei expert dauert ein voller Scan aller ~350 Filialen mit Standardeinstellungen etwa eine Minute pro
Artikelnummer (z. B. ~5 Minuten für einen Artikel, den expert unter 4 Webcodes führt).

## Start mit Docker (empfohlen)

```bash
git clone https://github.com/Larosen/deal-alarm.git
cd deal-alarm
docker compose up -d --build
```

Danach <http://localhost:8080> öffnen, unter **Einstellungen** das ntfy-Topic eintragen,
„Testnachricht senden“ klicken und Geräte hinzufügen. Die Daten liegen in `./data/state.json`.

## Start auf Unraid

Das Image wird bei jedem Push auf `main` von GitHub Actions gebaut und als
`ghcr.io/larosen/deal-alarm:latest` veröffentlicht. Da das Repository privat ist, muss Unraid
einmal bei der GitHub Container Registry angemeldet sein (Terminal, Token mit `read:packages`):

```bash
docker login ghcr.io -u <github-benutzer>
```

Template einrichten:

1. Unraid-Terminal öffnen und den Inhalt von [`unraid/deal-alarm.xml`](unraid/deal-alarm.xml) speichern als
   `/boot/config/plugins/dockerMan/templates-user/my-deal-alarm.xml`.
2. **Docker → Add Container → Template:** „deal-alarm“ auswählen.
3. Port (Standard 8080), Datenpfad (Standard `/mnt/user/appdata/deal-alarm`) und optional ein Passwort
   prüfen, dann **Apply**.
4. Über **WebUI** öffnen und unter **Einstellungen** ntfy-Topic und PLZ eintragen.

Updates: In der Docker-Übersicht „Check for Updates“ – Unraid zieht dann das neue `latest`-Image.

## Start ohne Docker

Mit [Rust](https://rustup.rs) (aktuelle stabile Version):

```bash
cargo run --release
```

| Umgebungsvariable | Standard | Bedeutung |
|---|---|---|
| `PORT` | `8080` | Port der Weboberfläche |
| `HOST` | `0.0.0.0` | Bind-Adresse |
| `DATA_DIR` | `./data` | Ablage für Einstellungen, Watchlist und Ergebnisse |
| `UI_PASSWORD` | – | Aktiviert Basic Auth (Benutzer `UI_USER`, Standard `admin`) |
| `TRUSTED_PROXIES` | – | Reverse-Proxys, deren `X-Forwarded-For` ausgewertet wird: IPs, Netze (CIDR) oder `private` |
| `LOG_LEVEL` | `INFO` | Log-Level (`DEBUG`, `INFO`, `WARNING`, `ERROR`) |
| `DEBUG_CAPTURE` | – | `1` = Diagnosemodus: speichert die Antworten der Shops unter `DATA_DIR/debug/<shop>/` (je Shop die neuesten 200) |

## Hinter einem Reverse-Proxy (z. B. Pangolin)

Für den Zugriff von unterwegs kann der Deal-Alarm hinter einem Reverse-Proxy wie Pangolin, Traefik oder
Nginx Proxy Manager laufen. Damit Protokoll und Anmeldesperre die echte IP des Besuchers sehen statt
der des Proxys, wertet der Deal-Alarm `X-Forwarded-For` (bzw. `Forwarded`/`X-Real-IP`) aus, aber nur
für Verbindungen von Proxys aus `TRUSTED_PROXIES`. Andernfalls könnte jeder per Header eine beliebige
IP vortäuschen.

1. `TRUSTED_PROXIES` setzen: die IP, von der der Proxy den Deal-Alarm erreicht. Bei Pangolin ist das der
   Rechner bzw. Container, auf dem Newt läuft. Mehrere Einträge kommagetrennt, Netze als CIDR
   (`172.18.0.0/16`). `private` steht für alle privaten Netze und passt, wenn der Proxy im Heim- oder
   Docker-Netz sitzt.
2. Über den Proxy die Weboberfläche öffnen → **Einstellungen → Zugriff**. Dort steht, welche IP der
   Deal-Alarm sieht. Kommt die Anfrage über einen Proxy, der noch nicht eingetragen ist, nennt der
   Hinweis dessen Adresse.

Wer den Deal-Alarm aus dem Internet erreichbar macht, sollte `UI_PASSWORD` setzen oder die
Authentifizierung von Pangolin nutzen.

## Als App aufs iPhone

In Safari die Deal-Alarm-Adresse öffnen, dann **Teilen → „Zum Home-Bildschirm“**. Der Deal-Alarm läuft dann im
Vollbild mit eigenem Icon, die Bedienleiste liegt unten in Daumenreichweite, und Dialoge öffnen sich als ganze Seite.
Beim Zurückwechseln in die App lädt sie sofort neu.

Läuft der Deal-Alarm über **HTTPS** (z. B. hinter Pangolin oder einem anderen Reverse-Proxy), merkt sich die App
außerdem den letzten Stand: Ist der Server unterwegs nicht erreichbar, zeigt sie die zuletzt geladenen Preise mit dem
Hinweis „Offline“. Über eine reine Heimnetz-Adresse (`http://192.168.…`) erlauben Browser das nicht.

## eBay einrichten

eBay wird ausschließlich über die offizielle **Browse API** abgefragt (Marktplatz EBAY_DE) – nur Festpreis-Angebote,
kein Bieten, kein Kaufen, kein Auslesen der Suchseiten.

1. Im [eBay Developers Program](https://developer.ebay.com/) einen **Produktions**-Schlüsselsatz anlegen (nicht Sandbox).
   Für Produktionsschlüssel verlangt eBay, dass die Benachrichtigung über Kontolöschungen eingerichtet ist oder man
   sich davon befreien lässt (der Deal-Alarm speichert keine eBay-Nutzerdaten).
2. Einstellungen → **Quellen → eBay einrichten**: App-ID (Client ID) und Cert-ID (Client Secret) eintragen.
   Die Cert-ID wird danach nur noch als „••••“ angezeigt.
3. **Verbindung testen** meldet sich an und macht eine Testsuche. Meldet eBay „nicht freigegeben“ (HTTP 403),
   fehlt die Freigabe des Schlüssels für die Buy APIs im Developer-Konto.
4. **Bei allen Geräten einschalten** – oder eBay im Gerätedialog einzeln anhaken.

Pro Gerät lassen sich Mindestzustand, private Verkäufer, Mindestbewertung, Artikelstandort Deutschland,
Preisuntergrenze (Anteil vom Wunschpreis, hält Zubehör fern) und eigene Ausschlusswörter einstellen. Gezählt wird
der Preis mit Versand; Angebote ohne Versandangabe werden gezeigt, lösen aber keinen Alarm aus. Jedes Angebot ist ein
Einzelstück: Ein anderes Angebot zum gleichen Preis meldet sich erneut, dasselbe Angebot nur einmal.

Wegen der eBay-Lizenzbedingungen hält der Deal-Alarm eBay-Angebote nur im Arbeitsspeicher, blendet sie nach 6 Stunden
ohne neue Abfrage aus und schreibt sie weder in `state.json` noch in den Verlauf oder die Sicherung. Sie zählen nicht
für Bestpreis und Wunschpreis-Regler und stehen auf der Karte in einer eigenen Zeile. Verkäufernamen werden nie
angezeigt, nur „gewerblich/privat“ und die Bewertung. eBay hat einen eigenen Takt (Standard 30 Minuten) und wartet
nicht auf langsame Filial-Scans. Ohne Schlüssel stellt der Deal-Alarm keine einzige Anfrage an eBay.

## Sicherung

Einstellungen → **System → Sicherung herunterladen** speichert alle Geräte (mit Filialpreisen und Verlauf) und die
Einstellungen als JSON-Datei. **Sicherung einspielen** stellt diesen Stand wieder her und ersetzt dabei alle aktuellen
Geräte und Einstellungen (mit Rückfrage). Die Datei enthält auch die Zugangsdaten aller Benachrichtigungswege.

## Benachrichtigungen einrichten

Der Alarm geht an jeden eingerichteten Weg. Er gilt als zugestellt, sobald einer angenommen hat. Mit zwei Wegen
kommt der Alarm auch dann an, wenn einer gestört ist (z. B. Push und E-Mail). Ein Weg ist aus, solange seine
Felder leer sind. **Testnachricht senden** probiert alle eingerichteten Wege und zeigt je Weg, ob es geklappt hat.

| Weg | Was man braucht | kostenlos |
|---|---|---|
| Push direkt aufs Handy | nur HTTPS-Adresse der Oberfläche | ja |
| E-Mail | SMTP-Zugang (z. B. Gmail, GMX, web.de, Posteo) | ja |
| Telegram | Bot-Token und Chat-ID | ja |
| Gotify | eigener Gotify-Server und App-Token | ja (selbst gehostet) |
| Discord | Webhook-Adresse eines Kanals | ja |
| Matrix | Homeserver, Raum-ID und Zugriffstoken | ja |
| ntfy | Topic, optional eigener Server | ja |
| Home Assistant | Companion-App und Token oder Webhook | ja |
| Eigener Webhook | beliebige URL (n8n, Node-RED, IFTTT, Zapier …) | je nach Dienst |

Passwörter und Tokens werden in der Oberfläche nur als `••••` angezeigt und nicht zurück an den Browser geschickt.

### Push direkt aufs Handy (ohne ntfy und Home Assistant)

Der Deal-Alarm kann Alarme selbst als Mitteilung an die App auf dem Home-Bildschirm schicken (iPhone ab iOS 16.4,
Android, Desktop-Browser). Voraussetzung ist, dass die Oberfläche über **HTTPS** erreichbar ist (z. B. hinter
Pangolin oder einem anderen Reverse-Proxy); über eine Heimnetz-Adresse (`http://…`) erlauben Browser kein Push.

1. Auf dem iPhone die HTTPS-Adresse in Safari öffnen, **Teilen → „Zum Home-Bildschirm“**, die App starten.
2. Einstellungen → Benachrichtigungen → **„Push auf diesem Gerät aktivieren“** und Mitteilungen erlauben.
3. „Testnachricht senden“.

Der Deal-Alarm erzeugt dafür einmalig einen eigenen Schlüssel (`push-key.txt` im Datenordner). Ein Tipp auf die
Mitteilung öffnet das Angebot. Abgelaufene Anmeldungen (App gelöscht, Mitteilungen aus) werden automatisch entfernt.

### ntfy

1. ntfy-App (Android/iOS) installieren oder <https://ntfy.sh/app> öffnen.
2. Ein schwer zu erratendes Topic abonnieren, z. B. `dealalarm-7f3k2q`.
3. Dasselbe Topic in den Einstellungen eintragen. Für einen eigenen Server mit Zugriffsschutz
   Server-URL und Access-Token angeben.

Der Dealalarm nennt Gerät, Preis und Shop, die Ersparnis zum Wunschpreis in Euro und Prozent, Filiale bzw.
Verkäufer und den nächstbesten Preis bei den anderen Shops. Ein Tipp auf die Nachricht öffnet das Angebot.

Ist in den Einstellungen die **Adresse dieser Oberfläche** eingetragen (z. B. `https://deals.example.org`),
bekommt jeder Alarm zusätzlich den Knopf „Deal-Alarm öffnen“. Er öffnet die Preistabelle mit dem Gerät
aufgeklappt (`…/#geraet=<id>`). Zugangsdaten stehen nie in der Nachricht.

### Home Assistant

Läuft Home Assistant im selben Netz (oder auf demselben Server), schickt der Deal-Alarm die Nachricht direkt an die
Companion-App. Das geht ohne ntfy und ohne Firebase; auf dem iPhone über Apples Push-Dienst.

1. In Home Assistant: Profil → Sicherheit → **Langzeit-Zugriffstoken** erstellen.
2. Den Namen des Benachrichtigungsdienstes nachsehen: Entwicklerwerkzeuge → Aktionen → `notify.mobile_app_…`.
3. In den Einstellungen des Deal-Alarms eintragen: **Adresse** (z. B. `http://192.168.1.10:8123`), **Dienst** und
   **Token**, dann „Testnachricht senden“.

Laufen beide als Docker-Container auf demselben Server, die **IP-Adresse des Servers** eintragen, nicht
`localhost`: `localhost` zeigt im Container auf den Container selbst.

Die Nachricht enthält einen Link zum Angebot (Antippen) und die Knöpfe „Zum Angebot“ sowie, falls eingetragen,
„Deal-Alarm öffnen“. Ab Priorität 4 wird sie auf iOS als „zeitkritisch“ zugestellt.

**Alternativ per Webhook:** Statt Dienst und Token eine Webhook-ID eintragen. Der Deal-Alarm schickt `title`,
`message`, `url` und `app_url` an `/api/webhook/<ID>`; eine Automation mit Webhook-Auslöser kann damit beliebig
weitermachen (z. B. Sprachausgabe, Licht), die Werte stehen in `trigger.json`.

### E-Mail

SMTP-Server, Port, Verschlüsselung, Benutzername, Passwort und Empfänger eintragen (mehrere Empfänger mit Komma).
Absender leer lassen, dann wird der Benutzername genommen.

| Anbieter | Server | Port | Verschlüsselung |
|---|---|---|---|
| Gmail | `smtp.gmail.com` | 587 | STARTTLS |
| GMX | `mail.gmx.net` | 587 | STARTTLS |
| web.de | `smtp.web.de` | 587 | STARTTLS |
| Posteo | `posteo.de` | 465 | TLS |

Bei Gmail ein **App-Passwort** anlegen (Google-Konto → Sicherheit → App-Passwörter, braucht Bestätigung in zwei
Schritten). Bei GMX und web.de vorher in den Einstellungen „POP3/IMAP und SMTP“ freischalten.

### Telegram

1. In Telegram `@BotFather` öffnen, `/newbot` schicken, Namen vergeben und den **Token** kopieren.
2. Dem neuen Bot einmal eine Nachricht schreiben (sonst darf er nicht antworten).
3. Die eigene **Chat-ID** zeigt z. B. `@userinfobot`. Für eine Gruppe den Bot hinzufügen; Gruppen-IDs beginnen mit `-`.

Die Nachricht hat Knöpfe „Zum Angebot“ und „Deal-Alarm öffnen“.

### Gotify

Selbst gehosteter Push-Dienst mit Android-App. Im Gotify-Webinterface unter **Apps** eine App anlegen und deren
Token zusammen mit der Server-Adresse eintragen. Die Priorität richtet sich nach der ntfy-Priorität (× 2).

### Discord

Kanal-Einstellungen → **Integrationen → Webhooks → Neuer Webhook** → **Webhook-URL kopieren**. Die Adresse muss mit
`https://` beginnen.

### Matrix

Homeserver (z. B. `https://matrix.org`), **Raum-ID** (Element: Raumeinstellungen → Erweitert, Form `!abc:server`)
und ein **Zugriffstoken** eintragen. Am besten ein eigenes Konto für den Bot anlegen, es in den Raum einladen und
dessen Token nehmen (Element: Einstellungen → Hilfe & Info → Zugriffstoken).

### Eigener Webhook

Der Deal-Alarm schickt per `POST` dieses JSON an die Adresse:

```json
{"title": "…", "message": "…", "url": "https://shop/angebot", "app_url": "https://deals.example.org",
 "tags": ["moneybag"], "text": "Titel, Nachricht und Link in einem Text"}
```

`text` passt direkt für Slack- und Mattermost-Webhooks und andere Dienste, die nur ein Textfeld erwarten.

## Hinweise

- **Euronics** sperrt Anfragen aus Rechenzentren (Cloud-Server, VPS) häufig mit HTTP 403. Der Deal-Alarm
  sollte deshalb zuhause laufen (z. B. Raspberry Pi, NAS, Heimserver). Ist Euronics nicht erreichbar,
  wird das am Gerät angezeigt, ohne dass die expert-Prüfung darunter leidet.
- Der Euronics-Preis wird aus den strukturierten Produktdaten der Seite (schema.org/JSON-LD bzw.
  Meta-Tags) gelesen. Liefert die EAN-Suche kein eindeutiges Produkt, bitte die direkte Produkt-URL eintragen.
- **Euronics-Märkte:** Jeder Markt hat einen eigenen Shop. Die URL eines Produkts im Markt ist
  `<markt-url>/<produktpfad>`, der Produktpfad ist überall gleich und endet mit der EAN. Führt ein Markt das
  Produkt nicht (404 oder Weiterleitung aus dem Markt heraus), gilt es dort als nicht verfügbar.
  Händler mit mehreren Filialen (z. B. Buddenhagen) haben meist einen gemeinsamen Shop – ein Eintrag genügt.
- Bei Euronics werden keine Versandkosten ausgelesen; verglichen wird der Artikelpreis.
- **Händlerverzeichnis:** Die Euronics-Händlersuche lädt ihre Märkte über den Kartendienst Woosmap. Diese
  Daten sammelt das offene Projekt [All The Places](https://www.alltheplaces.xyz) (Spider `euronics_de`,
  Lizenz CC0). Der Deal-Alarm lädt sie wöchentlich von dort; ist das nicht möglich, wird die mitgelieferte
  Momentaufnahme `dealalarm/shops/euronics_markets.json` verwendet.
- **Dauer:** Bei 6 Anfragen/Minute dauert ein vollständiger Durchlauf durch alle ~300 euronics.de-Shops
  ca. 50 Minuten pro Gerät (media@home läuft parallel). Für mehrere Geräte den Umkreis begrenzen oder
  „Märkte pro Zyklus“ setzen – dann rotiert der Scan über mehrere Zyklen durch alle Märkte.
- Die Euronics-Suche über die EAN (wenn keine Euronics-URL hinterlegt ist) nutzt `euronics.de/search?sSearch=<EAN>`.
  Findet sie nichts, bitte einmal die Euronics-Produkt-URL einfügen.
- **Amazon** hat keine öffentliche Preis-API. Der Deal-Alarm ruft die „Alle Angebote“-Liste eines Artikels wie ein
  Browser ab und liest sie aus. Das ist anfällig: Amazon zeigt bei Automaten gern eine Captcha-Seite (wird wie eine
  Drosselung behandelt, der Scan pausiert und versucht es später erneut), und ändert sich der Seitenaufbau, muss die
  Auswertung in `src/shops/amazon.rs` nachgezogen werden. Rechenzentrums-IPs werden oft gesperrt – auch Amazon
  sollte zuhause laufen. Das Tempo (Standard 4 Anfragen/Minute) bitte nicht erhöhen.
- **Amazon Warehouse:** Als Warehouse gelten Angebote der Verkäufer „Amazon Warehouse“ bzw. „Amazon Resale“. Gebrauchtware
  anderer Händler wird bewusst ignoriert. Einen Artikel ohne Amazon-URL findet der Deal-Alarm über die Amazon-Suche nach der EAN;
  ist das Ergebnis falsch, einfach die Amazon-URL oder ASIN im Gerät eintragen.
- Eine Prüfung über alle expert-Filialen dauert ca. eine Minute pro Artikelnummer. Bitte das Intervall nicht zu
  klein wählen (Minimum 15 Minuten), damit die Shops nicht unnötig belastet werden.

## Entwicklung

```bash
cargo test
```

Die Quellen liegen in `src/shops/`, die Weboberfläche in `assets/` (`index.html`, `style.css`, Module unter
`assets/js/`, Schriften IBM Plex unter `assets/fonts/` mit SIL Open Font License). Alles wird beim Bauen ins
Programm eingebettet; die Oberfläche lädt nichts von fremden Servern. Ein bestehender `state.json` aus der
Python-Version wird beim ersten Start automatisch ins neue Format übernommen (Geräte, Preise, Verlauf und
Einstellungen bleiben erhalten; Amazon ist dort zunächst aus und lässt sich pro Gerät aktivieren).

### Oberflächen-Tests

Mit einem anderen, schon installierten Chromium: `PW_CHROMIUM=/pfad/zu/chrome npx playwright test`.


`e2e/` enthält Browser-Tests (Playwright) gegen das gebaute Programm mit Testgeräten aus `e2e/fixtures/state.json`
(automatische Prüfung aus, keine echten Shop-Abfragen). Sie laufen auch auf GitHub.

```bash
cargo build && cd e2e && npm ci && npx playwright install chromium && npx playwright test
```

### Diagnosemodus und echte Testdaten

Die Shops blocken Rechenzentrums-IPs; getestet wird deshalb gegen gespeicherte echte Seiten:

1. Deal-Alarm zuhause mit `DEBUG_CAPTURE=1` starten und ein Gerät prüfen.
2. Die Dateien aus `data/debug/<shop>/` nach `fixtures/<art>/` kopieren und eine `.json` mit dem erwarteten
   Ergebnis daneben legen (Aufbau siehe `fixtures/README.md`).
3. `cargo test` prüft alle Dateien automatisch – auch auf GitHub.

### Weitere Quellen hinzufügen

Alle Quellen (expert, Euronics, Amazon) hängen am Trait `Source` in `src/shops/mod.rs`. Warteschlange je Shop,
Zeitplan, Alarm-Logik, Speicherung, API und der Dialog „Gerät hinzufügen“ arbeiten generisch darüber – für eine neue
Quelle (z. B. Idealo, MediaMarkt, Otto) genügt:

1. `src/shops/<name>.rs` anlegen und `Source` implementieren:
   - `id`, `label`, `query_label`, `query_placeholder` – Kennung und Beschriftung,
   - `options()` – Formularfelder pro Gerät (Schalter, Zahl, Auswahl); die Oberfläche baut daraus den Dialog,
   - `check()` – ein Gerät prüfen. Liefert `ShopResult` (günstigster Preis, Link, Detailtext) und einen
     `StoreState` mit einem Eintrag je Filiale/Angebotsart für die Tabelle „Alle Filialpreise“.
     Für viele Filialen gibt es den Scanner `scan::run` (Budget, Rotation, Drosselung), für wenige Angebote genügt
     es, die Einträge direkt zu schreiben (siehe Amazon),
   - optional `filter_offers()` (Filter des Geräts), `matches_input()`/`identify()` (URL oder ID einer Quelle erkennen),
     `lookup_ean()`/`search()` (Artikel automatisch zuordnen bzw. Freitextsuche).
2. Die Quelle in `shops::all()` eintragen.
3. Für den Abfragetakt `ratelimit::get_limiter` verwenden (adaptiv, pro Domain) und bei Bedarf eine Einstellung wie
   `amazon_rate_per_min` in `storage::Settings` sowie im Einstellungsdialog (`assets/index.html`) ergänzen.

Pro Gerät wird alles unter `sources.<id>` gespeichert (`enabled`, `query`, `options`), Ergebnisse unter `results.<id>`.
