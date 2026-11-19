// Prints the gzipped size of the JS the first screen loads (index.html's entry and what it imports statically),
// and of every chunk; fails over the budget (docs/proposal-ui.md 3.1: 150 KB gzipped).
import { readFileSync, readdirSync, existsSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { join } from 'node:path';

const dist = new URL('../dist/', import.meta.url).pathname;
if (!existsSync(join(dist, '.gitkeep'))) writeFileSync(join(dist, '.gitkeep'), '');
const BUDGET = 150 * 1024;
const html = readFileSync(join(dist, 'index.html'), 'utf8');
const assets = join(dist, 'assets');
const gz = (f) => gzipSync(readFileSync(join(assets, f))).length;
const entry = [...html.matchAll(/assets\/([^"']+\.js)/g)].map((m) => m[1]);
const seen = new Set();
const walk = (f) => {
  if (seen.has(f)) return;
  seen.add(f);
  const src = readFileSync(join(assets, f), 'utf8');
  // Static imports only: `import ... from "./x.js"` and `import "./x.js"`, not `import("./x.js")`.
  for (const m of src.matchAll(/(?:^|[;}\s])import\s*(?:[^'"()]*?from\s*)?["']\.\/([^"']+\.js)["']/g)) walk(m[1]);
};
entry.forEach(walk);
const first = [...seen].reduce((n, f) => n + gz(f), 0);
const kb = (n) => (n / 1024).toFixed(1) + ' KB';
const all = readdirSync(assets).filter((f) => f.endsWith('.js')).map((f) => [f, gz(f)]).sort((a, b) => b[1] - a[1]);
console.log('\nJS, gzipped:');
for (const [f, n] of all) console.log('  ' + (seen.has(f) ? '* ' : '  ') + f.padEnd(44) + kb(n));
console.log(`First screen (*): ${kb(first)} of ${kb(BUDGET)}`);
if (first > BUDGET) { console.error('Over the budget.'); process.exit(1); }
