import test from 'node:test';
import assert from 'node:assert/strict';
import { changedSpan, collapse, counts, diffLines, sideBySide } from '../src/services/Diff.ts';

test('diferença mínima entre as linhas', () => {
  const ops = diffLines(['a', 'b', 'c'], ['a', 'x', 'c', 'd']).map(o => o.op);
  assert.deepEqual(ops.filter(o => o === 'same').length, 2);
  assert.equal(ops.filter(o => o === 'del').length, 1);
  assert.equal(ops.filter(o => o === 'add').length, 2);
  assert.deepEqual(diffLines([], []), []);
});

test('lado a lado: alterada, removida, adicionada e igual, com os números de cada lado', () => {
  const rows = sideBySide('título\nAdam chega\nfim\nvelha\n', 'título\nAdam e Kael chegam\nfim\nnova 1\nnova 2\n');
  assert.deepEqual(rows.map(r => r.kind), ['same', 'changed', 'same', 'changed', 'added']);
  assert.deepEqual(rows[1].left, { n: 2, text: 'Adam chega' });
  assert.deepEqual(rows[1].right, { n: 2, text: 'Adam e Kael chegam' });
  assert.deepEqual(rows[4].right, { n: 5, text: 'nova 2' });
  assert.deepEqual(counts(rows), { removed: 2, added: 3 });
});

test('arquivo novo e apagado', () => {
  assert.deepEqual(sideBySide(null, 'a\nb').map(r => r.kind), ['added', 'added']);
  assert.deepEqual(sideBySide('a\r\nb\r\n', null).map(r => r.kind), ['removed', 'removed']);
});

test('trechos iguais longos ficam recolhidos, com contexto em volta', () => {
  const before = Array.from({ length: 20 }, (_, i) => `l${i}`).join('\n');
  const after = before.replace('l10', 'L10');
  const shown = collapse(sideBySide(before, after), 3);
  assert.deepEqual(shown.map(r => r.kind), ['gap', 'same', 'same', 'same', 'changed', 'same', 'same', 'same', 'gap']);
  assert.equal(shown[0].rows.length, 7);
  // Igual nenhum escondido sozinho (uma linha só não vira "1 linha igual").
  assert.ok(collapse(sideBySide('a\nb\nc\nd\ne', 'a\nb\nc\nd\nE'), 3).every(r => r.kind !== 'gap'));
});

test('trecho que mudou numa linha alterada', () => {
  assert.deepEqual(changedSpan('Adam chega', 'Adam e Kael chegam'), { start: 5, beforeEnd: 10, afterEnd: 18 });
  assert.deepEqual(changedSpan('o Kael dorme', 'o Boreas dorme'), { start: 2, beforeEnd: 6, afterEnd: 8 });
});

test('inserção longa entre linhas iguais preserva o índice de cada lado', () => {
  const middle = Array.from({ length: 5000 }, (_, i) => String(i));
  const ops = diffLines(['início', 'fim'], ['início', ...middle, 'fim']);
  assert.equal(ops.length, 5002);
  assert.deepEqual(ops[0], { op: 'same', a: 0, b: 0 });
  assert.deepEqual(ops[5000], { op: 'add', b: 5000 });
  assert.deepEqual(ops[5001], { op: 'same', a: 1, b: 5001 });
});

test('arquivos grandes e muito diferentes não travam a comparação', () => {
  const antes = Array.from({ length: 20000 }, (_, i) => `a${i}`);
  const depois = Array.from({ length: 20000 }, (_, i) => `b${i}`);
  const t = performance.now();
  const passos = diffLines(antes, depois);
  assert.ok(performance.now() - t < 2000, 'sem o rastro do Myers');
  assert.equal(passos.filter(p => p.op === 'del').length, 20000);
  assert.equal(passos.filter(p => p.op === 'add').length, 20000);
});
