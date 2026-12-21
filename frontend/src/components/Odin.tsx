import { useCallback, useEffect, useRef, useState, type ClipboardEvent, type DragEvent, type ReactNode } from 'react';
import BrandMark from './BrandMark';
import Confirm from './Confirm';
import Markdown from './Markdown';
import { CopyIcon, FileIcon, ImageIcon, MusicIcon, PlusIcon, SearchIcon, SettingsIcon, SidebarIcon, TrashIcon } from './Icons';
import { ResultadosCatalogos } from './OdinCatalogos';
import { BuscaMusica, ResultadoMusica } from './OdinMusica';
import { BuscaPdf, ResultadoPdf } from './OdinPdf';
import { errorText, native } from '../services/Desktop';
import * as O from '../services/Odin';
import './Odin.css';

type Modo = 'nova' | 'reversa' | 'musica' | 'pdf';
type View = { kind: Modo } | { kind: 'item'; id: string };
const MODOS: { id: Modo; nome: string; icone: ReactNode }[] = [
  { id: 'nova', nome: 'Pesquisa', icone: <SearchIcon size={15} /> },
  { id: 'reversa', nome: 'Imagem', icone: <ImageIcon size={15} /> },
  { id: 'musica', nome: 'Música', icone: <MusicIcon size={15} /> },
  { id: 'pdf', nome: 'Trecho em PDF', icone: <FileIcon size={15} /> },
];
type Ao = { pergunta: string; nivel: O.Nivel; fase: string; consultas: string[]; fontes: O.Fonte[]; motores: O.Motor[]; feitas: number; total: number; relatorio: string; extrato: string; citadas: O.Fonte[]; avisos: string[]; medidas?: O.Medidas };

const SIDE = 'ayla-odin-lateral';
const VISTAS = 'ayla-odin-pesquisas-vistas';
const quando = (s: number) => new Date(s * 1000).toLocaleString('pt-BR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' });
const abrirWeb = (url: string, fail: (m: string) => void) => void native('open_web', { url, background: false }).catch(e => fail(errorText(e)));
// O Lens abre por uma página local que envia a imagem pelo navegador (`ayla-lens:<id da busca>`).
const abrirResultado = (url: string, fail: (m: string) => void) => url.startsWith('ayla-lens:') ? void native('odin_abrir_lens', { id: url.slice('ayla-lens:'.length) }).catch(e => fail(errorText(e))) : abrirWeb(url, fail);
const novoPedido = () => `odin-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

/** Odin: pesquisa profunda na internet e busca reversa de imagens, com histórico próprio. */
export default function Odin({ active, reverso, onOpenSettings }: { active: boolean; reverso?: { caminho: string; id: number }; onOpenSettings: () => void }) {
  const [sidebar, setSidebar] = useState(() => localStorage.getItem(SIDE) !== '0');
  useEffect(() => { localStorage.setItem(SIDE, sidebar ? '1' : '0'); }, [sidebar]);
  const [view, setView] = useState<View>({ kind: 'nova' });
  const [vistas, setVistas] = useState(() => {
    try {
      const lista: unknown = JSON.parse(localStorage.getItem(VISTAS) ?? '[]');
      if (Array.isArray(lista)) return new Set(lista.filter((id): id is string => typeof id === 'string'));
    } catch { /* Configuração antiga ou inválida. */ }
    return new Set<string>();
  });
  const [historico, setHistorico] = useState<O.Resumo[]>([]);
  const [filtro, setFiltro] = useState('');
  const [error, setError] = useState('');
  const recarregar = useCallback(() => { O.lista().then(setHistorico).catch(e => setError(errorText(e))); }, []);
  useEffect(() => { if (active) recarregar(); }, [active, recarregar]);
  // Da Iris: "Busca reversa no Odin".
  const [imagemInicial, setImagemInicial] = useState<{ caminho: string; id: number }>();
  const [vistoReverso, setVistoReverso] = useState<number>();
  if (reverso && reverso.id !== vistoReverso) { setVistoReverso(reverso.id); setImagemInicial(reverso); setView({ kind: 'reversa' }); }

  // "Nova pesquisa" volta ao último tipo usado.
  const [ultimoModo, setUltimoModo] = useState<Modo>('nova');
  /** Muda a cada "Nova pesquisa": a busca de imagem terminada volta ao começo. */
  const [recomeco, setRecomeco] = useState(0);
  /** Buscas em andamento (uma por tipo): aparecem no topo do histórico, selecionadas na tela delas. */
  const [andamento, setAndamento] = useState<Partial<Record<Modo, string>>>({});
  const comecou = useCallback((modo: Modo, titulo: string) => setAndamento(a => ({ ...a, [modo]: titulo })), []);
  const acabou = useCallback((modo: Modo, id?: string) => {
    setAndamento(a => { const b = { ...a }; delete b[modo]; return b; });
    recarregar();
    // Terminada, a busca vira o item do histórico (se a pessoa ainda está na tela dela).
    if (id) setView(v => v.kind === modo ? { kind: 'item', id } : v);
  }, [recarregar]);
  /** "Repetir" uma pesquisa em outro nível (uma rápida que não achou nada vira profunda). */
  const [repetir, setRepetir] = useState<{ pergunta: string; nivel: O.Nivel; n: number }>();
  if (view.kind !== 'item' && view.kind !== ultimoModo) setUltimoModo(view.kind);

  const aberto = view.kind === 'item' ? view.id : undefined;
  if (active && aberto && !vistas.has(aberto)) setVistas(new Set(vistas).add(aberto));
  useEffect(() => { localStorage.setItem(VISTAS, JSON.stringify([...vistas])); }, [vistas]);
  const termo = filtro.trim().toLowerCase();
  const itens = termo ? historico.filter(i => i.titulo.toLowerCase().includes(termo) || !!i.pergunta?.toLowerCase().includes(termo)) : historico;
  const titulo = view.kind === 'nova' ? 'Nova pesquisa' : view.kind === 'reversa' ? 'Busca reversa de imagens' : view.kind === 'musica' ? 'Busca de música' : historico.find(i => i.id === aberto)?.titulo ?? 'Pesquisa';

  return <div className="chat-layout odin">
    {sidebar && <aside className="sidebar organ-sidebar odin-sidebar" aria-label="Pesquisas do Odin">
      <div className="brand"><BrandMark name="odin" size={22} /><span className="brand-name">Odin</span><button className="icon-button organ-hide" data-tip="Esconder a barra lateral" aria-label="Esconder a barra lateral" onClick={() => setSidebar(false)}><SidebarIcon size={18} /></button></div>
      <button className={view.kind !== 'item' && !andamento[view.kind] ? 'new-chat active' : 'new-chat'} onClick={() => { setRecomeco(n => n + 1); setView({ kind: ultimoModo }); }}><PlusIcon size={16} />Nova pesquisa</button>
      <input className="organ-search" type="search" value={filtro} placeholder="Buscar no histórico" aria-label="Buscar no histórico" onChange={e => setFiltro(e.target.value)} />
      <nav className="conversation-list odin-history" aria-label="Histórico">
        {MODOS.filter(m => andamento[m.id]).map(m => <div key={`andamento-${m.id}`} className="odin-history-row">
          <button className="conversation-item" aria-current={view.kind === m.id ? 'page' : undefined} onClick={() => setView({ kind: m.id })} title={andamento[m.id]}>
            <span className="odin-spinner" aria-hidden="true" /><span className="odin-history-title">{andamento[m.id]}</span><small>em andamento</small>
          </button>
        </div>)}
        {itens.length === 0 && !Object.keys(andamento).length && <p className="panel-muted odin-empty">{historico.length ? 'Nada com esse nome.' : 'As pesquisas e buscas reversas ficam aqui.'}</p>}
        {itens.map(i => <div key={i.id} className="odin-history-row">
          <button className="conversation-item" aria-current={view.kind === 'item' && view.id === i.id ? 'page' : undefined} onClick={() => setView({ kind: 'item', id: i.id })} title={i.titulo}>
            {i.tipo === 'reversa' ? <ImageIcon size={14} /> : i.tipo === 'musica' ? <MusicIcon size={14} /> : i.tipo === 'pdf' ? <FileIcon size={14} /> :
              <span className="odin-dot" data-estado={i.estado} data-vista={vistas.has(i.id)} aria-hidden="true" />}
            <span className="odin-history-title">{i.titulo}</span><small>{quando(i.criada)}</small>
          </button>
          <Confirm className="icon-button odin-delete" ariaLabel={`Apagar ${i.titulo}`} title="Apagar do histórico" question="Apagar do histórico?" confirm="Apagar"
            onConfirm={() => void O.apagar(i.id).then(() => { if (view.kind === 'item' && view.id === i.id) setView({ kind: 'nova' }); recarregar(); }).catch(e => setError(errorText(e)))}><TrashIcon size={14} /></Confirm>
        </div>)}
      </nav>
      <div className="sidebar-footer odin-footer">
        <button className="ghost-button" type="button" onClick={onOpenSettings}><SettingsIcon size={16} />Fontes de consulta</button>
        <p className="panel-muted odin-privacy">As consultas vão aos buscadores. A nuvem recebe o pedido anonimizado; assunto sensível fica neste computador.</p>
      </div>
    </aside>}
    <section className="odin-main">
      <header className="note-tabs organ-bar">
        {!sidebar && <button className="icon-button" data-tip="Mostrar a barra lateral" aria-label="Mostrar a barra lateral" onClick={() => setSidebar(true)}><SidebarIcon size={18} /></button>}
        <h2 className="odin-title">{titulo}</h2>
      </header>
      {error && <p role="alert" className="app-error">{error} <button className="link-button" onClick={() => setError('')}>Fechar</button></p>}
      <main className="odin-content">
        {view.kind !== 'item' && <div className="segmented four odin-modes" role="radiogroup" aria-label="Tipo de busca">
          {MODOS.map(m => <label key={m.id}><input type="radio" name="odin-modo" checked={view.kind === m.id} onChange={() => { if (m.id === 'reversa') setImagemInicial(undefined); setView({ kind: m.id }); }} /><span>{m.icone}{m.nome}</span></label>)}
        </div>}
        {/* As telas ficam montadas: uma pesquisa em andamento continua ao trocar de tela. */}
        <div hidden={view.kind !== 'nova'}><NovaPesquisa repetir={repetir} fail={setError} onInicio={t => comecou('nova', t)} onPronta={id => acabou('nova', id)} /></div>
        <div hidden={view.kind !== 'reversa'}><BuscaReversa inicial={imagemInicial} recomeco={recomeco} fail={setError} onInicio={t => comecou('reversa', t)} onPronta={id => acabou('reversa', id)} /></div>
        <div hidden={view.kind !== 'musica'}><BuscaMusica fail={setError} onInicio={t => comecou('musica', t)} onPronta={id => acabou('musica', id)} /></div>
        <div hidden={view.kind !== 'pdf'}><BuscaPdf fail={setError} onInicio={t => comecou('pdf', t)} onPronta={id => acabou('pdf', id)} /></div>
        {view.kind === 'item' && <Item key={view.id} id={view.id} fail={setError} onNova={tipo => setView({ kind: tipo ?? 'nova' })}
          onRepetir={(pergunta, nivel) => { setRepetir({ pergunta, nivel, n: Date.now() }); setView({ kind: 'nova' }); }} />}
      </main>
    </section>
  </div>;
}

function NovaPesquisa({ repetir, fail, onInicio, onPronta }: { repetir?: { pergunta: string; nivel: O.Nivel; n: number }; fail: (m: string) => void; onInicio: (titulo: string) => void; onPronta: (id?: string) => void }) {
  const [pergunta, setPergunta] = useState('');
  const [nivel, setNivel] = useState<O.Nivel>(() => (localStorage.getItem('ayla-odin-nivel') as O.Nivel) || 'profunda');
  const nivelEscolhido = nivel;
  useEffect(() => { localStorage.setItem('ayla-odin-nivel', nivel); }, [nivel]);
  const [ao, setAo] = useState<Ao>();
  const pedido = useRef<string>(undefined);
  // "Repetir" num item do histórico: a mesma pergunta, no nível escolhido, começa na hora.
  const [vistoRepetir, setVistoRepetir] = useState(repetir?.n);
  if (repetir && repetir.n !== vistoRepetir && !pedido.current) { setVistoRepetir(repetir.n); setPergunta(repetir.pergunta); setNivel(repetir.nivel); queueMicrotask(() => void iniciar(repetir.pergunta, repetir.nivel)); }
  async function iniciar(texto = pergunta.trim(), nivel = nivelEscolhido) {
    if (!texto || pedido.current) return;
    const id = novoPedido(); pedido.current = id;
    onInicio(texto);
    const estado: Ao = { pergunta: texto, nivel, fase: 'Começando…', consultas: [], fontes: [], motores: [], feitas: 0, total: 0, relatorio: '', extrato: '', citadas: [], avisos: [] };
    setAo(estado);
    const muda = (f: (a: Ao) => Ao) => setAo(a => a ? f(a) : a);
    try {
      const feita = await O.pesquisar(id, texto, nivel, e => {
        if (e.type === 'fase') muda(a => ({ ...a, fase: e.texto }));
        else if (e.type === 'consultas') muda(a => ({ ...a, consultas: [...a.consultas, ...e.lista.filter(c => !a.consultas.includes(c))] }));
        else if (e.type === 'motor') muda(a => ({ ...a, motores: [...a.motores.filter(m => m.motor !== e.motor.motor), e.motor] }));
        else if (e.type === 'fontes') muda(a => ({ ...a, fontes: [...a.fontes, ...e.lista.filter(f => !a.fontes.some(x => x.url === f.url))] }));
        else if (e.type === 'fonte') muda(a => ({ ...a, fontes: a.fontes.map(f => f.url === e.url ? { ...f, estado: e.estado, motivo: e.motivo, titulo: e.titulo || f.titulo, ms: e.ms } : f) }));
        else if (e.type === 'progresso') muda(a => ({ ...a, feitas: e.feitas, total: e.total }));
        else if (e.type === 'token') muda(a => ({ ...a, relatorio: a.relatorio + e.text }));
        else if (e.type === 'limpar') muda(a => ({ ...a, relatorio: '' }));
        else if (e.type === 'aviso') muda(a => ({ ...a, avisos: [...a.avisos, e.texto] }));
        else if (e.type === 'medidas') muda(a => ({ ...a, medidas: e.medidas }));
        else if (e.type === 'extrato') muda(a => ({ ...a, extrato: e.texto, citadas: e.fontes }));
      });
      setAo(undefined); setPergunta('');
      onPronta(feita.id);
    } catch (e) { fail(errorText(e)); setAo(undefined); onPronta(); }
    finally { pedido.current = undefined; }
  }
  if (ao) return <div className="odin-panel">
    <div className="odin-asked"><b>{ao.pergunta}</b><button className="ghost-button" onClick={() => pedido.current && void O.cancelar(pedido.current)}>Interromper</button></div>
    <p className="odin-phase" role="status"><span className="odin-spinner" aria-hidden="true" />{ao.fase}{ao.total > 0 && ` · ${ao.feitas} de ${ao.total} páginas`}</p>
    {ao.total > 0 && <progress className="odin-progress" max={ao.total} value={ao.feitas} />}
    {ao.avisos.map((a, i) => <p key={i} className="odin-warning">{a}</p>)}
    {(ao.relatorio || ao.extrato) && <article className="odin-report"><Markdown text={O.citacoes(ao.relatorio || ao.extrato, ao.citadas)} onWebError={fail} /></article>}
    <Bastidores consultas={ao.consultas} motores={ao.motores} />
    <Fontes fontes={ao.fontes} fail={fail} aberto />
  </div>;
  return <div className="odin-panel odin-ask">
    <p className="panel-muted">O Odin quebra o pedido em várias buscas, consulta vários buscadores ao mesmo tempo, lê as páginas e escreve um relatório com as fontes.</p>
    <textarea className="odin-question" value={pergunta} rows={4} autoFocus placeholder="O que você quer descobrir? Ex.: melhores moedores manuais de café até R$ 600, com prós e contras de usuários"
      onChange={e => setPergunta(e.target.value)} onKeyDown={e => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void iniciar(); } }} />
    <div className="odin-row">
      <div className="segmented three odin-levels" role="radiogroup" aria-label="Profundidade">{O.NIVEIS.map(n => <label key={n.id} title={n.resumo}><input type="radio" name="odin-nivel" checked={nivel === n.id} onChange={() => setNivel(n.id)} /><span>{n.nome}</span></label>)}</div>
      <button className="primary-action" disabled={!pergunta.trim()} onClick={() => void iniciar()}>Pesquisar</button>
    </div>
    <small className="panel-muted">{O.NIVEIS.find(n => n.id === nivel)?.resumo}. Ctrl+Enter também pesquisa.</small>
  </div>;
}

function Bastidores({ consultas, motores }: { consultas: string[]; motores: O.Motor[] }) {
  if (!consultas.length && !motores.length) return null;
  return <details className="odin-details">
    <summary>{consultas.length} consultas · {motores.filter(m => m.ok > 0).length} buscadores responderam</summary>
    <ul className="odin-queries">{consultas.map(c => <li key={c}><code>{c}</code></li>)}</ul>
    <ul className="odin-engines">{motores.map(m => <li key={m.motor} data-ok={m.ok > 0}>{m.motor}<small>{m.ok > 0 ? `${m.itens} resultados${m.ms_medio ? ` · ${m.ms_medio} ms` : ''}` : m.erro ?? 'sem resposta'}</small></li>)}</ul>
  </details>;
}

function FontesConsultadas({ consultas, fail }: { consultas: O.ConsultaFonte[]; fail: (m: string) => void }) {
  if (!consultas.length) return null;
  return <details className="odin-details">
    <summary>Fontes cadastradas · {consultas.filter(c => c.itens.length > 0).length} de {consultas.length} com resultados</summary>
    {consultas.map(c => <details key={c.dominio} className="odin-catalogo">
      <summary>{c.dominio} · {c.itens.length ? c.itens.length === 1 ? '1 página encontrada' : `${c.itens.length} páginas encontradas` : 'nenhuma página encontrada'}</summary>
      <code>{c.consulta}</code>
      <ul className="odin-engines">{c.motores.map(m => <li key={m.nome} data-ok={!m.erro}>{m.nome}
        <small>{m.erro ?? (m.itens === 1 ? '1 página do domínio' : `${m.itens} páginas do domínio`)}</small>
      </li>)}</ul>
      {c.abrir_interna && <a href={c.abrir_interna} onClick={e => {
        e.preventDefault(); abrirWeb(c.abrir_interna!, fail);
      }}>Abrir a busca interna no navegador</a>}
      {!!c.itens.length && <ol className="odin-catalogo-itens">{c.itens.map(f => <li key={f.url}>
        <a href={f.url} onClick={e => { e.preventDefault(); abrirWeb(f.url, fail); }}>{f.titulo || f.url}</a>
      </li>)}</ol>}
    </details>)}
  </details>;
}

const rotulo: Record<O.EstadoFonte, string> = { fila: 'na fila', lida: 'lida', citada: 'citada', bloqueada: 'bloqueada', falhou: 'não abriu' };

function Fontes({ fontes, fail, aberto }: { fontes: O.Fonte[]; fail: (m: string) => void; aberto?: boolean }) {
  if (!fontes.length) return null;
  const citadas = fontes.filter(f => f.n).length;
  const bloqueadas = fontes.filter(f => f.estado === 'bloqueada').length;
  return <details className="odin-details" open={aberto || undefined}>
    <summary>{fontes.length} páginas{citadas ? ` · ${citadas} citadas` : ''}{bloqueadas ? ` · ${bloqueadas} bloqueadas (abrem no navegador)` : ''}</summary>
    <ol className="odin-sources">{fontes.map(f => <li key={f.url} data-estado={f.estado}>
      <span className="odin-source-n">{f.n ? `[${f.n}]` : ''}</span>
      <span className="odin-source-main">
        <a href={f.url} onClick={e => { e.preventDefault(); abrirWeb(f.url, fail); }}>{f.titulo || f.url}</a>
        <small>{f.dominio} · {rotulo[f.estado]}{f.motivo ? `: ${f.motivo}` : ''}{f.motores?.length ? ` · ${f.motores.join(', ')}` : ''}</small>
      </span>
    </li>)}</ol>
  </details>;
}

function Medicoes({ medidas }: { medidas: Record<string, unknown> }) {
  const s = (ms: unknown) => typeof ms === 'number' ? (ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${ms} ms`) : '—';
  const linhas: [string, string][] = [
    ['Total', s(medidas.total_ms)], ['Plano', s(medidas.plano_ms)], ['Busca', s(medidas.busca_ms)], ['Leitura', s(medidas.leitura_ms)], ['Relatório', s(medidas.escrita_ms)], ['Preparo da imagem', s(medidas.preparo_ms)],
    ['Primeira página lida', s(medidas.primeira_fonte_ms)], ['Resumo sem IA pronto', s(medidas.extrato_ms)], ['Primeira palavra', s(medidas.primeira_palavra_ms)],
    ['Páginas', medidas.tentadas !== undefined ? `${medidas.lidas} lidas de ${medidas.tentadas} (${medidas.bloqueadas} bloqueadas, ${medidas.falhas} falharam)` : ''],
    ['Baixado', medidas.mb_baixados !== undefined ? `${medidas.mb_baixados} MB` : medidas.kb_enviados !== undefined ? `${medidas.kb_enviados} KB enviados × ${medidas.sites}` : ''],
    ['Paralelo', medidas.paralelo ? `${medidas.paralelo} páginas por vez` : ''],
    ['CPU', medidas.cpu_s !== undefined ? `${medidas.cpu_s} s${medidas.cpu_pct !== undefined ? ` (${medidas.cpu_pct}% de um núcleo)` : ''}` : ''],
    ['RAM da Ayla', medidas.ram_pico_mb !== undefined ? `${medidas.ram_inicio_mb} → pico ${medidas.ram_pico_mb} MB` : medidas.ram_fim_mb !== undefined ? `${medidas.ram_inicio_mb} → ${medidas.ram_fim_mb} MB` : ''],
  ];
  return <details className="odin-details"><summary>Medições</summary>
    <dl className="odin-metrics">{linhas.filter(([, v]) => v && v !== '—').map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}</dl>
  </details>;
}

function duracaoVideo(segundos: number) {
  const horas = Math.floor(segundos / 3600);
  const minutos = Math.floor(segundos / 60) % 60;
  const resto = segundos % 60;
  const doisDigitos = (n: number) => String(n).padStart(2, '0');
  return horas ? `${horas}:${doisDigitos(minutos)}:${doisDigitos(resto)}` : `${minutos}:${doisDigitos(resto)}`;
}

function Item({ id, fail, onNova, onRepetir }: { id: string; fail: (m: string) => void; onNova: (tipo?: Modo) => void; onRepetir: (pergunta: string, nivel: O.Nivel) => void }) {
  const [item, setItem] = useState<O.Pesquisa | O.Reversa | O.Musica | O.Catalogos | O.TrechoPdf>();
  const [aviso, setAviso] = useState('');
  const [semIa, setSemIa] = useState(false);
  useEffect(() => { O.abrir(id).then(setItem).catch(e => fail(errorText(e))); }, [id, fail]);
  if (!item) return <p className="panel-muted">Abrindo…</p>;
  if (item.tipo === 'catalogos') return <div className="odin-panel">
    <div className="odin-asked"><b>{item.pergunta}</b><button className="ghost-button" onClick={() => onNova()}>Nova busca</button></div>
    {item.estado === 'interrompida' && <p className="panel-muted">Busca interrompida.</p>}
    <ResultadosCatalogos resultados={item.resultados} fail={fail} />
    <Medicoes medidas={{ total_ms: item.ms }} />
  </div>;
  if (item.tipo === 'musica') return <ResultadoMusica item={item} fail={fail} onNova={() => onNova('musica')} />;
  if (item.tipo === 'pdf') return <ResultadoPdf item={item} fail={fail} onNova={() => onNova('pdf')} />;
  if (item.tipo === 'reversa') return <div className="odin-panel"><ResultadosReversa miniatura={item.miniatura} nome={item.nome} resultados={item.resultados} resumo={item.resumo} esperando={[]} fail={fail} /><Medicoes medidas={item.medidas} /></div>;
  const p = item;
  async function paraAthena() {
    try {
      await native('athena_mkdir', { root: 'ayla', parent: null, name: 'Odin' }).catch(() => undefined);
      const path = await native<string>('athena_create', { root: 'ayla', folder: 'Odin', title: p.titulo.replace(/[/\\:*?"<>|#^[\]]/g, ' ').slice(0, 80).trim() || 'Pesquisa', empty: true });
      await native('athena_write', { root: 'ayla', path, content: O.comoNota(p), expected: null });
      setAviso(`Nota criada na Athena: ${path}`);
    } catch (e) { fail(`Não deu para criar a nota: ${errorText(e)}`); }
  }
  return <div className="odin-panel">
    <header className="odin-item-head">
      <div className="odin-item-title">
        <h3>{p.pergunta}</h3>
        <small className="panel-muted">{O.NIVEIS.find(n => n.id === p.nivel)?.nome} · {quando(p.criada)}{p.estado === 'interrompida' ? ' · interrompida' : ''}</small>
        {p.origem && <p className="odin-origin">{p.origem}</p>}
      </div>
      <button className="primary-action odin-new" onClick={() => onNova()}><PlusIcon size={15} />Nova pesquisa</button>
    </header>
    <div className="odin-actions odin-repeat"><span className="panel-muted">Repetir esta pesquisa:</span>
      {O.NIVEIS.map(n => <button key={n.id} className="ghost-button" title={n.resumo} onClick={() => onRepetir(p.pergunta, n.id)}>{n.nome}</button>)}
    </div>
    {p.avisos?.map((a, i) => <p key={i} className="odin-warning">{a}</p>)}
    <FontesConsultadas consultas={p.consultas_fontes ?? []} fail={fail} />
    {!!p.videos?.length && <section className="odin-catalogo">
      <h3>Vídeos encontrados</h3>
      <ol className="odin-catalogo-itens">{p.videos.map(v => <li key={v.url}>
        <button className="link-button" onClick={() => abrirWeb(v.url, fail)}>{v.titulo}</button>
        <small className="panel-muted">{[new URL(v.url).hostname, v.duracao_s && duracaoVideo(v.duracao_s), v.altura && `${v.altura}p`].filter(Boolean).join(' · ')}</small>
      </li>)}</ol>
    </section>}
    {(p.relatorio || p.extrato) && <>
      <div className="odin-actions">
        {p.relatorio && p.extrato && <div className="segmented odin-versions" role="radiogroup" aria-label="Versão do relatório">
          <label><input type="radio" name={`odin-versao-${p.id}`} checked={!semIa} onChange={() => setSemIa(false)} /><span>Redigido pela IA</span></label>
          <label><input type="radio" name={`odin-versao-${p.id}`} checked={semIa} onChange={() => setSemIa(true)} /><span>Sem IA (trechos)</span></label>
        </div>}
        <button className="ghost-button" onClick={() => void paraAthena()}><BrandMark name="athena" size={15} />Enviar para a Athena</button>
        <button className="ghost-button" onClick={() => void navigator.clipboard.writeText(O.comoNota(p)).then(() => setAviso('Relatório copiado.'))}><CopyIcon size={15} />Copiar</button>
      </div>
      {aviso && <p className="odin-done" role="status">{aviso}</p>}
      <article className="odin-report"><Markdown text={O.citacoes((semIa || !p.relatorio) ? p.extrato ?? '' : p.relatorio, p.fontes)} onWebError={fail} /></article>
    </>}
    <Fontes fontes={p.fontes} fail={fail} aberto={!p.relatorio && !p.extrato} />
    <Bastidores consultas={p.consultas} motores={p.medidas.motores ?? []} />
    <Medicoes medidas={p.medidas} />
  </div>;
}

// ---------------------------------------------------------------------------------------------
// Busca reversa

function BuscaReversa({ inicial, recomeco, fail, onInicio, onPronta }: { inicial?: { caminho: string; id: number }; recomeco: number; fail: (m: string) => void; onInicio: (titulo: string) => void; onPronta: (id?: string) => void }) {
  const [caminho, setCaminho] = useState<string>();
  const [conferida, setConferida] = useState<O.Conferida>();
  const [marcados, setMarcados] = useState<string[]>([]);
  const [url, setUrl] = useState('');
  const [carregando, setCarregando] = useState(false);
  const [resultados, setResultados] = useState<O.Resultado[]>();
  const [enviando, setEnviando] = useState<string[]>([]);
  const [resumo, setResumo] = useState<O.ResumoReverso>();
  const [fase, setFase] = useState<string>();
  const pedido = useRef<string>(undefined);
  const usar = useCallback(async (p: string) => {
    setCaminho(p); setConferida(undefined); setResultados(undefined); setCarregando(true);
    try { const c = await O.conferir(p); setConferida(c); setMarcados(m => m.length ? m : c.sites.map(s => s.id)); }
    catch (e) { fail(errorText(e)); setCaminho(undefined); }
    finally { setCarregando(false); }
  }, [fail]);
  useEffect(() => { if (inicial) void usar(inicial.caminho); }, [inicial, usar]);
  // "Nova pesquisa": volta a pedir a imagem (um envio em andamento continua na tela).
  const [vistoRecomeco, setVistoRecomeco] = useState(recomeco);
  if (recomeco !== vistoRecomeco) {
    setVistoRecomeco(recomeco);
    if (!pedido.current) { setResultados(undefined); setCaminho(undefined); setConferida(undefined); setResumo(undefined); setFase(undefined); setUrl(''); }
  }
  async function deArquivo(f: File) {
    if (!f.type.startsWith('image/')) { fail('Escolha uma imagem.'); return; }
    const dados = await new Promise<string>((ok, erro) => { const r = new FileReader(); r.onload = () => ok(String(r.result)); r.onerror = () => erro(r.error); r.readAsDataURL(f); });
    try { void usar(await O.imagemRecebida({ dados })); } catch (e) { fail(errorText(e)); }
  }
  const soltar = (e: DragEvent) => { e.preventDefault(); const f = e.dataTransfer.files[0]; if (f) void deArquivo(f); };
  const colar = (e: ClipboardEvent) => { const f = [...e.clipboardData.files].find(x => x.type.startsWith('image/')); if (f) { e.preventDefault(); void deArquivo(f); } };
  async function enviar() {
    if (!caminho || !marcados.length || pedido.current) return;
    const id = novoPedido(); pedido.current = id;
    setResultados([]); setEnviando(marcados); setResumo(undefined); setFase(undefined);
    onInicio(`Busca reversa · ${caminho.split('/').pop() || 'imagem'}`);
    try {
      const feita = await O.reversa(id, caminho, marcados, r => { setResultados(l => [...(l ?? []), r]); setEnviando(l => l.filter(s => s !== r.site)); }, setResumo, setFase);
      // Guardada: a tela de imagem volta ao começo e a busca abre pelo histórico.
      setResultados(undefined); setCaminho(undefined); setConferida(undefined); setResumo(undefined);
      onPronta(feita.id);
    } catch (e) { fail(errorText(e)); onPronta(); }
    finally { pedido.current = undefined; setEnviando([]); setFase(undefined); }
  }
  const nomes = conferida?.sites ?? [];
  if (resultados && conferida) return <div className="odin-panel">
    <ResultadosReversa miniatura={conferida.previa} nome={caminho?.split('/').pop() ?? ''} resultados={resultados} resumo={resumo} fase={pedido.current && !enviando.length ? fase : undefined} esperando={nomes.filter(s => enviando.includes(s.id)).map(s => s.nome)} fail={fail} />
    <div className="odin-actions">
      {enviando.length > 0 || (fase && !resumo) ? <button className="ghost-button" onClick={() => pedido.current && void O.cancelar(pedido.current)}>Interromper</button>
        : <button className="ghost-button" onClick={() => { setResultados(undefined); setCaminho(undefined); setConferida(undefined); }}>Outra imagem</button>}
    </div>
  </div>;
  if (caminho && (carregando || conferida)) return <div className="odin-panel">
    {carregando || !conferida ? <p className="odin-phase"><span className="odin-spinner" aria-hidden="true" />Preparando a imagem neste computador…</p> : <div className="odin-confirm" role="dialog" aria-label="Confirmar envio da imagem">
      <img src={conferida.previa} alt="Imagem que será enviada" />
      <div className="odin-confirm-body">
        <b>Enviar esta imagem para {marcados.length} {marcados.length === 1 ? 'site' : 'sites'}?</b>
        <p className="panel-muted">Ela sai sem os metadados (local da foto, aparelho), em JPEG de {conferida.largura}×{conferida.altura} ({conferida.kb} KB). Os sites podem guardar a imagem.</p>
        {conferida.conferida?.rosto && <p className="odin-warning">Parece ter o rosto de uma pessoa. Só envie se ela concordar.</p>}
        {conferida.conferida?.documento && <p className="odin-warning">Parece ter um documento ou dados pessoais.</p>}
        {!conferida.conferida && <p className="panel-muted">Sem modelo de visão neste computador, não deu para conferir se há rosto ou documento.</p>}
        <fieldset className="odin-sites"><legend className="visually-hidden">Sites</legend>
          {nomes.map(s => <label key={s.id}><input type="checkbox" checked={marcados.includes(s.id)} onChange={e => setMarcados(m => e.target.checked ? [...m, s.id] : m.filter(x => x !== s.id))} />{s.nome}</label>)}
        </fieldset>
        <div className="odin-actions">
          <button className="primary-action" disabled={!marcados.length} onClick={() => void enviar()}>Enviar para {marcados.length} {marcados.length === 1 ? 'site' : 'sites'}</button>
          <button className="ghost-button" onClick={() => { setCaminho(undefined); setConferida(undefined); }}>Cancelar</button>
        </div>
      </div>
    </div>}
  </div>;
  return <div className="odin-panel" onPaste={colar}>
    <div className="odin-drop" tabIndex={0} onDragOver={e => e.preventDefault()} onDrop={soltar} aria-label="Solte ou cole uma imagem aqui">
      <ImageIcon size={28} />
      <p>Solte uma imagem aqui, cole com Ctrl+V ou</p>
      <button className="ghost-button" onClick={() => void O.escolherImagem().then(p => p && void usar(p)).catch(e => fail(errorText(e)))}>Escolher imagem</button>
    </div>
    <div className="odin-row">
      <input className="organ-search" type="url" value={url} placeholder="ou o endereço de uma imagem (https://…)" aria-label="Endereço da imagem" onChange={e => setUrl(e.target.value)}
        onKeyDown={e => { if (e.key === 'Enter' && url.trim()) void O.imagemRecebida({ url: url.trim() }).then(p => { setUrl(''); void usar(p); }).catch(err => fail(errorText(err))); }} />
      <button className="ghost-button" disabled={!url.trim()} onClick={() => void O.imagemRecebida({ url: url.trim() }).then(p => { setUrl(''); void usar(p); }).catch(e => fail(errorText(e)))}>Usar endereço</button>
    </div>
    <p className="panel-muted">Sites: Yandex Imagens, Google Lens, Bing Visual Search, SauceNAO, IQDB e trace.moe (os três últimos são especialistas em arte e anime). Nada é enviado antes da sua confirmação.</p>
  </div>;
}

const estadoSite: Record<O.Resultado['estado'], string> = { ok: '', vazio: 'nada parecido', abrir: 'resultado no navegador', bloqueado: 'bloqueou', erro: 'erro' };

function ResultadosReversa({ miniatura, nome, resultados, resumo, fase, esperando, fail }: { miniatura: string; nome: string; resultados: O.Resultado[]; resumo?: O.ResumoReverso; fase?: string; esperando: string[]; fail: (m: string) => void }) {
  return <>
    <div className="odin-asked odin-reverse-head"><img src={miniatura} alt="" /><b>{nome}</b></div>
    {esperando.length > 0 && <p className="odin-phase" role="status"><span className="odin-spinner" aria-hidden="true" />Esperando {esperando.join(', ')}…</p>}
    {!esperando.length && !resumo && fase && <p className="odin-phase" role="status"><span className="odin-spinner" aria-hidden="true" />{fase}</p>}
    {resumo && <ResumoDaReversa resumo={resumo} fail={fail} />}
    {resultados.map(r => <section key={r.site} className="odin-site" data-estado={r.estado}>
      <header><b>{r.nome}</b><small>{[estadoSite[r.estado], r.itens.length ? `${r.itens.length} resultados` : '', `${(r.ms / 1000).toFixed(1)} s`].filter(Boolean).join(' · ')}</small>
        {r.verificar && r.abrir?.startsWith('ayla-lens:') && <button className="ghost-button" onClick={() => void native('odin_lens_verificar', { id: r.abrir!.slice('ayla-lens:'.length) }).catch(e => fail(errorText(e)))}>Resolver a verificação</button>}
        {r.abrir && <button className="ghost-button" onClick={() => abrirResultado(r.abrir!, fail)}>Abrir no navegador</button>}</header>
      {r.mensagem && <p className="panel-muted">{r.mensagem}</p>}
      {r.itens.length > 0 && <ul className="odin-matches">{r.itens.map(i => <li key={i.url}>
        <a href={i.url} onClick={e => { e.preventDefault(); abrirWeb(i.url, fail); }}>
          {i.miniatura ? <img src={i.miniatura} alt="" loading="lazy" referrerPolicy="no-referrer" /> : <span className="odin-noimg"><ImageIcon size={18} /></span>}
          <span><b>{i.titulo}</b><small>{[i.largura && i.altura ? `${i.largura}×${i.altura}` : '', i.semelhanca ? `${i.semelhanca}% parecida` : '', i.detalhe].filter(Boolean).join(' · ')}</small></span>
        </a></li>)}</ul>}
    </section>)}
  </>;
}

/** O que a busca achou, juntado: provável original, o que é e quem é. */
function ResumoDaReversa({ resumo, fail }: { resumo: O.ResumoReverso; fail: (m: string) => void }) {
  const link = (url: string, texto: string) => <a href={url} onClick={e => { e.preventDefault(); abrirWeb(url, fail); }}>{texto}</a>;
  const o = resumo.original;
  return <section className="odin-resumo" aria-label="Resumo da busca">
    <div><b>Provável original</b>
      {o ? <p>{o.largura}×{o.altura} em {o.pagina ? link(o.pagina, o.site) : o.site}{o.titulo ? <> · <span className="panel-muted">{o.titulo}</span></> : null} · {link(o.imagem, 'abrir a imagem')}</p>
        : <p className="panel-muted">Nenhum site informou o tamanho das cópias.</p>}
    </div>
    {resumo.o_que_e.length > 0 && <div><b>O que é</b><p className="odin-chips">{resumo.o_que_e.map(t => <span key={t}>{t}</span>)}</p></div>}
    <div><b>Quem é</b>
      {resumo.nomes.length > 0 ? <ul>{resumo.nomes.map(n => <li key={n.url}>{link(n.url, n.nome)} <small>{n.tipo === 'reconhecido' ? `reconhecido pelo ${n.rede}` : <>{n.tipo === 'perfil' ? n.rede : 'página de modelo'} · citado em {n.sites.length === 1 ? n.sites[0] : `${n.sites.length} sites`}</>}</small></li>)}</ul>
        : <p className="panel-muted">Ninguém identificado {resumo.paginas_lidas ? `nas ${resumo.paginas_lidas} ${resumo.paginas_lidas === 1 ? 'página lida' : 'páginas lidas'}` : '(nenhuma página achada abriu)'}.</p>}
      {resumo.pedidos.length > 0 && <p className="panel-muted">Alguém já perguntou quem é: {resumo.pedidos.map((p, i) => <span key={p.url}>{i > 0 && ' · '}{link(p.url, p.titulo)}</span>)}</p>}
    </div>
  </section>;
}
