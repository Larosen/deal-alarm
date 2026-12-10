# --- Build ---
FROM rust:1-bookworm AS build
WORKDIR /src
# Abhängigkeiten zuerst bauen, damit sie bei Code-Änderungen im Cache bleiben
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && echo '' > src/lib.rs \
    && cargo build --release && rm -rf src target/release/deps/deal_alarm* target/release/deal-alarm*
COPY src ./src
COPY assets ./assets
# Zeitstempel erneuern: Die kopierten Quellen sind älter als der Platzhalter-Build oben, Cargo hielte ihn
# sonst für aktuell und ins Image käme das leere Programm. Der --version-Aufruf bricht den Build ab, falls das
# je wieder passiert.
# Programmstand für die Anzeige in der Oberfläche (der Workflow übergibt den Commit)
ARG GIT_SHA=""
ARG BUILD_DATE=""
ENV GIT_SHA=$GIT_SHA BUILD_DATE=$BUILD_DATE
RUN touch src/main.rs src/lib.rs \
    && cargo build --release \
    && ./target/release/deal-alarm --version | grep -q "^deal-alarm "

# --- Laufzeit ---
FROM debian:bookworm-slim

LABEL org.opencontainers.image.title="Deal-Alarm" \
      org.opencontainers.image.description="Dealalarm für expert, Euronics, Amazon, MediaMarkt, Saturn, idealo & mydealz: Preise prüfen, Benachrichtigung per ntfy" \
      org.opencontainers.image.source="https://github.com/Larosen/deal-alarm"

ENV DATA_DIR=/data \
    PORT=8080 \
    TZ=Europe/Berlin

# Zeitzonendaten (sonst greift TZ nicht) und Stammzertifikate: reqwest prüft HTTPS-Verbindungen
# gegen die Zertifikate des Systems, ohne ca-certificates schlüge jede Shop-Abfrage fehl
# apt-get upgrade: Debian-Sicherheitsupdates, die das Basis-Image noch nicht enthält.
# BUILD_DATE ändert sich bei jedem Bau: Diese Schicht kommt dadurch nie aus dem Build-Cache, jeder Bau holt die
# aktuellen Updates (vorher blieb ein Neubau mit Cache auf dem alten Paketstand).
ARG BUILD_DATE=""
RUN echo "Pakete aktualisiert für Build ${BUILD_DATE}" \
    && apt-get update \
    && apt-get upgrade -y --no-install-recommends \
    && apt-get install -y --no-install-recommends tzdata ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /src/target/release/deal-alarm /usr/local/bin/deal-alarm

VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=60s --timeout=5s --start-period=20s \
    CMD ["deal-alarm", "--healthcheck"]
CMD ["deal-alarm"]
