import { useState } from 'react';
import { errorText, native, type McpAcao } from '../services/Desktop';

/** Ação de um programa conectado (MCP) que muda algo: a Ayla só faz depois da aprovação. */
export default function ChatMcpAcao({ item, indice, conversa, onDecidida }: { item: McpAcao; indice: number; conversa?: string; onDecidida: (item: McpAcao) => void }) {
  const [busy, setBusy] = useState(false); const [error, setError] = useState('');
  async function decidir(aprovar: boolean) {
    if (!conversa) return;
    setBusy(true); setError('');
    try { onDecidida(await native<McpAcao>('mcp_acao', { conversa, indice, aprovar })); } catch (e) { setError(errorText(e)); } finally { setBusy(false); }
  }
  const args = Object.entries(item.argumentos ?? {});
  return <div className="route-ask" role="group" aria-label={`Ação de ${item.nome_servidor}`}>
    <p><b>{item.nome_servidor}</b> · {item.ferramenta}{item.descricao ? ` — ${item.descricao}` : ''}</p>
    {args.length > 0 && <ul className="route-ask-notes">{args.map(([k, v]) => <li key={k}><code>{k}</code>: {typeof v === 'string' ? v : JSON.stringify(v)}</li>)}</ul>}
    {error && <p role="alert" className="app-error">{error}</p>}
    {!item.estado ? <div className="button-row">
      <button type="button" disabled={busy} onClick={() => void decidir(true)}>{busy ? 'Fazendo…' : 'Aprovar'}</button>
      <button type="button" disabled={busy} onClick={() => void decidir(false)}>Recusar</button>
    </div> : <p className="route-ask-hint">{item.estado === 'feita' ? `Feito.${item.resultado ? ` ${item.resultado.slice(0, 400)}` : ''}` : item.estado === 'recusada' ? 'Recusada: nada foi feito.' : `Não deu certo: ${item.resultado ?? ''}`}</p>}
  </div>;
}
