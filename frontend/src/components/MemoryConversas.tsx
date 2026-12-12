import { useEffect, useState } from 'react';
import Confirm from './Confirm';
import { native, errorText } from '../services/Desktop';

type Resumo = { conversation: string; title: string; summary: string; updated_at: number };

/** Conversas que a Ayla lembra: resumos locais usados quando um pedido retoma um assunto. */
export default function MemoryConversas({ project = null }: { project?: string | null }) {
  const [lista, setLista] = useState<Resumo[] | null>(null);
  const [aberto, setAberto] = useState(false); const [error, setError] = useState('');
  useEffect(() => {
    let vivo = true;
    native<Resumo[]>('resumos_listar', { project }).then(l => { if (vivo) setLista(l); }).catch(e => { if (vivo) setError(errorText(e)); });
    return () => { vivo = false; };
  }, [project]);
  async function esquecer(id: string) {
    try { await native('resumo_esquecer', { conversation: id }); setLista(prev => prev?.filter(r => r.conversation !== id) ?? null); } catch (e) { setError(errorText(e)); }
  }
  return <div className="group-row stacked">
    <span className="row-title">Conversas que a Ayla lembra</span>
    <span className="row-hint">Resumos guardados neste computador e usados só em respostas feitas aqui, quando você retoma um assunto. Nunca vão à nuvem.</span>
    {error && <p role="alert" className="app-error">{error}</p>}
    {lista && !lista.length && <p className="row-hint">Nenhuma ainda. A Ayla resume as conversas nas pausas.</p>}
    {!!lista?.length && <button className="link-button" onClick={() => setAberto(v => !v)}>{aberto ? 'Esconder' : `Ver ${lista.length} ${lista.length === 1 ? 'conversa' : 'conversas'}`}</button>}
    {aberto && <ul className="memory-list">{lista?.map(r => <li key={r.conversation}>
      <p><strong>{r.title}</strong> — {r.summary}</p>
      <small>{new Date(r.updated_at * 1000).toLocaleDateString('pt-BR')}</small>
      <div className="memory-actions"><Confirm question="Esquecer o resumo desta conversa? A conversa continua guardada." confirm="Esquecer" onConfirm={() => void esquecer(r.conversation)}>Esquecer</Confirm></div>
    </li>)}</ul>}
  </div>;
}
