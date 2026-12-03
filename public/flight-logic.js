// BookMyFlight: the pure parts (no DOM, no network), so the self-test can check them.
//
// `translateLocal` mirrors the Rust Translator (src/flight_translator.rs) so the
// page can preview what the server will do. The server stays the authority: the
// page sends what the user typed and shows what the server made of it.

export const API = Object.freeze({
  book: '/flight/book',
  runway: '/flight',
  ledger: '/flight/ledger',
  tokens: '/flight/demo-tokens',
  ghost: '/ghost',
});

/** Who a request can be sent as. `forged` and `none` exist to test the Guard. */
export const IDENTITIES = Object.freeze([
  Object.freeze({ id: 'flight', label: 'Flight', note: 'write permission' }),
  Object.freeze({ id: 'ghost', label: 'Phantom Peace', note: 'read-only' }),
  Object.freeze({ id: 'forged', label: 'Forged signature', note: 'wrong signature' }),
  Object.freeze({ id: 'none', label: 'No header', note: 'no X-App-Id' }),
]);

/** A well-formed `flight:` token whose signature is wrong. */
export const FORGED_TOKEN = `flight:${'0'.repeat(64)}`;

/**
 * The X-App-Id value for an identity: a string, `null` for "send no header",
 * or `undefined` when the page does not have that token yet.
 */
export function headerFor(identityId, tokens) {
  if (identityId === 'none') return null;
  if (identityId === 'forged') return FORGED_TOKEN;
  const token = tokens && typeof tokens[identityId] === 'string' ? tokens[identityId].trim() : '';
  return token || undefined;
}

/** `flight:abcd...89ef`: enough to recognise a token, never all of it. */
export function maskToken(token) {
  const text = String(token ?? '');
  const colon = text.indexOf(':');
  if (colon < 0 || text.length - colon < 14) return text;
  return `${text.slice(0, colon + 5)}\u2026${text.slice(-4)}`;
}

// ---------- Dates (the same calendar rules as the Rust Translator) ----------
export const BOOKING_WINDOW_DAYS = 365;
export const PAST_GRACE_DAYS = 1;
export const NAME_MAX_CHARS = 60;
export const AMOUNT_MAX = 1_000_000;

const isLeap = (y) => (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
const daysInMonth = (y, m) => [31, isLeap(y) ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][m - 1];

/** Days since 1970-01-01 for a real calendar date, else `null`. */
export function daysFromCivil(y, m, d) {
  if (!(y >= 1 && y <= 9999 && m >= 1 && m <= 12 && d >= 1 && d <= daysInMonth(y, m))) return null;
  // Date.UTC treats years 0 to 99 as 1900 to 1999, so the year is set afterwards.
  const date = new Date(Date.UTC(2000, m - 1, d));
  date.setUTCFullYear(y);
  return Math.round(date.getTime() / 86_400_000);
}

/** `YYYY-MM-DD` for a day number. */
export function isoFromDays(days) {
  return new Date(days * 86_400_000).toISOString().slice(0, 10);
}

/** Today in UTC as a day number, like the server's `today_utc()`. */
export function todayDays(now = Date.now()) {
  return Math.floor(now / 86_400_000);
}

/** Reads `YYYY-MM-DD`, `DD/MM/YYYY` or `DD-MM-YYYY`; the day number, or `null`. */
export function parseDate(text) {
  const t = String(text ?? '').trim();
  const num = (s, min, max) => (/^\d+$/.test(s) && s.length >= min && s.length <= max ? Number(s) : null);
  const dashed = t.split('-');
  if (dashed.length === 3) {
    const [a, b, c] = dashed;
    const [y, m, d] = a.length === 4 ? [num(a, 4, 4), num(b, 1, 2), num(c, 1, 2)] : [num(c, 4, 4), num(b, 1, 2), num(a, 1, 2)];
    return y === null || m === null || d === null ? null : daysFromCivil(y, m, d);
  }
  const slashed = t.split('/');
  if (slashed.length === 3) {
    const [d, m, y] = [num(slashed[0], 1, 2), num(slashed[1], 1, 2), num(slashed[2], 4, 4)];
    return y === null || m === null || d === null ? null : daysFromCivil(y, m, d);
  }
  return null;
}

// ---------- The Translator, previewed ----------
export const DETAIL_FIELDS = Object.freeze(['flightNumber', 'origin', 'destination', 'date']);

const clean = (v) => String(v ?? '').trim();

/**
 * What the server's Translator will make of a booking form, so the page can
 * show it before sending. `fields` hold the typed text. Returns
 * `{ strict, ok, values, issues }`: `values` are the standardized texts and
 * `issues` map a field to a short reason. With no flight detail typed at all,
 * the request is the old three-field shape, which the server accepts as before.
 */
export function translateLocal(fields, today = todayDays()) {
  const f = fields ?? {};
  const issues = {};
  const values = {};
  const strict = DETAIL_FIELDS.some((k) => clean(f[k]) !== '');
  if (!strict) {
    values.name = clean(f.name);
    values.seat = clean(f.seat);
    return { strict, ok: true, values, issues };
  }

  const name = clean(f.name).split(/\s+/).filter(Boolean).join(' ');
  const nameLen = Array.from(name).length;
  if (nameLen < 1 || nameLen > NAME_MAX_CHARS) issues.name = `1 to ${NAME_MAX_CHARS} characters`;
  else if (!/^[\p{L} '.-]+$/u.test(name) || !/\p{L}/u.test(name)) issues.name = 'letters, spaces, hyphens, apostrophes only';
  values.name = name;

  const seat = clean(f.seat).toUpperCase();
  const seatMatch = /^(\d{1,2})([A-K])$/.exec(seat);
  if (!seatMatch || Number(seatMatch[1]) < 1) issues.seat = 'row 1 to 99 and a letter A to K, like 14A';
  values.seat = seat;

  const amountText = clean(f.amount);
  const amount = amountText === '' ? 0 : Number(amountText);
  if (amountText === '') issues.amount = 'enter an amount';
  else if (!Number.isFinite(amount) || amount < 0 || amount > AMOUNT_MAX) issues.amount = `a number from 0 to ${AMOUNT_MAX.toLocaleString('en-US')}`;
  values.amount = Number.isFinite(amount) ? amount : null;

  for (const key of DETAIL_FIELDS) {
    if (clean(f[key]) === '') issues[key] = 'give it together with the other flight details';
  }

  const number = clean(f.flightNumber).replace(/[\s-]/g, '').toUpperCase();
  if (!issues.flightNumber) {
    const m = /^([A-Z0-9]{2})(\d{1,4})$/.exec(number);
    if (!m || !/[A-Z]/.test(m[1])) issues.flightNumber = 'airline code and 1 to 4 digits, like BM402';
  }
  values.flightNumber = number;

  for (const key of ['origin', 'destination']) {
    const code = clean(f[key]).toUpperCase();
    if (!issues[key] && !/^[A-Z]{3}$/.test(code)) issues[key] = 'a 3-letter airport code, like DEL';
    values[key] = code;
  }
  if (!issues.origin && !issues.destination && values.origin === values.destination) {
    issues.destination = 'must differ from the origin';
  }

  if (!issues.date) {
    const day = parseDate(f.date);
    if (day === null) issues.date = 'a real date, like 2026-12-05 or 5/12/2026';
    else if (day - today < -PAST_GRACE_DAYS) issues.date = 'is in the past';
    else if (day - today > BOOKING_WINDOW_DAYS) issues.date = `is more than ${BOOKING_WINDOW_DAYS} days ahead`;
    else values.date = isoFromDays(day);
  }
  if (values.date === undefined) values.date = clean(f.date);

  return { strict, ok: Object.keys(issues).length === 0, values, issues };
}

/**
 * The JSON body to send: what the user typed, unstandardized, because the
 * server's Translator does the standardizing. Flight details are included only
 * if typed, so an all-empty detail block is the old three-field request.
 */
export function buildBookingBody(fields) {
  const f = fields ?? {};
  const amountText = clean(f.amount);
  const body = {
    passenger_name: String(f.name ?? ''),
    seat: String(f.seat ?? ''),
    amount: amountText === '' ? 0 : Number(amountText),
  };
  const map = { flightNumber: 'flight_number', origin: 'origin', destination: 'destination', date: 'date' };
  for (const [key, field] of Object.entries(map)) {
    if (clean(f[key]) !== '') body[field] = String(f[key]);
  }
  return body;
}

/** Typed text beside the server's standardized value, for the Translator panel. */
export function translatorRows(fields, booking) {
  const f = fields ?? {};
  const b = booking ?? {};
  const rows = [
    ['Passenger name', f.name, b.passenger_name],
    ['Seat', f.seat, b.seat],
    ['Amount', f.amount, b.amount],
    ['Flight number', f.flightNumber, b.flight_number],
    ['From', f.origin, b.origin],
    ['To', f.destination, b.destination],
    ['Date', f.date, b.date],
  ];
  return rows
    .filter(([, typed, standard]) => clean(typed) !== '' || (standard !== null && standard !== undefined))
    .map(([label, typed, standard]) => ({
      label,
      typed: clean(typed),
      standard: standard === null || standard === undefined ? '' : String(standard),
      changed: clean(typed) !== String(standard ?? ''),
    }));
}

// ---------- The ledger, read back ----------
/** Splits a Brain record's payload into its parts (the old shape has no flight). */
export function parseLedgerPayload(payload) {
  const m = /^(.*) -> Seat (\S+?)(?:, flight (\S+) ([A-Z]{3})-([A-Z]{3}) on (\d{4}-\d{2}-\d{2}))?$/.exec(String(payload ?? ''));
  if (!m) return { name: String(payload ?? ''), seat: '', flightNumber: '', origin: '', destination: '', date: '', parsed: false };
  return { name: m[1], seat: m[2], flightNumber: m[3] ?? '', origin: m[4] ?? '', destination: m[5] ?? '', date: m[6] ?? '', parsed: true };
}

export function formatAmount(amount) {
  const n = Number(amount);
  return Number.isFinite(n) ? n.toLocaleString('en-US', { style: 'currency', currency: 'USD' }) : '';
}

export function formatClock(unixSeconds) {
  const t = Number(unixSeconds);
  return Number.isFinite(t) && t > 0 ? new Date(t * 1000).toISOString().slice(11, 19) + ' UTC' : '';
}

// ---------- The Black Box, politely ----------
const FRIENDLY = Object.freeze({
  IDENTITY_MISSING: ['Guard', 'No identity was sent', 'The Guard needs an X-App-Id header on every flight request, and this one had none.'],
  IDENTITY_MALFORMED: ['Guard', 'That identity is not readable', 'The X-App-Id header is not in the app:signature form, or names an app the server does not know.'],
  IDENTITY_INVALID: ['Guard', 'That identity did not verify', 'The signature does not match what the server computes for it, so the request was turned away before reaching the ledger.'],
  IDENTITY_MISMATCH: ['Guard', 'This identity cannot use the flight routes', 'The identity is genuine, but it belongs to another app. Phantom Peace is read-only and bound to its own routes.'],
  WRITE_FORBIDDEN: ['Guard', 'Writing is not allowed for this identity', 'The policy registry gives this app read access only.'],
  BOOKING_INVALID: ['Translator', 'Some booking details did not pass the Translator', 'Check the flight number, route, date, seat, passenger name and amount. Nothing was written to the ledger.'],
  BODY_INVALID: ['Translator', 'The booking could not be read', 'The request body is not the JSON the server expects. Nothing was written to the ledger.'],
  BODY_TOO_LARGE: ['Translator', 'The booking is too large', 'The request body is over the size limit.'],
  MEDIA_TYPE_UNSUPPORTED: ['Translator', 'The booking was not sent as JSON', 'The server only accepts a JSON body here.'],
  STORAGE_WRITE_FAILED: ['Connector', 'The ledger could not be written', 'Nothing was recorded. It is safe to try again.'],
  ROUTE_NOT_FOUND: ['Gateway', 'No route matches this request', 'The server has nothing at that path.'],
  METHOD_NOT_ALLOWED: ['Gateway', 'That route does not accept this method', 'Try the other method for this path.'],
  INTERNAL_ERROR: ['Black Box', 'Something went wrong on the server', 'It was recorded in the Black Box. Quote the request ID if you report it.'],
});

/**
 * A calm description of a failed call, from its HTTP status and the Black
 * Box's JSON envelope. Never throws; `status` 0 means the server was not reached.
 */
export function friendlyError(status, body) {
  const error = body && typeof body === 'object' && body.error && typeof body.error === 'object' ? body.error : null;
  const code = error && typeof error.code === 'string' ? error.code : '';
  const requestId = error && typeof error.request_id === 'string' ? error.request_id : '';
  const retryable = Boolean(error && error.retryable === true);
  if (status === 0) {
    return { status, code: 'NO_RESPONSE', pillar: 'Gateway', title: 'The Switch Server could not be reached', message: 'Check that the server is running on this address, then try again.', requestId, retryable: true };
  }
  const known = FRIENDLY[code];
  if (known) return { status, code, pillar: known[0], title: known[1], message: known[2], requestId, retryable };
  const text = error && typeof error.message === 'string' && error.message ? error.message : `The server answered with status ${status}.`;
  return { status, code: code || 'UNKNOWN', pillar: 'Black Box', title: 'The request was not completed', message: text, requestId, retryable };
}

// ---------- A sample schedule (demo data, not from the server) ----------
const flight = (no, from, to, dep, arr, aircraft, fare) => Object.freeze({ no, from, to, dep, arr, aircraft, fare });
export const SCHEDULE = Object.freeze([
  flight('BM402', 'DEL', 'BOM', '06:15', '08:25', 'Airbus A320', 129),
  flight('BM418', 'DEL', 'BOM', '13:40', '15:55', 'Airbus A321', 142),
  flight('BM436', 'DEL', 'BOM', '20:05', '22:15', 'Boeing 737', 118),
  flight('BM403', 'BOM', 'DEL', '09:10', '11:20', 'Airbus A320', 131),
  flight('BM521', 'DEL', 'BLR', '07:30', '10:15', 'Airbus A321', 164),
  flight('BM522', 'BLR', 'DEL', '11:45', '14:30', 'Airbus A321', 159),
  flight('BM608', 'BOM', 'BLR', '08:50', '10:20', 'Airbus A320', 96),
  flight('BM609', 'BLR', 'BOM', '12:15', '13:50', 'Airbus A320', 98),
  flight('BM710', 'DEL', 'CCU', '06:45', '09:00', 'Boeing 737', 137),
  flight('BM711', 'CCU', 'DEL', '10:30', '12:50', 'Boeing 737', 139),
  flight('BM830', 'MAA', 'DEL', '05:55', '08:45', 'Airbus A320', 172),
  flight('BM845', 'HYD', 'BOM', '15:20', '16:55', 'Airbus A320', 101),
]);

/** Sample flights whose origin and/or destination start with the typed letters (blank matches any). */
export function searchFlights(list, { from = '', to = '' } = {}) {
  const f = clean(from).toUpperCase();
  const t = clean(to).toUpperCase();
  return list.filter((x) => (f === '' || x.from.startsWith(f)) && (t === '' || x.to.startsWith(t)));
}

/** The distinct routes in the sample schedule, like "DEL-BOM". */
export function scheduleRoutes(list = SCHEDULE) {
  return [...new Set(list.map((x) => `${x.from}-${x.to}`))];
}
