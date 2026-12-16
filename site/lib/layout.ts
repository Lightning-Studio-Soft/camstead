// The parts every page shares: <head> basics, the nav and the footer.
// Pages write <!-- @head -->, <!-- @nav --> and <!-- @footer -->, and
// vite.config.ts expands them at build time (no JavaScript on the site).

import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

export const SITE = 'https://mycamstead.com';
export const SITE_NAME = 'Camstead';
export const COMPANY = 'Lightning Studio LLC';
export const SUPPORT_EMAIL = 'support@mycamstead.com';

// Built by `make media` (scripts/media.sh). The build stops without them
// rather than ship pages with missing pictures or fonts.
const MEDIA = [
  ...['live', 'cameras', 'home-away'].flatMap((n) => [`media/${n}.webp`, `media/${n}-night.webp`]),
  'public/img/og.png',
  'public/img/apple-touch-icon.png',
  'public/fonts/jakarta.woff2',
  'public/fonts/inter.woff2',
];

export function checkMedia(root: string): void {
  const missing = MEDIA.filter((f) => !existsSync(join(root, f)));
  if (missing.length) {
    throw new Error(`missing ${missing.join(', ')}: run \`make media\` in site/ first`);
  }
}

// The app icon's mark (public/favicon.svg, traced from app/assets/icon/glyph.png),
// in the theme's colors so it follows dark mode.
const LOGO = readFileSync(join(import.meta.dirname, '..', 'public', 'favicon.svg'), 'utf8')
  .trim()
  .replace('<svg ', '<svg aria-hidden="true" ')
  .replace('fill="#0B7A72"', 'fill="var(--primary)"')
  .replace('fill="#fff"', 'fill="var(--on-primary)"');

export function head(): string {
  return [
    '<meta charset="UTF-8" />',
    '<meta name="viewport" content="width=device-width, initial-scale=1" />',
    '<meta name="color-scheme" content="light dark" />',
    '<meta name="theme-color" content="#F3F7F6" media="(prefers-color-scheme: light)" />',
    '<meta name="theme-color" content="#0A1413" media="(prefers-color-scheme: dark)" />',
    '<link rel="icon" href="/favicon.svg" type="image/svg+xml" />',
    '<link rel="apple-touch-icon" href="/img/apple-touch-icon.png" />',
    '<link rel="preload" href="/fonts/jakarta.woff2" as="font" type="font/woff2" crossorigin />',
    '<link rel="preload" href="/fonts/inter.woff2" as="font" type="font/woff2" crossorigin />',
    '<link rel="stylesheet" href="/src/main.css" />',
  ].join('\n  ');
}

export function nav(): string {
  return `<header class="nav">
    <div class="container nav-row">
      <a class="brand" href="/">${LOGO}<span>Camstead</span></a>
      <nav aria-label="Main">
        <a href="/#how">How it works</a>
        <a href="/#faq">Questions</a>
        <a href="/download">Download</a>
        <a href="/support">Support</a>
      </nav>
    </div>
  </header>`;
}

export function footer(): string {
  const year = new Date().getFullYear();
  return `<footer class="footer">
    <div class="container footer-row">
      <a class="brand" href="/">${LOGO}<span>Camstead</span></a>
      <nav aria-label="Legal and help">
        <a href="/download">Download</a>
        <a href="/hub">Set up a hub</a>
        <a href="/plus">Plus</a>
        <a href="/support">Support</a>
        <a href="/privacy">Privacy</a>
        <a href="/terms">Terms</a>
      </nav>
      <p class="fine">&copy; ${year} ${COMPANY}</p>
    </div>
  </footer>`;
}
