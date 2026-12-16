# Website: Set up your hub (2026-10-25)

The site's new page `/hub` (`site/hub.html`, ADR 0103), which the app's
Set up a hub → On a computer links to and emails. It has steps for an old
Android phone (Phone only, then Use as hub), a Mac, a Windows PC, Linux or
a Raspberry Pi (Docker compose, or the binary), then pairing from the app.
The home page's "Set up the hub" step and the FAQ "What do I need to run
the hub?" now name every way the hub runs and link to `/hub`; the footer
links it too. Not deployed.

**Downloads:** none is published yet, so each computer section says so in
a note ("The Mac download isn't up yet. Write to support@mycamstead.com to
try the hub before then.") and links to nothing that doesn't exist. An
HTML comment above each note holds the link to swap in once the files are
uploaded (`/downloads/hub/<version>/…`).

**Captured:** `nix develop .#site -c make -C site media build shots
SHOTS=../docs/qa/2026-10-25-hub-page` on this tree: Vite 8.3.4's build,
served by `vite preview`, screenshotted by headless Chromium. Desktop is
1280 px wide and phone 390 px, both at 1×, each in light (Lagoon) and dark
(Lagoon Night, `--force-dark-mode`), reduced motion; compressed with
`pngquant`. Every page is here, since the nav and footer changed on all of
them.

| # | Page | File |
|---|---|---|
| 1 | Home, desktop, light | `01_index_desktop_light.png` |
| 2 | Home, phone, light | `02_index_phone_light.png` |
| 3 | Home, desktop, dark | `03_index_desktop_dark.png` |
| 4 | Home, phone, dark | `04_index_phone_dark.png` |
| 5 | Set up your hub, desktop, light | `05_hub_desktop_light.png` |
| 6 | Set up your hub, phone, light | `06_hub_phone_light.png` |
| 7 | Set up your hub, desktop, dark | `07_hub_desktop_dark.png` |
| 8 | Set up your hub, phone, dark | `08_hub_phone_dark.png` |
| 9 | Privacy, desktop, light | `09_privacy_desktop_light.png` |
| 10 | Privacy, phone, light | `10_privacy_phone_light.png` |
| 11 | Privacy, desktop, dark | `11_privacy_desktop_dark.png` |
| 12 | Privacy, phone, dark | `12_privacy_phone_dark.png` |
| 13 | Terms, desktop, light | `13_terms_desktop_light.png` |
| 14 | Terms, phone, light | `14_terms_phone_light.png` |
| 15 | Terms, desktop, dark | `15_terms_desktop_dark.png` |
| 16 | Terms, phone, dark | `16_terms_phone_dark.png` |
| 17 | Support, desktop, light | `17_support_desktop_light.png` |
| 18 | Support, phone, light | `18_support_phone_light.png` |
| 19 | Support, desktop, dark | `19_support_desktop_dark.png` |
| 20 | Support, phone, dark | `20_support_phone_dark.png` |
| 21 | 404, desktop, light | `21_404_desktop_light.png` |
| 22 | 404, phone, light | `22_404_phone_light.png` |
| 23 | 404, desktop, dark | `23_404_desktop_dark.png` |
| 24 | 404, phone, dark | `24_404_phone_dark.png` |

## Checked

- The build has no script (`grep -c '<script' dist/hub.html`: 0), and
  `sitemap.xml` lists `https://mycamstead.com/hub`; its canonical and Open
  Graph URL are `https://mycamstead.com/hub`.
- At 390 px, the long commands and paths sit in their own blocks and wrap
  inside them; short commands never break mid-word. The nav keeps its
  three links (a fourth wrapped at 390 px), so `/hub` is in the footer.
- Every step was checked against the code: the app's words (Phone only,
  Settings → This phone → Use as hub, Battery, Hub → Invite, Pair hub), the
  hub's commands, data folders, firewall prompts and ports (README "Run
  the hub", `hub/docker-compose.yml`, `hub/agent-notes/platforms.md`).

## Not checked

- The page on mycamstead.com (not deployed).
- The steps on a Raspberry Pi: the hub hasn't run on one yet; the page
  only says a Pi needs a 64-bit system.
