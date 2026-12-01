/** Ctrl+X sem seleção recorta a linha inteira (como no VS Code e no Obsidian). O CodeMirror faria
 * isso pelo evento de recortar do navegador, mas o WebKitGTK não dispara o evento quando nada está
 * selecionado; aqui o atalho faz o recorte. Com texto selecionado, fica o recorte normal. */
import { Prec, type ChangeSpec, type EditorState, type Extension, type TransactionSpec } from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';

/** Linhas sob os cursores (só quando nada está selecionado): o texto copiado (com a quebra de linha
 * no fim) e a mudança que tira as linhas. `null` com alguma seleção. */
export function lineCut(state: EditorState): { text: string; spec: TransactionSpec } | null {
  if (state.selection.ranges.some(r => !r.empty)) return null;
  const doc = state.doc;
  const lines: { number: number; from: number; to: number; text: string }[] = [];
  let upto = -1;
  for (const range of state.selection.ranges) {
    const line = doc.lineAt(range.from);
    if (line.number > upto) lines.push(line);
    upto = line.number;
  }
  const changes: ChangeSpec[] = lines.map(line => line.number < doc.lines ? { from: line.from, to: line.to + 1 }
    // Última linha: leva a quebra de antes, para não sobrar uma linha vazia no fim.
    : { from: line.number > 1 ? line.from - 1 : line.from, to: line.to });
  return { text: lines.map(l => l.text).join(state.lineBreak) + state.lineBreak, spec: { changes, scrollIntoView: true, userEvent: 'delete.cut' } };
}

/** Colar uma linha recortada assim, sem seleção: entra inteira acima da linha do cursor. */
export function linePaste(state: EditorState, text: string): TransactionSpec | null {
  if (state.selection.ranges.some(r => !r.empty) || !text.endsWith(state.lineBreak)) return null;
  const starts = [...new Set(state.selection.ranges.map(r => state.doc.lineAt(r.from).from))];
  return { changes: starts.map(from => ({ from, insert: text })), scrollIntoView: true, userEvent: 'input.paste' };
}

/** Copia o texto; `false` se o sistema não deixou (aí a linha não sai). */
async function writeClipboard(text: string) {
  try { await navigator.clipboard.writeText(text); return true; } catch { return false; }
}

let lastLineCut: string | null = null;

/** Atalho Ctrl+X (linha inteira sem seleção) e a colagem dessa linha acima da do cursor. */
export const lineCutKeys: Extension = [
  Prec.high(keymap.of([{
    key: 'Mod-x',
    run: view => {
      if (view.state.readOnly) return false;
      const cut = lineCut(view.state);
      if (!cut) return false;
      // A linha só sai depois de copiada: se a cópia falhar, nada se perde.
      const before = view.state;
      void writeClipboard(cut.text).then(copied => {
        if (!copied) return;
        lastLineCut = cut.text;
        // Se o texto mudou nesse meio-tempo, recorta de novo a partir do que está na tela.
        const now = view.state === before ? cut : lineCut(view.state);
        if (now && now.text === cut.text) view.dispatch(now.spec);
      });
      return true;
    },
  }])),
  EditorView.domEventHandlers({
    paste(event, view) {
      const text = event.clipboardData?.getData('text/plain');
      if (view.state.readOnly || !text || text !== lastLineCut) return false;
      const spec = linePaste(view.state, text);
      if (!spec) return false;
      event.preventDefault();
      view.dispatch(spec);
      return true;
    },
  }),
];
