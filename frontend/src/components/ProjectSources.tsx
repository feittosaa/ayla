import { useCallback, useEffect, useState } from 'react';
import { native, errorText } from '../services/Desktop';
import BasesDialog from './BasesDialog';
import Confirm from './Confirm';
import { ChevronRightIcon } from './Icons';
import { sourceTree, type SourceNode } from '../services/SourceTree';

export type ProjectSource = { id: string; kind: string; root: string; path: string; name: string; origin?: string };
const labels: Record<string,string> = { folder: 'Pasta da Iris', image: 'Imagem da Iris', vault: 'Cofre da Athena', note: 'Nota da Athena', database: 'Base local', catalog: 'Base do catálogo' };
type Group = 'iris' | 'athena' | 'catalog';

export default function ProjectSources({ project, use, open, removed }: {
  project: string; use: (item: ProjectSource) => void; open: (item: ProjectSource) => void; removed: (id: string) => void;
}) {
  const [links, setLinks] = useState<ProjectSource[]>([]);
  const [group, setGroup] = useState<Group | null>(null);
  const [options, setOptions] = useState<ProjectSource[] | null>(null);
  const [query, setQuery] = useState('');
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [catalog, setCatalog] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const load = useCallback(() => native<ProjectSource[]>('project_links', { project }).then(setLinks), [project]);
  useEffect(() => { void load().catch(e => setError(errorText(e))); }, [load]);
  useEffect(() => {
    if (!group || catalog) return;
    let active = true;
    setOptions(null);
    void native<ProjectSource[]>('project_source_options', { project, group }).then(result => { if (active) setOptions(result); }, e => {
      if (active) { setError(errorText(e)); setOptions([]); }
    });
    return () => { active = false; };
  }, [group, project, catalog]);
  async function run(action: () => Promise<void>) {
    setBusy(true); setError('');
    try { await action(); await load(); } catch (e) { setError(errorText(e)); } finally { setBusy(false); }
  }
  const linkedTo = (item: ProjectSource) => links.some(s => s.kind === item.kind && s.root === item.root && s.path === item.path);
  const connect = (item: ProjectSource) => { const linked = linkedTo(item);
    return <button disabled={busy || linked} onClick={() => void run(() => native('project_link', { project, item }))}>{linked ? 'Conectada' : 'Conectar'}</button>; };
  /** No topo (e na lista filtrada), o tipo e de onde vem; dentro da árvore, só o nome. */
  const detail = (item: ProjectSource, depth: number) => depth > 0 ? null : <small>{item.origin ? `${labels[item.kind]} · ${item.origin}` : labels[item.kind]}</small>;
  /** Linha sem filhos (ou da lista filtrada, com o caminho completo). */
  const row = (item: ProjectSource, label: string, depth: number) => <div className="group-row" key={JSON.stringify([item.kind,item.root,item.path])} style={query ? undefined : { paddingLeft: `${33 + depth * 14}px` }}>
    <span className="row-text"><span>{label}</span>{detail(item, depth)}</span>{connect(item)}</div>;
  /** Nó da árvore: pastas começam fechadas; clicar abre e mostra o que há dentro. */
  const branch = (n: SourceNode<ProjectSource>, depth: number): React.ReactNode => {
    if (!n.children.length) return n.item ? <div role="treeitem" key={n.key}>{row(n.item, n.label, depth)}</div> : null;
    const open = expanded.has(n.key);
    const toggle = () => setExpanded(prev => { const next = new Set(prev); if (open) next.delete(n.key); else next.add(n.key); return next; });
    return <div role="treeitem" aria-expanded={open} key={n.key}>
      <div className="group-row source-folder" style={{ paddingLeft: `${12 + depth * 14}px` }} onClick={toggle}>
        <button type="button" className="source-toggle" onClick={e => { e.stopPropagation(); toggle(); }} aria-label={open ? `Fechar ${n.label}` : `Abrir ${n.label}`}>
          <span className={open ? 'tree-caret open' : 'tree-caret'}><ChevronRightIcon size={13} /></span>
          <span className="row-text"><span>{n.label}</span>{n.item && detail(n.item, depth)}</span>
        </button>
        {n.item && <span onClick={e => e.stopPropagation()}>{connect(n.item)}</span>}
      </div>
      {open && <div role="group">{n.children.map(c => branch(c, depth + 1))}</div>}
    </div>;
  };
  const matching = options?.filter(item => (item.name + ' ' + labels[item.kind]).toLowerCase().includes(query.toLowerCase()));
  return <section className="settings-group"><h2>Fontes do projeto</h2>
    <p className="row-hint">Escolha uma fonte para usar na próxima mensagem. A consulta acontece neste computador.</p>
    <div className="row-actions">{(['iris','athena','catalog'] as const).map(g => <button key={g} disabled={busy} aria-pressed={group === g}
      onClick={() => { setGroup(group === g ? null : g); setQuery(''); setExpanded(new Set()); }}>{g === 'iris' ? 'Conectar da Iris' : g === 'athena' ? 'Conectar da Athena' : 'Bases do catálogo'}</button>)}
      <button disabled={busy} onClick={() => void run(() => native('project_import_database', { project }))}>Importar CSV ou SQLite</button></div>
    {group && <div className="group-card"><div className="group-row stacked">
      <input type="search" aria-label="Filtrar fontes" placeholder="Filtrar fontes" value={query} onChange={e => setQuery(e.target.value)} />
      {group === 'catalog' && <button onClick={() => setCatalog(true)}>Instalar base do catálogo ou GitHub…</button>}
      {!options ? 'Carregando…' : !matching?.length ? 'Nenhuma fonte disponível.' : <div className={query ? 'project-source-options' : 'project-source-options source-tree'} role={query ? undefined : 'tree'} aria-label="Fontes disponíveis">
        {query ? matching.map(item => row(item, item.name, 0)) : sourceTree(matching).map(n => branch(n, 0))}</div>}
    </div></div>}
    {catalog && <BasesDialog onClose={() => setCatalog(false)} />}
    {links.length > 0 && <div className="group-card">{links.map(item => <div key={item.id} className="group-row stacked">
      <span className="row-text"><strong>{item.name}</strong><small>{labels[item.kind]}</small></span><div className="row-actions">
        <button onClick={() => use(item)}>Usar na conversa</button>
        {['folder','image','vault','note'].includes(item.kind) && <button onClick={() => open(item)}>Abrir na {['folder','image'].includes(item.kind) ? 'Iris' : 'Athena'}</button>}
        <Confirm disabled={busy} question={item.kind === 'database' ? 'Remover a cópia da base deste projeto?' : 'Desconectar esta fonte do projeto?'} confirm="Remover"
          onConfirm={() => void run(async () => { await native('project_unlink', { project, id: item.id }); removed(item.id); })}>Remover</Confirm>
      </div></div>)}</div>}
    {error && <p role="alert" className="app-error">{error}</p>}
  </section>;
}
