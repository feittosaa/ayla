import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import Confirm from './Confirm';
import { native, errorText } from '../services/Desktop';

type Estado = 'pendente' | 'permitido' | 'recusado';
type Lista = { comando: string; clientes: Record<string, Estado> };
const rotulos: Record<Estado, string> = { pendente: 'esperando você', permitido: 'permitido', recusado: 'recusado' };

/** Programas conectados por MCP (decisão do usuário, 12/12/2026, opção A): só leitura de trechos
 * conferidos das notas e das memórias públicas; cada programa é autorizado aqui. */
export default function McpSettings() {
  const [dados, setDados] = useState<Lista | null>(null);
  const [error, setError] = useState(''); const [copiado, setCopiado] = useState(false);
  useEffect(() => {
    let vivo = true;
    const ler = () => native<Lista>('mcp_clientes').then(d => { if (vivo) setDados(d); }).catch(e => { if (vivo) setError(errorText(e)); });
    void ler();
    const stop = listen('mcp-pedido', () => void ler());
    return () => { vivo = false; void stop.then(f => f()); };
  }, []);
  async function definir(cliente: string, estado: Estado | 'remover') {
    setError('');
    try { await native('mcp_cliente_definir', { cliente, estado }); setDados(await native<Lista>('mcp_clientes')); } catch (e) { setError(errorText(e)); }
  }
  const clientes = Object.entries(dados?.clientes ?? {});
  return <div className="advanced-block"><h3>Programas conectados (MCP)</h3>
    <p>Outros assistentes, como o Claude Code ou o Claude Desktop, podem buscar trechos das suas notas da Athena e as memórias marcadas como públicas. Cada trecho é conferido neste computador e o que parecer pessoal fica retido. Finanças, fotos, arquivos e fichas nunca saem. Lembre que o programa conectado pode mandar o que recebe para a nuvem dele.</p>
    {dados && <p>Comando para o programa: <code>{dados.comando}</code> <button type="button" className="ghost-button" onClick={() => void navigator.clipboard.writeText(dados.comando).then(() => setCopiado(true))}>{copiado ? 'Copiado' : 'Copiar'}</button></p>}
    {error && <p role="alert" className="app-error">{error}</p>}
    {dados && !clientes.length && <p className="row-hint">Nenhum programa pediu acesso ainda. Na primeira vez, a Ayla avisa e o pedido aparece aqui.</p>}
    {clientes.length > 0 && <ul className="memory-list">{clientes.map(([nome, estado]) => <li key={nome}>
      <p><strong>{nome}</strong> · {rotulos[estado]}</p>
      <div className="memory-actions">
        {estado !== 'permitido' && <button type="button" onClick={() => void definir(nome, 'permitido')}>Permitir</button>}
        {estado !== 'recusado' && <button type="button" onClick={() => void definir(nome, 'recusado')}>Recusar</button>}
        <Confirm question={`Remover "${nome}"? Se ele pedir de novo, a Ayla pergunta outra vez.`} confirm="Remover" onConfirm={() => void definir(nome, 'remover')}>Remover</Confirm>
      </div>
    </li>)}</ul>}
  </div>;
}
