// What the relay's parts share.

export const DAY_MS = 86_400_000;
export const HOUR_MS = 3_600_000;

export function json(status, body) {
    return new Response(JSON.stringify(body), {
        status,
        headers: { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store' },
    });
}
export const fail = (status, error) => json(status, { ok: false, error });

export async function sha256Hex(text) {
    const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
    return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// Random bytes as URL-safe text.
export function randomToken(bytes = 24) {
    const text = btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(bytes))));
    return text.replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

// Who asks, for the limits. A connection with IPv6 has a whole network (/64) of its own and any address in it, so that
// network counts as one.
export function clientAddress(request) {
    const ip = (request.headers.get('cf-connecting-ip') || 'unknown').toLowerCase();
    if (!ip.includes(':')) return ip;
    const [left, right = []] = ip.split('::').map((half) => half.split(':').filter(Boolean));
    const groups = [...left, ...Array(Math.max(0, 8 - left.length - right.length)).fill('0'), ...right];
    return `${groups.slice(0, 4).map((group) => group.replace(/^0+(?=.)/, '')).join(':')}::/64`;
}

// The launcher is no browser: a request a web page made (it carries Origin) is not one of ours.
export function fromLauncher(request) {
    return !request.headers.has('origin') && /^jaxe-launcher\/[\w.+-]{1,32}$/.test(request.headers.get('user-agent') || '');
}
