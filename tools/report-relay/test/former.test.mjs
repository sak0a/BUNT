// What launchers of every version send: the names of today and those until v2027.01.02.2 (src/former.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isLauncher, testerKey } from '../src/former.js';
import { fromLauncher } from '../src/util.js';

const headers = (fields) => new Headers(fields);

test('the launchers of every version may report, and nobody else', () => {
    for (const agent of ['bunt-launcher/0.1.0', 'bunt-launcher/2027.01.03.1', 'jaxe-launcher/0.1.0', 'jaxe-launcher/2026.12.09.3'])
        assert.ok(isLauncher(headers({ 'user-agent': agent })), agent);
    for (const agent of ['', 'bunt-launcher', 'bunt-launcher/', 'bunt-launcher/1 x', 'x bunt-launcher/1', 'bunt/1', 'jaxe/1',
        'BUNT-launcher/1', `bunt-launcher/${'1'.repeat(33)}`, 'curl/8', 'Mozilla/5.0'])
        assert.ok(!isLauncher(headers({ 'user-agent': agent })), agent);
    assert.ok(!isLauncher(headers({})));
});

test('a web page is refused whatever it says it is', () => {
    for (const agent of ['bunt-launcher/1', 'jaxe-launcher/1']) {
        const ask = (more) => new Request('https://relay.test/v1/report', { headers: { 'user-agent': agent, ...more } });
        assert.ok(fromLauncher(ask({})));
        assert.ok(!fromLauncher(ask({ origin: 'https://evil.test' })));
    }
});

test('a tester key counts under both names of its header', () => {
    assert.equal(testerKey(headers({ 'X-BUNT-Tester': ' new ' })), 'new');
    assert.equal(testerKey(headers({ 'X-Jaxe-Tester': 'old' })), 'old');
    // A launcher sends one of them. Should there be two, the one of today counts, and an empty one is none.
    assert.equal(testerKey(headers({ 'X-Jaxe-Tester': 'old', 'X-BUNT-Tester': 'new' })), 'new');
    assert.equal(testerKey(headers({ 'X-Jaxe-Tester': 'old', 'X-BUNT-Tester': ' ' })), 'old');
    assert.equal(testerKey(headers({})), '');
    assert.equal(testerKey(headers({ 'X-BUNT-Tester': 'k'.repeat(200) })).length, 128);
});
