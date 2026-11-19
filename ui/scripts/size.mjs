// Prints the gzipped JS each first screen loads, and fails over the budgets (docs/proposal-ui.md 3.1): the
// signed-in app ≤ 150 KB, the guest page ≤ 40 KB. A first screen is index.html's entry, the app's or the guest's
// chunk (main.ts imports one or the other), and everything those import statically.
import { readFileSync, readdirSync, existsSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { join } from 'node:path';

const dist = new URL('../dist/', import.meta.url).pathname;
if (!existsSync(join(dist, '.gitkeep'))) writeFileSync(join(dist, '.gitkeep'), '');
const html = readFileSync(join(dist, 'index.html'), 'utf8');
const assets = join(dist, 'assets');
const files = readdirSync(assets).filter((f) => f.endsWith('.js'));
const gz = (f) => gzipSync(readFileSync(join(assets, f))).length;
const kb = (n) => (n / 1024).toFixed(1) + ' KB';

function closure(roots) {
  const seen = new Set();
  const walk = (f) => {
    if (seen.has(f) || !existsSync(join(assets, f))) return;
    seen.add(f);
    const src = readFileSync(join(assets, f), 'utf8');
    // Static imports only: `import ... from "./x.js"` and `import "./x.js"`, not `import("./x.js")`.
    for (const m of src.matchAll(/(?:^|[;}\s])import\s*(?:[^'"()]*?from\s*)?["']\.\/([^"']+\.js)["']/g)) walk(m[1]);
  };
  roots.forEach(walk);
  return seen;
}

const entry = [...html.matchAll(/assets\/([^"']+\.js)/g)].map((m) => m[1]);
const chunk = (name) => files.filter((f) => new RegExp('^' + name + '-[^.]+\\.js$').test(f));
const screens = [
  ['app', closure([...entry, ...chunk('app')]), 150 * 1024],
  ['guest', closure([...entry, ...chunk('guest')]), 40 * 1024],
];

console.log('\nJS, gzipped:');
for (const f of files.map((f) => [f, gz(f)]).sort((a, b) => b[1] - a[1])) {
  const tags = screens.filter(([, set]) => set.has(f[0])).map(([n]) => n).join(',');
  console.log('  ' + f[0].padEnd(44) + kb(f[1]).padStart(9) + (tags ? '  ' + tags : ''));
}
let over = false;
for (const [name, set, budget] of screens) {
  const total = [...set].reduce((n, f) => n + gz(f), 0);
  console.log(`First screen, ${name}: ${kb(total)} of ${kb(budget)}`);
  if (total > budget) over = true;
}
if (over) {
  console.error('Over the budget.');
  process.exit(1);
}
