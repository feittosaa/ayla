import { useCallback, useEffect, useRef, useState } from 'react';
import { MergeView } from '@codemirror/merge';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { EditorState, Transaction } from '@codemirror/state';
import { EditorView, drawSelection, keymap, lineNumbers } from '@codemirror/view';
import { errorText, native } from '../services/Desktop';
import { counts, sideBySide } from '../services/Diff';

type Versions = { before: string | null; after: string | null; binary: boolean; too_big: boolean };
type Disk = { content: string; modified: number };

/** Alterações de um arquivo ainda sem commit, lado a lado (como no VS Code): à esquerda o último
 * commit, só leitura; à direita o arquivo agora, editável direto como uma nota (pedido do usuário,
 * 17/12/2026), salvo sozinho. A comparação se refaz enquanto se digita; trechos iguais longos ficam
 * recolhidos. `revision` recarrega quando nada estiver por salvar. */
export default function AthenaDiff({ root, path, revision, onSaved }: { root: string; path: string; revision: number; onSaved?: () => void }) {
  const [versions, setVersions] = useState<Versions | null>(null);
  const [now, setNow] = useState('');
  const [error, setError] = useState('');
  const [status, setStatus] = useState('');
  const host = useRef<HTMLDivElement>(null);
  const merge = useRef<MergeView | null>(null);
  const stamp = useRef<number | null>(null);
  const dirty = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const saving = useRef<Promise<void> | null>(null);
  const saved = useRef(onSaved);
  useEffect(() => { saved.current = onSaved; });

  const load = useCallback(async () => {
    const v = await native<Versions>('athena_git_diff', { root, path });
    let disk: Disk | null = null;
    if (v.after !== null && !v.binary && !v.too_big) disk = await native<Disk>('athena_read', { root, path });
    return { v, disk };
  }, [root, path]);

  /** Grava o lado direito. `closing` traz o texto final quando o editor já foi desmontado. */
  const save = useCallback(async (closing?: string) => {
    while (saving.current) await saving.current;
    const view = merge.current?.b;
    if (!dirty.current || (!view && closing === undefined)) return;
    const text = closing ?? view!.state.doc.toString();
    const write = (async () => {
      try {
        stamp.current = await native<number>('athena_write', { root, path, content: text, expected: stamp.current });
        if (!view || view.state.doc.toString() === text) { dirty.current = false; setStatus('Salva'); }
        setNow(text); setError(''); saved.current?.();
      } catch (e) {
        // Mudou fora daqui (outra aba, outro programa): mostra o aviso e volta ao que está no disco.
        dirty.current = false; setError(errorText(e));
        try { const { disk } = await load(); if (disk && view) { stamp.current = disk.modified; replace(view, disk.content); setNow(disk.content); } } catch { /* o aviso já está na tela */ }
      }
    })();
    saving.current = write;
    try { await write; } finally { saving.current = null; }
  }, [root, path, load]);
  const flush = useCallback(async () => {
    if (timer.current) { clearTimeout(timer.current); timer.current = null; }
    await save();
  }, [save]);

  // Carrega (e recarrega por `revision`) sem atropelar o que ainda está sendo digitado.
  useEffect(() => {
    if (dirty.current) return;
    let live = true;
    load().then(({ v, disk }) => {
      if (!live || dirty.current) return;
      setError(''); setVersions(v);
      stamp.current = disk?.modified ?? null;
      setNow(disk?.content ?? v.after ?? '');
      const m = merge.current;
      if (m && disk) {
        if (m.a.state.doc.toString() !== (v.before ?? '')) replace(m.a, v.before ?? '');
        if (m.b.state.doc.toString() !== disk.content) replace(m.b, disk.content);
      }
    }).catch(e => { if (live) setError(errorText(e)); });
    return () => { live = false; };
  }, [load, revision]);

  const text = versions && !versions.binary && !versions.too_big;
  const editable = !!text && versions.after !== null;
  // Monta o editor uma vez por arquivo, quando a primeira leitura chega.
  useEffect(() => {
    if (!text || !host.current || merge.current) return;
    const common = [lineNumbers(), EditorView.lineWrapping, drawSelection(), EditorView.contentAttributes.of({ spellcheck: 'false' })];
    merge.current = new MergeView({
      parent: host.current,
      a: { doc: versions.before ?? '', extensions: [common, EditorState.readOnly.of(true), EditorView.editable.of(false)] },
      b: {
        doc: now,
        extensions: editable
          ? [common, history(), keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
            EditorView.updateListener.of(u => {
              if (!u.docChanged || !u.transactions.some(t => t.isUserEvent('input') || t.isUserEvent('delete') || t.isUserEvent('undo') || t.isUserEvent('redo') || t.isUserEvent('move'))) return;
              dirty.current = true; setStatus('Salvando…');
              if (timer.current) clearTimeout(timer.current);
              timer.current = setTimeout(() => void save(), 700);
            }),
            EditorView.domEventHandlers({ blur: () => { void flush(); } })]
          : [common, EditorState.readOnly.of(true), EditorView.editable.of(false)],
      },
      gutter: true,
      highlightChanges: true,
      collapseUnchanged: { margin: 3, minSize: 6 },
    });
  }, [text, editable, versions, now, save, flush]);
  // Ao fechar a aba, salva o pendente e desmonta o editor.
  useEffect(() => () => {
    if (timer.current) { clearTimeout(timer.current); timer.current = null; }
    const m = merge.current; merge.current = null;
    const last = m?.b.state.doc.toString();
    m?.destroy();
    if (last !== undefined) void save(last);
  }, [save]);

  if (error && !versions) return <div className="note-scroll"><p role="alert" className="app-error">{error}</p></div>;
  if (!versions) return <div className="note-scroll" aria-busy="true" />;
  const rows = text ? sideBySide(versions.before, now) : [];
  const total = counts(rows);
  const state = versions.before === null && versions.after === null ? 'Sem alterações neste arquivo.'
    : versions.binary ? 'Este arquivo não é texto (imagem, PDF…): não dá para comparar linha a linha.'
    : versions.too_big ? 'Arquivo grande demais para comparar aqui.'
    : !rows.some(r => r.kind !== 'same') ? 'O conteúdo é igual ao do último commit.' : '';
  return <div className="note-scroll athena-diff">
    <header className="diff-head">
      <h2>{path}</h2>
      <p>
        {versions.before === null ? 'Arquivo novo' : versions.after === null ? 'Arquivo apagado' : 'Alterado desde o último commit'}
        {rows.length > 0 && <> · <span className="diff-del">−{total.removed}</span> <span className="diff-add">+{total.added}</span></>}
        {status && <> · {status}</>}
      </p>
      {error && <p role="alert" className="app-error">{error}</p>}
      {state && <p className="panel-muted">{state}</p>}
    </header>
    {text && <div className="diff-grid" role="group" aria-label={`Alterações de ${path}`}>
      <div className="diff-titles"><span>Último commit</span><span>Agora{editable ? ' · editável' : ''}</span></div>
      <div ref={host} className="diff-merge" />
    </div>}
  </div>;
}

/** Troca o texto inteiro do editor sem entrar no desfazer nem disparar o salvamento. */
function replace(view: EditorView, doc: string) {
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: doc }, annotations: Transaction.addToHistory.of(false) });
}
