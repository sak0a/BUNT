// The names under which launchers send their reports. Since the launcher is called BUNT in every part, it sends the
// first of each pair. Versions until v2027.01.02.2 send the second, and go on doing so for as long as anybody has one.
// Nothing else here knows a former name.

export const LAUNCHERS = ['bunt-launcher', 'jaxe-launcher'];
export const TESTER_HEADERS = ['x-bunt-tester', 'x-jaxe-tester'];

const CLIENT = new RegExp(`^(?:${LAUNCHERS.join('|')})/[\\w.+-]{1,32}$`);

// Whether a request names one of our launchers as its sender.
export function isLauncher(headers) {
    return CLIENT.test(headers.get('user-agent') || '');
}

// The tester key of a request, or an empty text.
export function testerKey(headers) {
    const name = TESTER_HEADERS.find((header) => headers.get(header)?.trim());
    return name ? headers.get(name).trim().slice(0, 128) : '';
}
