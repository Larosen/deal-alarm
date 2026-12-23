// Deal-Alarm Oberfläche – Modul „stores“: Preise aller Filialen bzw. Angebote einer Quelle
import { $, api, euro, when } from "./core.js";
import { SHOP_LABELS } from "./main.js";

export const storesDialog = $("#stores-dialog");
export let storesData = null;
export let storesShop = null;

// Quellen ohne Filialen: Wortwahl für Dialog und Karte
export const OFFER_SHOPS = {
  amazon: { title: "bestes Angebot je Angebotsart", name: "Angebotsart", unit: "Angebotsarten" },
  idealo: { title: "Händler laut idealo", name: "Händler", unit: "Händler" },
  mydealz: { title: "passende Deals", name: "Deal", unit: "Deals" },
  ebay: { title: "passende Festpreis-Angebote", name: "Angebot", unit: "Angebote" },
};

// „In der Nähe“ für den Hinweis über der Tabelle
const NEARBY_KM = 50;
const PREFS_KEY = "deal-alarm.stores";
const prefs = (() => { try { return JSON.parse(localStorage.getItem(PREFS_KEY) || "{}"); } catch { return {}; } })();
const savePrefs = () => { try { localStorage.setItem(PREFS_KEY, JSON.stringify({ sort: $("#stores-sort").value, radius: $("#stores-radius").value })); } catch { /* ohne Speicher */ } };
if (prefs.sort) $("#stores-sort").value = prefs.sort;
if (prefs.radius) $("#stores-radius").value = prefs.radius;

export async function openStores(w, shop) {
  const offers = OFFER_SHOPS[shop];
  $("#stores-title").textContent = `${w.name} – ${SHOP_LABELS[shop]}: ${offers ? offers.title : "Preise aller Filialen"}`;
  $("#stores-head-name").textContent = offers ? offers.name : "Filiale";
  $("#stores-head-extra").textContent = offers ? "Details" : "Bestand";
  $("#stores-search").placeholder = offers ? `${offers.name} suchen` : "Filiale oder Ort";
  $("#stores-search").value = "";
  storesShop = shop;
  storesData = null;
  $("#stores-summary").textContent = "";
  $("#stores-nearby").classList.add("hidden");
  $("#stores-count").textContent = "";
  $("#stores-body").innerHTML = '<tr><td colspan="7">Lade …</td></tr>';
  storesDialog.showModal();
  try {
    storesData = await api("GET", `/api/watches/${w.id}/stores?shop=${shop}`);
    renderStores();
  } catch (e) { $("#stores-body").innerHTML = ""; $("#stores-summary").textContent = e.message; }
}

const normalize = (s) => (s || "").toLocaleLowerCase("de-DE").normalize("NFD").replace(/[̀-ͯ]/g, "");
const isDeal = (r) => storesData.target_price > 0 && r.total_price <= storesData.target_price;

function summaryText(all) {
  const unit = (OFFER_SHOPS[storesShop] || {}).unit || "Filialen";
  const prices = all.map((r) => r.total_price);
  const parts = [`${all.length} ${unit} mit Angebot`];
  if (prices.length > 1) parts[0] += ` (${euro(Math.min(...prices))} bis ${euro(Math.max(...prices))})`;
  if (storesData.unavailable) parts.push(`${storesData.unavailable} ohne Angebot`);
  if (storesData.target_price > 0) parts.push(`Wunschpreis ${euro(storesData.target_price)}`);
  return parts.join(", ");
}

// Günstigste aktuelle Filiale im Umkreis, falls sie nicht ohnehin die günstigste überhaupt ist
function nearbyHint(candidates) {
  const near = candidates.filter((r) => r.distance_km != null && r.distance_km <= NEARBY_KM);
  if (!near.length) return null;
  const best = near.reduce((a, b) => (b.total_price < a.total_price ? b : a));
  const cheapest = candidates.reduce((a, b) => (b.total_price < a.total_price ? b : a));
  const el = document.createDocumentFragment();
  el.append(`In deiner Nähe am günstigsten: `);
  const name = best.url ? Object.assign(document.createElement("a"), { href: best.url, target: "_blank", rel: "noopener", textContent: best.store_name })
    : Object.assign(document.createElement("strong"), { textContent: best.store_name });
  el.append(name, ` (${best.distance_km} km) für ${euro(best.total_price)}`);
  if (cheapest !== best) el.append(`, ${euro(best.total_price - cheapest.total_price)} mehr als die günstigste Filiale (${cheapest.distance_km != null ? `${cheapest.distance_km} km` : cheapest.store_name}).`);
  else el.append(", das ist auch der günstigste Preis insgesamt.");
  return el;
}

export function renderStores() {
  if (!storesData) return;
  const all = storesData.stores;
  const offers = !!OFFER_SHOPS[storesShop];
  const hasDistance = !offers && all.some((r) => r.distance_km != null);
  const onlyMatch = $("#stores-only-match").checked;
  const query = normalize($("#stores-search").value.trim());
  const radius = hasDistance ? Number($("#stores-radius").value) : 0;
  const sort = $("#stores-sort").value === "distance" && !hasDistance ? "price" : $("#stores-sort").value;

  $("#stores-summary").textContent = summaryText(all);
  $("#stores-radius-wrap").classList.toggle("hidden", !hasDistance);
  $("#stores-sort").querySelector('[value="distance"]').disabled = !hasDistance;
  document.querySelector("table.stores").classList.toggle("no-distance", !hasDistance);

  const usable = all.filter((r) => (!onlyMatch || r.matches_filter) && !r.stale);
  const hint = hasDistance ? nearbyHint(usable) : null;
  $("#stores-nearby").classList.toggle("hidden", !hint);
  $("#stores-nearby").replaceChildren(...(hint ? [hint] : []));

  // Günstigstes aktuelles Angebot unter den passenden hervorheben
  const best = usable.length ? usable.reduce((a, b) => (b.total_price < a.total_price ? b : a)) : null;

  const rows = all
    .filter((r) => !onlyMatch || r.matches_filter)
    .filter((r) => !radius || (r.distance_km != null && r.distance_km <= radius))
    .filter((r) => !query || normalize(`${r.store_name} ${r.availability || ""}`).includes(query));
  const byPrice = (a, b) => a.total_price - b.total_price;
  if (sort === "distance") rows.sort((a, b) => (a.distance_km ?? Infinity) - (b.distance_km ?? Infinity) || byPrice(a, b));
  else if (sort === "checked") rows.sort((a, b) => String(b.checked).localeCompare(String(a.checked)) || byPrice(a, b));
  else rows.sort(byPrice);

  $("#stores-count").textContent = rows.length === all.length ? "" : `${rows.length} von ${all.length} angezeigt`;
  const body = $("#stores-body");
  body.replaceChildren();
  for (const r of rows) {
    const tr = document.createElement("tr");
    if (isDeal(r)) tr.classList.add("deal");
    else if (r === best) tr.classList.add("best");
    if (!r.matches_filter) tr.classList.add("nomatch");
    if (r.stale) tr.classList.add("stale");
    // Bei Angeboten (Amazon, idealo, mydealz) stehen hier Verkäufer bzw. Deal-Infos – ohne die Angebotsart doppelt
    const details = (r.availability || "").startsWith(`${r.store_name} · `) ? r.availability.slice(r.store_name.length + 3) : r.availability;
    const stock = offers ? (details || "–")
      : [r.online_stock > 0 ? `online ${r.online_stock}` : "", r.store_stock > 0 ? `Markt ${r.store_stock}` : ""].filter(Boolean).join(", ") || r.availability || "–";
    const cells = [r.store_name, r.distance_km != null ? `${r.distance_km} km` : "–", euro(r.price), euro(r.shipping), euro(r.total_price), stock, when(r.checked)];
    cells.forEach((text, idx) => {
      const td = document.createElement("td");
      if (idx === 0) {
        td.className = "name";
        if (r.url) td.append(Object.assign(document.createElement("a"), { href: r.url, target: "_blank", rel: "noopener", textContent: text }));
        else td.textContent = text;
        if (r.pickup) td.append(Object.assign(document.createElement("span"), { className: "tag tag-pickup", textContent: "Abholung, ohne Versand" }));
        if (r === best && !isDeal(r)) td.append(Object.assign(document.createElement("span"), { className: "tag tag-best", textContent: "günstigste" }));
        if (r.pickup_only) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "nur Abholung, kein Versand" }));
        if (r.on_display) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "Ausstellungsstück" }));
        if (r.stale) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "veraltet" }));
      } else td.textContent = text;
      if (idx >= 1 && idx <= 4) td.classList.add("num");
      if (idx === 4) td.classList.add("total");
      tr.append(td);
    });
    body.append(tr);
  }
  if (!rows.length) body.innerHTML = `<tr><td colspan="7">${all.length ? "Keine Angebote für diese Auswahl" : "Keine Angebote"}</td></tr>`;
}

$("#stores-only-match").addEventListener("change", renderStores);
$("#stores-search").addEventListener("input", renderStores);
for (const id of ["#stores-sort", "#stores-radius"]) $(id).addEventListener("change", () => { savePrefs(); renderStores(); });
