import { Fragment, useEffect, useMemo, useState } from 'react';
import { errorText, native } from '../services/Desktop';
import { changedSpan, collapse, counts, sideBySide, type Row } from '../services/Diff';

type Versions = { before: string | null; after: string | null; binary: boolean; too_big: boolean };

/** Alterações de um arquivo ainda sem commit, lado a lado: à esquerda o último commit, à direita
 * o arquivo agora. Removido em vermelho, adicionado em verde; numa linha alterada, o trecho que
 * mudou fica mais forte. Trechos iguais longos ficam recolhidos. `revision` recarrega. */
export default function AthenaDiff({ root, path, revision }: { root: string; path: string; revision: number }) {
  const [versions, setVersions] = useState<Versions | null>(null);
  const [error, setError] = useState('');
  const [opened, setOpened] = useState<Set<number>>(new Set());
  // Edição direta na coluna "Agora" (pedido do usuário, 12/12/2026): uma linha por vez.
  const [editing, setEditing] = useState<{ n: number; original: string; text: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [local, setLocal] = useState(0);
  useEffect(() => {
    let live = true;
    native<Versions>('athena_git_diff', { root, path }).then(v => { if (live) { setError(''); setVersions(v); setOpened(new Set()); } }).catch(e => { if (live) setError(errorText(e)); });
    return () => { live = false; };
  }, [root, path, revision, local]);
  const rows = useMemo(() => versions && !versions.binary && !versions.too_big ? sideBySide(versions.before, versions.after) : [], [versions]);
  const shown = useMemo(() => collapse(rows), [rows]);
  const total = counts(rows);

  if (error && !versions) return <div className="note-scroll"><p role="alert" className="app-error">{error}</p></div>;
  if (!versions) return <div className="note-scroll" aria-busy="true" />;
  const state = versions.before === null && versions.after === null ? 'Sem alterações neste arquivo.'
    : versions.binary ? 'Este arquivo não é texto (imagem, PDF…): não dá para comparar linha a linha.'
    : versions.too_big ? 'Arquivo grande demais para comparar aqui.'
    : !rows.some(r => r.kind !== 'same') ? 'O conteúdo é igual ao do último commit.' : '';
  const editable = versions.after !== null && !versions.binary && !versions.too_big;
  async function save() {
    if (!editing || saving) return;
    if (editing.text === editing.original) { setEditing(null); return; }
    setSaving(true);
    try {
      // Relê a nota agora: só troca a linha se ela ainda for a que estava na tela.
      const atual = await native<{ content: string; modified: number }>('athena_read', { root, path });
      const quebra = atual.content.includes('\r\n') ? '\r\n' : '\n';
      const linhas = atual.content.split(/\r?\n/);
      if (linhas[editing.n - 1] !== editing.original) throw new Error('A nota mudou enquanto você editava. Recarreguei a comparação; edite de novo.');
      linhas.splice(editing.n - 1, 1, ...editing.text.split(/\r?\n/));
      await native('athena_write', { root, path, content: linhas.join(quebra), expected: atual.modified });
      setEditing(null); setError('');
    } catch (e) { setError(errorText(e)); setEditing(null); }
    finally { setSaving(false); setLocal(x => x + 1); }
  }
  const cell = (side: 'left' | 'right', r: Row) => {
    const s = r[side];
    if (!s) return <><span className="diff-n" /><span className="diff-text empty" /></>;
    if (side === 'right' && editable && editing?.n === s.n) {
      return <><span className="diff-n">{s.n}</span><textarea className="diff-text diff-edit" autoFocus aria-label={`Editar a linha ${s.n}`} disabled={saving}
        rows={Math.max(1, Math.ceil(editing.text.length / 70))} value={editing.text}
        onChange={e => setEditing({ ...editing, text: e.target.value })} onBlur={() => void save()}
        onKeyDown={e => { if (e.key === 'Escape') { e.preventDefault(); setEditing(null); } else if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); void save(); } }} /></>;
    }
    let text: React.ReactNode = s.text || ' ';
    if (r.kind === 'changed' && r.left && r.right) {
      const span = changedSpan(r.left.text, r.right.text);
      const end = side === 'left' ? span.beforeEnd : span.afterEnd;
      if (end > span.start) text = <>{s.text.slice(0, span.start)}<mark>{s.text.slice(span.start, end)}</mark>{s.text.slice(end)}</>;
    }
    if (side === 'right' && editable) {
      return <><span className="diff-n">{s.n}</span><span className="diff-text diff-editable" role="button" tabIndex={0} title="Clique para editar esta linha"
        onClick={() => setEditing({ n: s.n, original: s.text, text: s.text })}
        onKeyDown={e => { if (e.key === 'Enter') { e.preventDefault(); setEditing({ n: s.n, original: s.text, text: s.text }); } }}>{text}</span></>;
    }
    return <><span className="diff-n">{s.n}</span><span className="diff-text">{text}</span></>;
  };
  return <div className="note-scroll athena-diff">
    <header className="diff-head">
      <h2>{path}</h2>
      <p>
        {versions.before === null ? 'Arquivo novo' : versions.after === null ? 'Arquivo apagado' : 'Alterado desde o último commit'}
        {rows.length > 0 && <> · <span className="diff-del">−{total.removed}</span> <span className="diff-add">+{total.added}</span></>}
      </p>
      {error && <p role="alert" className="app-error">{error}</p>}
      {editable && !state && <p className="panel-muted">Clique numa linha de “Agora” para editá-la: Enter salva, Shift+Enter quebra a linha, Esc cancela.</p>}
    </header>
    {state ? <p className="panel-muted">{state}</p> : <div className="diff-grid" role="table" aria-label={`Alterações de ${path}`}>
      <div className="diff-row diff-titles" role="row"><span role="columnheader">Último commit</span><span role="columnheader">Agora</span></div>
      {shown.map((item, i) => item.kind === 'gap'
        ? opened.has(i)
          ? <Fragment key={i}>{item.rows.map((r, k) => <div key={k} className="diff-row same" role="row">{cell('left', r)}{cell('right', r)}</div>)}</Fragment>
          : <button key={i} type="button" className="diff-gap" onClick={() => setOpened(prev => new Set(prev).add(i))}>{item.rows.length} linhas iguais · mostrar</button>
        : <div key={i} className={`diff-row ${item.kind}`} role="row">{cell('left', item)}{cell('right', item)}</div>)}
    </div>}
  </div>;
}
