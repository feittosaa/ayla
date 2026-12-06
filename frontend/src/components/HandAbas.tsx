import { useRef, useState } from 'react';
import { Channel } from '@tauri-apps/api/core';
import { errorText, native } from '../services/Desktop';
import { short } from '../services/Hand';

export type HandAbasCard = { id: string; site: string; pasta?: string | null; home?: string; abas: { url: string; titulo: string }[] };
type Resultado = { url: string; ok: boolean; nome?: string; erro?: string; bloqueado?: boolean };
type ZenEvent = { type: 'aba'; url: string } | { type: 'passo'; texto: string } | { type: 'olhando' } | { type: 'comecou'; atalho?: string | null };
type ZenFim = { resultados: Resultado[]; fim: { estado: string; mensagem: string } | null; mover: string };

/** Abas do Zen achadas para o pedido: nada é baixado até o clique em Baixar; os vídeos vão para a Iris. */
export default function HandAbas({ card }: { card: HandAbasCard }) {
  const key = `ayla-hand-abas-${card.id}`;
  const [state, setState] = useState<'idle' | 'baixando' | 'zen' | 'feito' | 'cancelado'>(() => localStorage.getItem(key) === 'cancelado' ? 'cancelado' : localStorage.getItem(key) ? 'feito' : 'idle');
  const [resultados, setResultados] = useState<Resultado[]>(() => { try { const saved = localStorage.getItem(key); return saved && saved !== 'cancelado' ? JSON.parse(saved) as Resultado[] : []; } catch { return []; } });
  const [error, setError] = useState('');
  async function baixar() {
    setState('baixando'); setError('');
    try {
      const feitos = await native<Resultado[]>('hand_abas_baixar', { id: card.id, urls: card.abas.map(a => a.url), pasta: card.pasta ?? null });
      setResultados(feitos); setState('feito'); localStorage.setItem(key, JSON.stringify(feitos));
    } catch (e) { setError(errorText(e)); setState('idle'); }
  }
  // Abas que o site bloqueou: pelo Zen, com o mouse e o teclado da pessoa (só depois do clique).
  const [zen, setZen] = useState<{ atual?: string; passo?: string; atalho?: string | null; aviso?: string }>({});
  const zenKey = `${key}-zen`;
  const [zenFeito, setZenFeito] = useState(() => localStorage.getItem(zenKey) ?? '');
  const rodando = useRef(false);
  const bloqueadas = resultados.filter(r => r.bloqueado);
  async function baixarPeloZen() {
    if (rodando.current) return;
    rodando.current = true; setState('zen'); setError(''); setZen({});
    const events = new Channel<ZenEvent>();
    events.onmessage = e => {
      if (e.type === 'aba') setZen(z => ({ ...z, atual: e.url, passo: 'Abrindo no Zen…' }));
      if (e.type === 'olhando') setZen(z => ({ ...z, passo: 'Olhando a tela…' }));
      if (e.type === 'passo') setZen(z => ({ ...z, passo: e.texto }));
      if (e.type === 'comecou') setZen(z => ({ ...z, atalho: e.atalho ?? null }));
    };
    try {
      const fim = await native<ZenFim>('hand_abas_pelo_zen', { id: card.id, abas: card.abas.filter(a => bloqueadas.some(b => b.url === a.url)), pasta: card.pasta ?? null, events });
      const juntos = resultados.map(r => fim.resultados.find(f => f.url === r.url) ?? r);
      setResultados(juntos); localStorage.setItem(key, JSON.stringify(juntos));
      const aviso = [fim.fim && fim.fim.estado !== 'concluida' ? fim.fim.mensagem : '', fim.mover].filter(Boolean).join(' ');
      setZenFeito(aviso || 'Terminei pelo Zen.'); localStorage.setItem(zenKey, aviso || 'Terminei pelo Zen.');
    } catch (e) { setError(errorText(e)); }
    finally { rodando.current = false; setState('feito'); setZen({}); }
  }
  const titulo = (url: string) => card.abas.find(a => a.url === url)?.titulo.split(/ [–-] /)[0] || url;
  const onde = card.pasta ? short(card.pasta, card.home ?? '') : 'a Iris';
  const bons = resultados.filter(r => r.ok).length;
  return <section className="hand-plan" aria-label={`Abas de ${card.site}`}>
    <header><b>Vídeos das abas de {card.site}</b><small>{card.abas.length} {card.abas.length === 1 ? 'aba' : 'abas'} no Zen · para {card.pasta ? onde : 'a Iris'}</small></header>
    <ul className="hand-steps">{card.abas.map(a => {
      const r = resultados.find(x => x.url === a.url);
      return <li key={a.url}><span className={`hand-verb${r && !r.ok ? ' danger' : ''}`}>{r ? (r.ok ? (card.pasta ? 'Salvo' : 'Na Iris') : 'Falhou') : 'Baixar'}</span><span title={a.url}>{r?.ok ? r.nome : titulo(a.url)}{r && !r.ok && r.erro ? ` — ${r.erro}` : ''}</span></li>;
    })}</ul>
    {state === 'zen' ? <div className="row-actions hand-task-running">
        <span role="status">{zen.atual ? `${titulo(zen.atual)} · ${zen.passo ?? ''}` : 'Começando…'}{zen.atalho ? ` · ${zen.atalho} para parar` : ''}</span>
        <button className="danger-action" onClick={() => void native('hand_tarefa_parar').catch(() => undefined)}>Parar</button>
      </div>
      : state === 'feito' ? <>
        <p role="status" className="hand-done">{bons} de {card.abas.length} {bons === 1 ? 'vídeo guardado' : 'vídeos guardados'} em {onde}.</p>
        {zenFeito && <p className="panel-muted">{zenFeito}</p>}
        {bloqueadas.length > 0 && <div className="hand-task-question">
          <p>{bloqueadas.length === 1 ? 'Uma aba é de um site que bloqueia' : `${bloqueadas.length} abas são de sites que bloqueiam`} downloads automáticos. Posso baixar pelo seu Zen: abro cada página e clico no download da maior resolução, usando o seu mouse e teclado enquanto isso; depois levo os vídeos para {onde}. Ela para antes de qualquer compra, cadastro ou senha.</p>
          <div className="row-actions"><button className="primary-action" onClick={() => void baixarPeloZen()}>Baixar pelo Zen (assumir mouse e teclado)</button></div>
        </div>}
      </>
      : state === 'cancelado' ? <p role="status">Cancelado; nada foi baixado.</p>
      : <div className="row-actions">
          <button className="primary-action" disabled={state !== 'idle'} onClick={() => void baixar()}>{state === 'baixando' ? 'Baixando…' : `Baixar ${card.abas.length === 1 ? 'o vídeo' : `${card.abas.length} vídeos`}`}</button>
          <button className="ghost-button" disabled={state !== 'idle'} onClick={() => { setState('cancelado'); localStorage.setItem(key, 'cancelado'); }}>Cancelar</button>
        </div>}
    {error && <p role="alert" className="app-error">{error}</p>}
  </section>;
}
