import { useState } from 'react';
import { errorText, native } from '../services/Desktop';
import { short } from '../services/Hand';

export type HandAbasCard = { id: string; site: string; pasta?: string | null; home?: string; abas: { url: string; titulo: string }[] };
type Resultado = { url: string; ok: boolean; nome?: string; erro?: string };

/** Abas do Zen achadas para o pedido: nada é baixado até o clique em Baixar; os vídeos vão para a Iris. */
export default function HandAbas({ card }: { card: HandAbasCard }) {
  const key = `ayla-hand-abas-${card.id}`;
  const [state, setState] = useState<'idle' | 'baixando' | 'feito' | 'cancelado'>(() => localStorage.getItem(key) === 'cancelado' ? 'cancelado' : localStorage.getItem(key) ? 'feito' : 'idle');
  const [resultados, setResultados] = useState<Resultado[]>(() => { try { const saved = localStorage.getItem(key); return saved && saved !== 'cancelado' ? JSON.parse(saved) as Resultado[] : []; } catch { return []; } });
  const [error, setError] = useState('');
  async function baixar() {
    setState('baixando'); setError('');
    try {
      const feitos = await native<Resultado[]>('hand_abas_baixar', { id: card.id, urls: card.abas.map(a => a.url), pasta: card.pasta ?? null });
      setResultados(feitos); setState('feito'); localStorage.setItem(key, JSON.stringify(feitos));
    } catch (e) { setError(errorText(e)); setState('idle'); }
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
    {state === 'feito' ? <p role="status" className="hand-done">{bons} de {card.abas.length} {bons === 1 ? 'vídeo guardado' : 'vídeos guardados'} em {onde}.</p>
      : state === 'cancelado' ? <p role="status">Cancelado; nada foi baixado.</p>
      : <div className="row-actions">
          <button className="primary-action" disabled={state !== 'idle'} onClick={() => void baixar()}>{state === 'baixando' ? 'Baixando…' : `Baixar ${card.abas.length === 1 ? 'o vídeo' : `${card.abas.length} vídeos`}`}</button>
          <button className="ghost-button" disabled={state !== 'idle'} onClick={() => { setState('cancelado'); localStorage.setItem(key, 'cancelado'); }}>Cancelar</button>
        </div>}
    {error && <p role="alert" className="app-error">{error}</p>}
  </section>;
}
