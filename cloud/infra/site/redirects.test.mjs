// node redirects.test.mjs: the CloudFront function's redirects.
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';

const handler = new Function(`${readFileSync(new URL('./redirects.js', import.meta.url), 'utf8')}; return handler;`)();
const req = (uri, host = 'mycamstead.com', qs = {}) => ({ request: { uri, headers: { host: { value: host } }, querystring: qs } });
const where = (r) => (r.statusCode === 301 ? r.headers.location.value : `pass ${r.uri}`);

const cases = [
  [req('/'), 'pass /'],
  [req('/privacy'), 'pass /privacy'],
  [req('/assets/main-abc.css'), 'pass /assets/main-abc.css'],
  // The hub's downloads (hub/release/README.md) pass untouched.
  [req('/downloads/hub/0.1.0/camstead-hub-0.1.0-linux-x86_64.tar.gz'), 'pass /downloads/hub/0.1.0/camstead-hub-0.1.0-linux-x86_64.tar.gz'],
  [req('/downloads/hub/0.1.0/SHA256SUMS'), 'pass /downloads/hub/0.1.0/SHA256SUMS'],
  // The desktop app's (app/release/README.md): its page, its files, and the
  // latest release.json the app reads once a day (contracts/updates.md).
  [req('/download'), 'pass /download'],
  [req('/download/'), 'https://mycamstead.com/download'],
  [req('/download.html'), 'https://mycamstead.com/download'],
  [req('/downloads/app/0.1.0/camstead-0.1.0-macos-universal.dmg'), 'pass /downloads/app/0.1.0/camstead-0.1.0-macos-universal.dmg'],
  [req('/downloads/app/0.1.0/camstead-0.1.0-linux-x86_64.AppImage'), 'pass /downloads/app/0.1.0/camstead-0.1.0-linux-x86_64.AppImage'],
  [req('/downloads/app/latest/release.json'), 'pass /downloads/app/latest/release.json'],
  [req('/privacy.html'), 'https://mycamstead.com/privacy'],
  [req('/index.html'), 'https://mycamstead.com/'],
  [req('/privacy/'), 'https://mycamstead.com/privacy'],
  [req('/', 'www.mycamstead.com'), 'https://mycamstead.com/'],
  [req('/terms.html', 'www.mycamstead.com'), 'https://mycamstead.com/terms'],
  [req('/support/', 'mycamstead.com', { ref: { value: 'app' } }), 'https://mycamstead.com/support?ref=app'],
  // Stripe's pages (ADR 0110): /plus is the portal's return, /plus/done and
  // /plus/canceled Checkout's; a page and a folder of pages share a name.
  [req('/plus'), 'pass /plus'],
  [req('/plus/done'), 'pass /plus/done'],
  [req('/plus/'), 'https://mycamstead.com/plus'],
  [req('/plus/done/'), 'https://mycamstead.com/plus/done'],
  [req('/plus/canceled.html'), 'https://mycamstead.com/plus/canceled'],
];
for (const [event, want] of cases) assert.equal(where(handler(event)), want, event.request.uri);
console.log(`redirects: ${cases.length} cases ok`);
