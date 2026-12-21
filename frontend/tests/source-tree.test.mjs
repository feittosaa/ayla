import test from 'node:test';
import assert from 'node:assert/strict';
import { sourceTree } from '../src/services/SourceTree.ts';

const shape = nodes => nodes.map(n => [n.label, !!n.item, shape(n.children)]);

test('pastas da Iris aninhadas pela raiz e pelo caminho', () => {
  const tree = sourceTree([
    { kind: 'folder', root: 'r1', path: '', name: 'Pictures' },
    { kind: 'folder', root: 'r1', path: 'TCC/Seminario', name: 'Pictures / TCC/Seminario' },
    { kind: 'folder', root: 'r1', path: 'TCC', name: 'Pictures / TCC' },
    { kind: 'folder', root: 'r1', path: 'Cyberpunk 2077', name: 'Pictures / Cyberpunk 2077' },
    { kind: 'image', root: 'r1', path: 'r1|TCC/foto.png', name: 'foto.png' },
  ]);
  assert.deepEqual(shape(tree), [['Pictures', true, [
    ['Cyberpunk 2077', true, []],
    ['TCC', true, [['Seminario', true, []], ['foto.png', true, []]]],
  ]]]);
});

test('notas da Athena criam pastas de passagem, sem conexão própria', () => {
  const tree = sourceTree([
    { kind: 'note', root: 'v', path: 'rpg/b.md', name: 'Cofre / rpg/b.md' },
    { kind: 'vault', root: 'v', path: '', name: 'Cofre' },
    { kind: 'note', root: 'v', path: 'a.md', name: 'Cofre / a.md' },
  ]);
  assert.deepEqual(shape(tree), [['Cofre', true, [['rpg', false, [['b.md', true, []]]], ['a.md', true, []]]]]);
});

test('bases do catálogo ficam planas, em ordem alfabética', () => {
  const tree = sourceTree([
    { kind: 'catalog', root: 'z', path: '', name: 'Zeta' },
    { kind: 'catalog', root: 'a', path: '', name: 'alfa' },
  ]);
  assert.deepEqual(shape(tree), [['alfa', true, []], ['Zeta', true, []]]);
});
