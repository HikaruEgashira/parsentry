export const maxBytes = 256 * 1024;
const encoder = new TextEncoder();

async function authorized(header, token) {
  const match = /^Bearer ([^\s,]+)$/i.exec(header ?? '');
  if (!match) return false;
  const key = await crypto.subtle.importKey('raw', encoder.encode(token),
    { name: 'HMAC', hash: 'SHA-256' }, false, ['sign', 'verify']);
  const signature = await crypto.subtle.sign('HMAC', key, encoder.encode(token));
  return crypto.subtle.verify('HMAC', key, signature, encoder.encode(match[1]));
}

function record(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function normalize(input) {
  if (!record(input) || Object.keys(input).length !== 3) return null;
  const { source, observed_at, facts } = input;
  if (typeof source !== 'string' || !/^[a-z0-9][a-z0-9_-]{0,63}$/.test(source)) return null;
  if (!Number.isInteger(observed_at) || observed_at < 0 || observed_at > 253402300799) return null;
  if (!record(facts)) return null;
  const names = Object.keys(facts);
  if (!names.length || names.some(name => {
    const value = facts[name];
    return !name || !(value === null || typeof value === 'string' ||
      typeof value === 'boolean' || Number.isFinite(value));
  })) return null;
  return { source, observed_at, facts: Object.fromEntries(names.sort().map(name => [name, facts[name]])) };
}

function error(status, message, headers) {
  return Response.json({ error: message }, { status, headers });
}

export async function collect(request, { token, put }) {
  if (new URL(request.url).pathname !== '/v1/evidence') return error(404, 'not found');
  if (request.method !== 'POST') return error(405, 'method not allowed', { Allow: 'POST' });
  if (typeof token !== 'string' || !/^[!-~]{32,}$/.test(token) || token.includes(',')) {
    return error(503, 'collector unavailable');
  }
  if (!await authorized(request.headers.get('authorization'), token)) {
    return error(401, 'unauthorized', { 'WWW-Authenticate': 'Bearer' });
  }
  if (request.headers.get('content-type')?.split(';')[0].trim().toLowerCase() !== 'application/json') {
    return error(415, 'expected application/json');
  }
  if (Number(request.headers.get('content-length')) > maxBytes) return error(413, 'body too large');
  if (!request.body) return error(400, 'missing body');
  const reader = request.body.getReader();
  let payload;
  try {
    const bytes = new Uint8Array(maxBytes);
    let size = 0;
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (size + value.byteLength > maxBytes) {
        void reader.cancel().catch(() => {});
        return error(413, 'body too large');
      }
      bytes.set(value, size);
      size += value.byteLength;
    }
    const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes.subarray(0, size));
    payload = normalize(JSON.parse(text));
  } catch {
    return error(400, 'invalid JSON');
  } finally {
    reader.releaseLock();
  }
  if (!payload) return error(400, 'invalid snapshot');
  const digest = await crypto.subtle.digest('SHA-256', encoder.encode(JSON.stringify(payload)));
  const id = Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, '0')).join('');
  const key = `evidence/v1/${payload.source}/${id}.json`;
  const evidence = {
    id, type: 'OperationalSnapshot',
    'collected-at': new Date(payload.observed_at * 1000).toISOString(), payload,
  };
  try {
    await put(key, encoder.encode(JSON.stringify(evidence)));
  } catch {
    return error(503, 'storage unavailable');
  }
  return Response.json({ id, key });
}
