import { defineConfig, type Plugin } from 'vite';
import { resolve, relative, join } from 'node:path';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { SITE, SITE_NAME, checkMedia, footer, head, nav } from './lib/layout.ts';

// Each page supplies its own <title>, description and canonical URL; the
// shared head, nav, footer and the Open Graph tags come from here, so they
// never drift. Pages are served without .html (scripts/deploy.sh).
// Pages marked noindex (the 404, Stripe's /plus/done and /plus/canceled)
// stay out of the sitemap.
const SKIP_DIRS = new Set(['node_modules', 'dist', 'public', 'lib', 'media', 'src', 'scripts']);
const root = import.meta.dirname;

/** Every *.html under the project root, as root-relative paths. */
function findPages(dir = root): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    if (name.startsWith('.') || SKIP_DIRS.has(name)) continue;
    const full = join(dir, name);
    if (statSync(full).isDirectory()) out.push(...findPages(full));
    else if (name.endsWith('.html')) out.push(relative(root, full));
  }
  return out.sort();
}

/** "privacy.html" -> "/privacy", "index.html" -> "/". */
function pageToPath(page: string): string {
  const noExt = page.replace(/\.html$/, '');
  return noExt === 'index' ? '/' : `/${noExt}`;
}

const escapeAttr = (s: string) => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;');

/** Last commit date of a file, or today when it isn't committed yet. */
function lastmod(file: string): string {
  try {
    const iso = execSync(`git log -1 --format=%cI -- "${file}"`, { cwd: root, stdio: ['ignore', 'pipe', 'ignore'] })
      .toString().trim();
    if (iso) return iso.slice(0, 10);
  } catch { /* not a git checkout */ }
  return new Date().toISOString().slice(0, 10);
}

function layout(): Plugin {
  return {
    name: 'camstead-layout',
    buildStart() {
      checkMedia(root);
    },
    transformIndexHtml: {
      order: 'pre',
      handler(html) {
        let out = html.replace(/<!--\s*@(head|nav|footer)\s*-->/g, (_, name: string) =>
          name === 'head' ? head() : name === 'nav' ? nav() : footer());
        const pick = (re: RegExp) => out.match(re)?.[1];
        const title = pick(/<title>([^<]*)<\/title>/);
        const description = pick(/<meta name="description" content="([^"]*)"/);
        const canonical = pick(/<link rel="canonical" href="([^"]*)"/);
        const image = `${SITE}/img/og.png`;
        const tags = [
          '<meta property="og:type" content="website" />',
          `<meta property="og:site_name" content="${SITE_NAME}" />`,
          title && `<meta property="og:title" content="${escapeAttr(title)}" />`,
          description && `<meta property="og:description" content="${escapeAttr(description)}" />`,
          canonical && `<meta property="og:url" content="${canonical}" />`,
          `<meta property="og:image" content="${image}" />`,
          '<meta property="og:image:width" content="1200" />',
          '<meta property="og:image:height" content="630" />',
          '<meta property="og:image:alt" content="Camstead: your cameras, your home" />',
          '<meta name="twitter:card" content="summary_large_image" />',
        ].filter(Boolean).join('\n  ');
        return out.replace('</head>', `  ${tags}\n</head>`);
      },
    },
  };
}

/** The page asks search engines not to index it. */
const noindex = (page: string) =>
  /<meta name="robots" content="[^"]*noindex/.test(readFileSync(join(root, page), 'utf8'));

/** sitemap.xml with every page but the noindex ones, emitted into the build. */
function sitemap(pages: string[]): Plugin {
  return {
    name: 'camstead-sitemap',
    apply: 'build',
    generateBundle() {
      const urls = pages
        .filter((p) => !noindex(p))
        .map((p) => ({ path: pageToPath(p), mod: lastmod(p) }))
        .map((e) => `  <url>\n    <loc>${e.path === '/' ? `${SITE}/` : SITE + e.path}</loc>\n    <lastmod>${e.mod}</lastmod>\n  </url>`)
        .join('\n');
      this.emitFile({ type: 'asset', fileName: 'sitemap.xml', source:
        `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls}\n</urlset>\n` });
    },
  };
}

const pages = findPages();

export default defineConfig({
  root: '.',
  plugins: [layout(), sitemap(pages)],
  build: {
    outDir: 'dist',
    assetsInlineLimit: 2048,
    rollupOptions: {
      input: Object.fromEntries(pages.map((p) => [p.replace(/\.html$/, '').replace(/\//g, '-'), resolve(root, p)])),
    },
  },
});
