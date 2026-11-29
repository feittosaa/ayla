import test from 'node:test';
import assert from 'node:assert/strict';
import { EditorSelection, EditorState } from '@codemirror/state';
import { lineCut, linePaste } from '../src/services/LineCut.ts';

const at = (doc, ...cursors) => EditorState.create({ doc, selection: EditorSelection.create(cursors.map(c => typeof c === 'number' ? EditorSelection.cursor(c) : EditorSelection.range(c[0], c[1]))), extensions: EditorState.allowMultipleSelections.of(true) });
const run = (state, spec) => state.update(spec).state;

test('Ctrl+X sem seleção recorta a linha inteira do cursor, com a quebra', () => {
  const s = at('um\ndois\ntrês', 5);
  const cut = lineCut(s);
  assert.equal(cut.text, 'dois\n');
  const after = run(s, cut.spec);
  assert.equal(after.doc.toString(), 'um\ntrês');
  assert.equal(after.doc.lineAt(after.selection.main.head).text, 'três', 'o cursor fica na linha de baixo');
});

test('última linha leva a quebra de antes; linha única fica vazia', () => {
  assert.equal(run(at('um\ndois', 5), lineCut(at('um\ndois', 5)).spec).doc.toString(), 'um');
  assert.equal(run(at('só', 1), lineCut(at('só', 1)).spec).doc.toString(), '');
});

test('com texto selecionado fica o recorte normal; vários cursores recortam cada linha uma vez', () => {
  assert.equal(lineCut(at('um dois', [0, 2])), null);
  const s = at('a\nb\nc\nd', 0, 1, 4);
  const cut = lineCut(s);
  assert.equal(cut.text, 'a\nc\n');
  assert.equal(run(s, cut.spec).doc.toString(), 'b\nd');
});

test('colar a linha recortada sem seleção entra inteira acima da linha do cursor', () => {
  const s = at('um\ntrês', 5);
  assert.equal(run(s, linePaste(s, 'dois\n')).doc.toString(), 'um\ndois\ntrês');
  assert.equal(linePaste(at('um', [0, 1]), 'x\n'), null, 'com seleção, colagem normal');
  assert.equal(linePaste(at('um', 1), 'x'), null, 'texto sem quebra no fim: colagem normal');
});
