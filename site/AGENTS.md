# Agent Guide: the website (mycamstead.com)

Camstead's public site: home, Set up your hub (`/hub`), Camstead Plus
(`/plus`, with Stripe's `/plus/done` and `/plus/canceled`), support,
privacy, terms and a 404. It is static pages, a shared
layout expanded at build time, extensionless URLs, and S3 + CloudFront.

## Shape

```
index.html, support.html, privacy.html, terms.html, 404.html
hub.html           /hub, "Set up your hub" (ADR 0103): an old Android phone, Mac, Windows,
                   Linux or a Raspberry Pi, then pairing; the app's Set up a hub links here.
                   Each computer's download line links the current release's files
                   (mycamstead.com/downloads/hub/X.Y.Z/); Docker stays "not up yet" until
                   the GHCR image is public
download.html      /download (ADR 0109): the desktop apps (Mac, Windows, Linux), the phone stores,
                   the computer as the hub, /hub for a hub without a screen. Each download links
                   the current release (downloads/app/X.Y.Z/): a release changes X.Y.Z here and in
                   hub.html, then deploys the site
plus.html          /plus, Camstead Plus: what it adds and the US prices (contracts/plans.md), where to buy and
                   cancel; Stripe's billing portal returns here, so it links camstead://plans
plus/done.html     /plus/done, Stripe Checkout's success page (noindex): "Open Camstead" = camstead://plans
plus/canceled.html /plus/canceled, Checkout's cancel page (noindex): camstead://plans?checkout=canceled
lib/layout.ts      head, nav, footer (links /hub and /download); SITE, COMPANY, SUPPORT_EMAIL; checkMedia()
vite.config.ts     expands <!-- @head/@nav/@footer -->, adds Open Graph tags, emits sitemap.xml
                   (pages with a robots noindex meta stay out)
src/main.css       the app's Lagoon theme (Lagoon Night in dark mode) as CSS variables
src/og.svg         the 1200x630 Open Graph card
public/            favicon.svg (the app icon's mark, traced; also the nav logo), robots.txt
                   (committed); img/ and fonts/ (built; the touch icon is the app's icon.png)
media/             phone screens (built)
scripts/media.sh   builds media/, public/img/, public/fonts/ from committed sources
scripts/shots.sh   QA screenshots: desktop and phone, light and dark
scripts/deploy.sh  uploads dist/ (pages without .html) and refreshes CloudFront
```

Hosting is Terraform in `cloud/infra/site` (`make site-plan` / `site-apply`
in `cloud/`). It has a private bucket readable only by CloudFront, a
certificate for the apex and `www`, `redirects.js` (www, `.html` and
trailing slashes 301 to one URL; `node redirects.test.mjs`), and security
headers with a CSP that allows no scripts. It has been live on mycamstead.com
since 2026-10-11 (`live = true`); `SITE_LIVE=false` would remove the apex
and `www` records.

## Commands (in `nix develop ..#site`)

| Goal | Command |
|---|---|
| Pictures and fonts (once, and after changing sources) | `make media` |
| Build | `make build` |
| Local server | `make dev`, or `make preview` for the build |
| QA screenshots | `make shots SHOTS=<dir>` |
| Deploy (rule 9 exception: camstead's own bucket) | `make deploy` |

## Rules

- **No JavaScript.** The CSP allows none; the FAQ uses `<details>`. JSON-LD is
  data and is fine.
- **Demo imagery only** (AGENTS.md rule 11). Screens come from `docs/qa` demo
  captures through `scripts/media.sh`; raster images are never committed here
  (the privacy check refuses them).
- **Say only what the product does.** Check copy against the code and
  `docs/STATUS.md`: no unbuilt features, no unmeasured numbers. The legal
  pages name Lightning Studio LLC and need a maintainer's approval when they
  change.
- Colors, fonts and radii come from the app's theme tokens in `src/main.css`;
  no other colors.

## Traps

- **Plus Jakarta Sans spaces a full stop wide at heavy weights** (browser
  and rsvg alike). Headlines wrap stops in `.stop`, and the OG card nudges
  them with `dx`.
- **`closeBundle` didn't write `sitemap.xml` under Vite 8**; the plugin
  emits it in `generateBundle`. Vite 8 also warns about `__dirname` and
  extensionless imports in the config (use `import.meta.dirname` and `.ts`).
- **The preview server doesn't do extensionless URLs**; screenshots use
  `/<page>.html`. Production does (deploy.sh and redirects.js).
- **A private bucket answers 403 for a missing key**; CloudFront maps 403
  and 404 to `/404` with status 404.
