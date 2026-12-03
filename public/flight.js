// BookMyFlight: the customer-facing airline portal. Vanilla JS, no build step.
//
// Bookings go to POST /flight/book and every ticket on screen comes from
// GET /flight/ledger. Text from the server is only ever inserted with
// textContent, never as markup.

import {
  API, SCHEDULE, headerFor, translateLocal, buildBookingBody,
  parseLedgerPayload, formatAmount, searchFlights, scheduleRoutes, todayDays, isoFromDays, parseDate,
} from './flight-logic.js';

const $ = (selector, root = document) => root.querySelector(selector);

/** A new element. `text` goes in with textContent; other keys are attributes. */
function h(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === undefined || value === null || value === false) continue;
    if (key === 'text') node.textContent = String(value);
    else node.setAttribute(key, value === true ? '' : String(value));
  }
  for (const child of children) if (child) node.append(child);
  return node;
}

const FIELD_IDS = Object.freeze({
  name: '#f-name', seat: '#f-seat', amount: '#f-amount',
  flightNumber: '#f-flightNumber', origin: '#f-origin', destination: '#f-destination', date: '#f-date',
});
const MIN_REFRESH_MS = 400; // long enough for the "Refreshing" state to be seen

const state = { tokens: { flight: '', ghost: '' }, busy: false, refreshing: false };

const reducedMotion = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const errorCodeOf = (res) => (res.json && res.json.error && typeof res.json.error.code === 'string' ? res.json.error.code : '');

// ---------- Requests ----------
/** Sends one request as the Flight app. Never throws. */
async function api(path, { method = 'GET', body } = {}) {
  const result = { status: 0, ok: false, json: null, skipped: false };
  const header = headerFor('flight', state.tokens);
  if (!header) {
    result.skipped = true;
    return result;
  }
  const headers = { 'X-App-Id': header };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  try {
    const response = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), cache: 'no-store' });
    result.status = response.status;
    result.ok = response.ok;
    try { result.json = JSON.parse(await response.text()); } catch { result.json = null; }
  } catch { /* status stays 0: the server could not be reached */ }
  return result;
}

async function loadTokens() {
  try {
    const response = await fetch(API.tokens, { cache: 'no-store' });
    if (response.ok) {
      const json = await response.json();
      if (json && json.tokens && json.tokens.flight && json.tokens.ghost) state.tokens = { flight: json.tokens.flight, ghost: json.tokens.ghost };
    }
  } catch { /* booking will say it is unavailable */ }
}

// ---------- Messages ----------
function showBanner({ tone, title, message }) {
  const banner = $('#banner');
  const close = h('button', { class: 'banner-close', type: 'button', 'aria-label': 'Dismiss this message', text: '\u00d7' });
  close.addEventListener('click', hideBanner);
  banner.dataset.tone = tone;
  banner.replaceChildren(h('div', {}, h('p', { class: 'banner-title', text: title }), message ? h('p', { class: 'banner-text', text: message }) : null), close);
  banner.hidden = false;
}

function hideBanner() {
  const banner = $('#banner');
  banner.hidden = true;
  banner.replaceChildren();
}

/** A plain-language reason a request failed, with no internals. */
function failureMessage(res) {
  const code = errorCodeOf(res);
  if (res.skipped) return { title: 'Online booking is not available right now', message: 'Please try again in a little while.' };
  if (res.status === 0) return { title: 'We could not reach BookMyFlight', message: 'Check your connection and try again.' };
  if (code === 'BOOKING_INVALID' || code === 'BODY_INVALID') {
    return { title: 'Please check the booking details', message: 'Look at the passenger name, seat, amount, flight number, route and date, then try again. Nothing was booked.' };
  }
  if (res.status === 401 || res.status === 403) return { title: 'We could not confirm your session', message: 'Reload the page and try again. Nothing was booked.' };
  return { title: 'Something went wrong on our side', message: 'Your ticket was not booked. Please try again.' };
}

// ---------- Search ----------
function renderResults(list) {
  const out = $('#search-results');
  if (list.length === 0) {
    out.replaceChildren(h('li', { class: 'empty', text: `No flights match that search. Try one of: ${scheduleRoutes().join(', ')}.` }));
    return;
  }
  out.replaceChildren(...list.map((f) => {
    const pick = h('button', { class: 'btn btn-quiet', type: 'button', 'aria-label': `Select flight ${f.no}, ${f.from} to ${f.to}`, text: 'Select' });
    pick.addEventListener('click', () => selectFlight(f));
    return h('li', { class: 'flight-card' },
      h('span', { class: 'flight-no', text: f.no }),
      h('span', { class: 'flight-route', text: `${f.from} \u2192 ${f.to}` }),
      h('span', { class: 'flight-meta' }, h('span', { text: `${f.dep} to ${f.arr} \u00b7 ${f.aircraft} \u00b7 ` }), h('span', { class: 'fare', text: formatAmount(f.fare) })),
      pick);
  }));
}

function searchDate() {
  const typed = $('#search-date').value.trim();
  if (typed === '') return { iso: isoFromDays(todayDays() + 7), valid: true, typed: false };
  const days = parseDate(typed);
  return days === null ? { iso: '', valid: false, typed: true } : { iso: isoFromDays(days), valid: true, typed: true };
}

function selectFlight(f) {
  const date = searchDate();
  $(FIELD_IDS.flightNumber).value = f.no;
  $(FIELD_IDS.origin).value = f.from;
  $(FIELD_IDS.destination).value = f.to;
  $(FIELD_IDS.date).value = date.valid ? date.iso : isoFromDays(todayDays() + 7);
  $(FIELD_IDS.amount).value = String(f.fare);
  renderPreview();
  $('#book-panel').scrollIntoView({ behavior: reducedMotion() ? 'auto' : 'smooth', block: 'start' });
  $($(FIELD_IDS.name).value.trim() === '' ? FIELD_IDS.name : FIELD_IDS.seat).focus({ preventScroll: true });
}

function onSearch(event) {
  event.preventDefault();
  const note = $('#search-note');
  const date = searchDate();
  if (!date.valid) {
    note.textContent = 'That date is not valid. Try 2026-12-05 or 5/12/2026.';
    return;
  }
  const from = $('#search-from').value.trim().toUpperCase();
  const to = $('#search-to').value.trim().toUpperCase();
  const found = searchFlights(SCHEDULE, { from, to });
  renderResults(found);
  const where = [from && `from ${from}`, to && `to ${to}`].filter(Boolean).join(' ');
  note.textContent = found.length === 0 ? '' : `${found.length} flight${found.length === 1 ? '' : 's'} ${where ? `${where} ` : ''}on ${date.iso}.`;
}

function showAllFlights() {
  $('#search-from').value = '';
  $('#search-to').value = '';
  $('#search-date').value = isoFromDays(todayDays() + 7);
  renderResults(SCHEDULE);
  $('#search-note').textContent = `All ${SCHEDULE.length} flights, daily.`;
}

// ---------- The booking form ----------
const readForm = () => Object.fromEntries(Object.entries(FIELD_IDS).map(([key, selector]) => [key, $(selector).value]));

/** Live hints under each field while the user types. */
function renderPreview() {
  const fields = readForm();
  const check = translateLocal(fields);
  for (const key of Object.keys(FIELD_IDS)) {
    const hint = $(`[data-hint="${key}"]`);
    const typed = String(fields[key] ?? '').trim();
    const standard = check.values[key];
    let text = '';
    let tone = '';
    if (check.issues[key] && typed !== '') {
      text = `\u2717 ${check.issues[key]}`;
      tone = 'warn';
    } else if (check.strict && typed !== '') {
      text = String(standard) !== typed ? `\u2192 ${standard}` : '\u2713';
      tone = 'ok';
    }
    hint.textContent = text;
    if (tone) hint.dataset.tone = tone; else delete hint.dataset.tone;
  }
}

function setBusy(busy) {
  state.busy = busy;
  const button = $('#book-button');
  button.disabled = busy;
  button.textContent = busy ? 'Booking\u2026' : 'Book Flight';
}

async function onBook(event) {
  event.preventDefault();
  if (state.busy) return;
  const fields = readForm();
  setBusy(true);
  hideBanner();
  const res = await api(API.book, { method: 'POST', body: buildBookingBody(fields) });
  setBusy(false);
  if (res.ok && res.json && res.json.status === 'success') {
    const booking = res.json.booking || {};
    const name = booking.passenger_name || fields.name.trim();
    const seat = booking.seat || fields.seat.trim();
    showBanner({ tone: 'ok', title: `Booked. Booking ref #${res.json.record_id}`, message: `${name}, seat ${seat}. Add the next passenger below, or review the tickets.` });
    // Keep the flight, route, date and amount so the next family member is one step away.
    $(FIELD_IDS.name).value = '';
    $(FIELD_IDS.seat).value = '';
    renderPreview();
    $(FIELD_IDS.name).focus({ preventScroll: true });
    await refreshLedger({ highlight: res.json.record_id });
  } else {
    showBanner({ tone: res.status >= 500 || res.status === 0 || res.skipped ? 'bad' : 'warn', ...failureMessage(res) });
  }
}

// ---------- Tickets ----------
const dash = (value) => (value === '' || value === undefined || value === null ? '\u2014' : String(value));

function passCard(r, p, isNew) {
  const fact = (label, value) => h('div', {}, h('dt', { text: label }), h('dd', { text: dash(value) }));
  return h('li', { class: `pass${isNew ? ' is-new' : ''}` },
    h('div', { class: 'pass-main' },
      h('p', { class: 'pass-airline', text: 'BookMyFlight \u00b7 Boarding pass' }),
      h('p', { class: 'pass-name', text: p.parsed ? p.name : r.payload }),
      h('p', { class: 'pass-route' }, h('span', { text: dash(p.origin) }), h('span', { class: 'plane', 'aria-hidden': 'true', text: '\u2708' }), h('span', { text: dash(p.destination) })),
      h('dl', { class: 'pass-facts' }, fact('Flight', p.flightNumber), fact('Date', p.date))),
    h('div', { class: 'pass-stub' },
      h('div', {}, h('span', { class: 'label', text: 'Booking ref' }), h('span', { class: 'pass-ref', text: `#${r.tx_id}` })),
      h('div', {}, h('span', { class: 'label', text: 'Seat' }), h('span', { class: 'pass-seat', text: dash(p.seat) })),
      h('div', {}, h('span', { class: 'label', text: 'Amount paid' }), h('span', { class: 'pass-paid', text: formatAmount(r.amount) }))));
}

function bookingRow(r, p) {
  return h('li', { class: 'booking-row' },
    h('span', { class: 'ref', text: `#${r.tx_id}` }),
    h('span', { class: 'who', text: p.parsed ? p.name : r.payload }),
    h('span', { class: 'flt', text: `${dash(p.flightNumber)} \u00b7 ${p.origin ? `${p.origin} \u2192 ${p.destination}` : '\u2014'}` }),
    h('span', { class: 'dim', text: dash(p.date) }),
    h('span', { class: 'dim', text: `Seat ${dash(p.seat)}` }),
    h('span', { class: 'amt', text: formatAmount(r.amount) }));
}

function showMessage(text) {
  $('#tickets-list').replaceChildren(h('li', { class: 'empty', text }));
  $('#bookings-list').replaceChildren(h('li', { class: 'empty', text }));
}

function setStatus(tone, text) {
  const status = $('#bookings-status');
  status.dataset.tone = tone;
  status.textContent = text;
}

function setRefreshing(on) {
  state.refreshing = on;
  for (const id of ['#tickets-refresh', '#bookings-refresh']) {
    const button = $(id);
    button.disabled = on;
    button.textContent = on ? 'Refreshing\u2026' : 'Refresh';
  }
  $('#bookings-list').classList.toggle('is-loading', on);
  $('#tickets-list').classList.toggle('is-loading', on);
}

/** Reads the ledger and redraws both ticket lists. */
async function refreshLedger({ highlight = null, manual = false } = {}) {
  if (state.refreshing) return;
  setRefreshing(true);
  setStatus('busy', 'Refreshing\u2026');
  const started = performance.now();
  const res = await api(API.ledger);
  const wait = MIN_REFRESH_MS - (performance.now() - started);
  if (manual && wait > 0) await sleep(wait);
  setRefreshing(false);
  const brain = res.json && res.json.brain;
  if (!res.ok || !brain || !Array.isArray(brain.records)) {
    setStatus('bad', res.status === 0 ? 'Could not reach the server' : 'Could not load bookings');
    showMessage(res.skipped ? 'Bookings are not available right now.' : 'We could not load your bookings. Press Refresh to try again.');
    return;
  }
  $('#tickets-total').textContent = String(brain.length);
  setStatus('ok', `Updated ${new Date().toTimeString().slice(0, 8)}`);
  if (brain.records.length === 0) {
    showMessage('No tickets booked yet. Book a flight and it appears here.');
    return;
  }
  const rows = brain.records.map((r) => ({ r, p: parseLedgerPayload(r.payload) }));
  $('#tickets-list').replaceChildren(...rows.map(({ r, p }) => passCard(r, p, highlight !== null && r.tx_id === highlight)));
  $('#bookings-list').replaceChildren(...rows.map(({ r, p }) => bookingRow(r, p)));
}

// ---------- Start ----------
async function init() {
  showAllFlights();
  $('#search-note').textContent = '';
  renderPreview();
  $('#book-form').addEventListener('submit', onBook);
  $('#book-form').addEventListener('input', renderPreview);
  $('#search-form').addEventListener('submit', onSearch);
  $('#search-reset').addEventListener('click', showAllFlights);
  $('#tickets-refresh').addEventListener('click', () => refreshLedger({ manual: true }));
  $('#bookings-refresh').addEventListener('click', () => refreshLedger({ manual: true }));
  await loadTokens();
  await refreshLedger();
}

if (typeof document !== 'undefined' && document.getElementById('flight-app')) {
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
}
