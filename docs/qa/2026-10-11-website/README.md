# Website: mycamstead.com (2026-10-11)

The first version of Camstead's website (`site/`, `site/AGENTS.md`): home,
support, privacy, terms and a 404. It's built from the app's Lagoon theme
(Lagoon Night in dark mode) and shows demo-mode app screens only.

**Captured:** `make shots` in `site/`, headless Chromium 155 against the
built site (`vite preview`). Desktop is 1280 px wide and phone is 390 px,
both at 1×, each in light and dark (`--force-dark-mode`). Compressed with
`pngquant`.

| # | Screen | File |
|---|---|---|
| 1 | Home, desktop, light | `01_index_desktop_light.png` |
| 2 | Home, phone, light | `02_index_phone_light.png` |
| 3 | Home, desktop, dark | `03_index_desktop_dark.png` |
| 4 | Home, phone, dark | `04_index_phone_dark.png` |
| 5 | Privacy, desktop, light | `05_privacy_desktop_light.png` |
| 6 | Privacy, phone, light | `06_privacy_phone_light.png` |
| 7 | Privacy, desktop, dark | `07_privacy_desktop_dark.png` |
| 8 | Privacy, phone, dark | `08_privacy_phone_dark.png` |
| 9 | Terms, desktop, light | `09_terms_desktop_light.png` |
| 10 | Terms, phone, light | `10_terms_phone_light.png` |
| 11 | Terms, desktop, dark | `11_terms_desktop_dark.png` |
| 12 | Terms, phone, dark | `12_terms_phone_dark.png` |
| 13 | Support, desktop, light | `13_support_desktop_light.png` |
| 14 | Support, phone, light | `14_support_phone_light.png` |
| 15 | Support, desktop, dark | `15_support_desktop_dark.png` |
| 16 | Support, phone, dark | `16_support_phone_dark.png` |
| 17 | 404, desktop, light | `17_404_desktop_light.png` |
| 18 | 404, phone, light | `18_404_phone_light.png` |
| 19 | 404, desktop, dark | `19_404_desktop_dark.png` |
| 20 | 404, phone, dark | `20_404_phone_dark.png` |

## Checked on the deployed preview

The site is deployed on CloudFront (`cloud/infra/site`). With `live = false`,
mycamstead.com doesn't point at it yet.

- Pages answer 200 at extensionless URLs. `/privacy.html`, `/privacy/` and
  `/index.html` answer 301 to the one URL. A missing page answers 404 with
  the 404 page.
- `www.mycamstead.com/terms.html` answers 301 to `https://mycamstead.com/terms`
  (tested with `--resolve`, before DNS).
- Headers: HSTS (2 years, subdomains, preload), a CSP that allows no
  scripts, `nosniff`, `X-Frame-Options: DENY`, `strict-origin-when-cross-origin`.
- Caching: pages 5 minutes; fingerprinted `/assets` a year, immutable;
  fonts, icons, robots and the sitemap a day.
- The deployed home page renders under the CSP with the right fonts and
  screens.
- Redirect function: `node cloud/infra/site/redirects.test.mjs` passes 9
  cases.

## Copy checked against the code

The home page claims only built features (STATUS.md). Two claims were
corrected while writing. Push alerts need the internet, so the offline copy
says "events". The account isn't deletable in the app yet, so the support
page says to email. The privacy policy's retention periods come from the
cloud's code:
- sign-in codes: 10 minutes;
- refresh sessions: 60 days;
- connection records: 3 hours;
- alert hashes: 7 days;
- relay usage: 400 days;
- logs: 30 days;
- point-in-time backups: 35 days.

## Since then (same day)

- **Legal review:** App Store EULA clauses, "your recordings are yours",
  compatibility, a General clause, GDPR legal bases, California, support
  email and no website cookies were added (screens 5 to 12 are the reviewed
  pages).
- **Live on https://mycamstead.com:** 200 with valid TLS, `www` and `http`
  redirect to `https://mycamstead.com`.
- **support@mycamstead.com** is received by SES and forwarded to the support
  inbox (tested end to end).

- **New mark:** the favicon, nav logo, touch icon and Open Graph card use the
  app's new icon (`app/agent-notes/builds-and-release.md` → App icon and
  signing), deployed the same day.

## Not done here

- A lawyer's read of the legal pages, and the LLC's postal address.
