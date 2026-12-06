import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

// Todo comando chamado pela interface (`native('nome', …)`) precisa estar registrado no núcleo.
test('comandos chamados pela interface existem no núcleo', () => {
  const lib = readFileSync(new URL('../src-tauri/src/lib.rs', import.meta.url), 'utf8');
  const registered = new Set([...lib.matchAll(/::(\w+)\s*(?=,|$)/gm)].map(m => m[1]));
  const files = [];
  const walk = dir => { for (const name of readdirSync(dir)) { const path = join(dir, name); if (statSync(path).isDirectory()) walk(path); else if (/\.tsx?$/.test(name)) files.push(path); } };
  walk(new URL('../src', import.meta.url).pathname);
  const missing = [];
  for (const file of files) {
    for (const m of readFileSync(file, 'utf8').matchAll(/native(?:<[^>]*>)?\(\s*'([a-z_0-9]+)'/g)) if (!registered.has(m[1])) missing.push(`${m[1]} (${file.split('/src/')[1]})`);
  }
  assert.deepEqual(missing, []);
});
