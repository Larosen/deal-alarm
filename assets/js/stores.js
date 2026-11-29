// Deal-Alarm Oberfläche – Modul „stores“
import { $, api, euro, when } from "./core.js";
import { SHOP_LABELS } from "./main.js";

// ---------- Filialpreise ----------
export const storesDialog = $("#stores-dialog");
export let storesData = null;

// Quellen ohne Filialen: Wortwahl für Dialog und Karte
export const OFFER_SHOPS = {
  amazon: { title: "bestes Angebot je Angebotsart", name: "Angebotsart", unit: "Angebotsarten" },
  idealo: { title: "Händler laut idealo", name: "Händler", unit: "Händler" },
  mydealz: { title: "passende Deals", name: "Deal", unit: "Deals" },
};
export let storesShop = null;

export async function openStores(w, shop) {
  const offers = OFFER_SHOPS[shop];
  $("#stores-title").textContent = `${w.name} – ${SHOP_LABELS[shop]}: ${offers ? offers.title : "Preise aller Filialen"}`;
  $("#stores-head-name").textContent = offers ? offers.name : "Filiale";
  $("#stores-head-extra").textContent = offers ? "Details" : "Bestand";
  storesShop = shop;
  $("#stores-body").innerHTML = '<tr><td colspan="7">Lade …</td></tr>';
  storesDialog.showModal();
  try {
    storesData = await api("GET", `/api/watches/${w.id}/stores?shop=${shop}`);
    renderStores();
  } catch (e) { $("#stores-body").innerHTML = ""; $("#stores-summary").textContent = e.message; }
}

export function renderStores() {
  const onlyMatch = $("#stores-only-match").checked;
  const rows = storesData.stores.filter((r) => !onlyMatch || r.matches_filter);
  const prices = storesData.stores.map((r) => r.total_price);
  const min = prices.length ? Math.min(...prices) : null, max = prices.length ? Math.max(...prices) : null;
  const unit = (OFFER_SHOPS[storesShop] || {}).unit || "Filialen";
  $("#stores-summary").textContent = `${storesData.stores.length} ${unit} mit Angebot (Spanne ${euro(min)} – ${euro(max)}), `
    + `${storesData.unavailable} ohne Angebot · Wunschpreis ${euro(storesData.target_price)}`;
  const body = $("#stores-body");
  body.replaceChildren();
  rows.forEach((r, i) => {
    const tr = document.createElement("tr");
    if (r.total_price <= storesData.target_price) tr.classList.add("deal");
    if (!r.matches_filter) tr.classList.add("nomatch");
    if (r.stale) tr.classList.add("stale");
    // Bei Angeboten (Amazon, idealo, mydealz) stehen hier Verkäufer bzw. Deal-Infos – ohne die Angebotsart doppelt
    const details = (r.availability || "").startsWith(`${r.store_name} · `) ? r.availability.slice(r.store_name.length + 3) : r.availability;
    const stock = OFFER_SHOPS[storesShop] ? (details || "–")
      : [r.online_stock > 0 ? `online ${r.online_stock}` : "", r.store_stock > 0 ? `Markt ${r.store_stock}` : ""].filter(Boolean).join(", ") || r.availability || "–";
    const name = r.distance_km != null ? `${r.store_name} · ${r.distance_km} km` : r.store_name;
    const cells = [String(i + 1), name, euro(r.price), euro(r.shipping), euro(r.total_price), stock, when(r.checked)];
    cells.forEach((text, idx) => {
      const td = document.createElement("td");
      if (idx === 1) {
        td.className = "name";
        if (r.url) { const a = document.createElement("a"); a.href = r.url; a.target = "_blank"; a.rel = "noopener"; a.textContent = text; td.append(a); }
        else td.textContent = text;
        if (r.on_display) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "Ausstellungsstück" }));
        if (r.stale) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "veraltet" }));
      } else td.textContent = text;
      if (idx >= 2 && idx <= 4) td.classList.add("num");
      if (idx === 4) td.classList.add("total");
      tr.append(td);
    });
    body.append(tr);
  });
  if (!rows.length) body.innerHTML = '<tr><td colspan="7">Keine Angebote</td></tr>';
}
$("#stores-only-match").addEventListener("change", () => storesData && renderStores());
