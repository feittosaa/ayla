import { useEffect, useState } from 'react';
import Confirm from './Confirm';
import { native, errorText } from '../services/Desktop';

type Ferramenta = { nome: string; descricao: string; leitura: boolean };
type Servidor = { id: string; nome: string; tipo: 'local' | 'remoto'; comando: string; argumentos: string[]; url: string; ativo: boolean; ferramentas: Ferramenta[]; erro: string };
const vazio: Servidor = { id: '', nome: '', tipo: 'local', comando: '', argumentos: [], url: '', ativo: true, ferramentas: [], erro: '' };

/** Servidores MCP que a Ayla usa (decisão do usuário, 12/12/2026, opção C). Ferramentas só de
 * leitura rodam direto; as que mudam algo pedem aprovação num cartão na conversa. */
export default function McpServidores() {
  const [lista, setLista] = useState<Servidor[] | null>(null);
  const [form, setForm] = useState<Servidor | null>(null); const [args, setArgs] = useState(''); const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false); const [error, setError] = useState('');
  useEffect(() => {
    let vivo = true;
    native<Servidor[]>('mcp_servidores').then(l => { if (vivo) setLista(l); }).catch(e => { if (vivo) setError(errorText(e)); });
    return () => { vivo = false; };
  }, []);
  async function act(work: () => Promise<unknown>) {
    setBusy(true); setError('');
    try { await work(); setLista(await native<Servidor[]>('mcp_servidores')); } catch (e) { setError(errorText(e)); } finally { setBusy(false); }
  }
  const salvar = (s: Servidor, argumentos: string[]) => act(async () => {
    await native('mcp_servidor_salvar', { servidor: { ...s, argumentos }, token: token || null });
    setForm(null); setToken(''); setArgs('');
  });
  return <div className="advanced-block"><h3>Ferramentas de outros programas (MCP)</h3>
    <p>A Ayla pode usar ferramentas de servidores MCP: programas deste computador ou serviços na internet. Ferramentas que só leem rodam sozinhas; as que mudam algo (enviar, criar, apagar) mostram um cartão para você aprovar. O que for pessoal não é enviado ao servidor, e o resultado só vai à nuvem depois da conferência neste computador.</p>
    {error && <p role="alert" className="app-error">{error}</p>}
    {lista && !lista.length && !form && <p className="row-hint">Nenhum servidor adicionado.</p>}
    {!!lista?.length && <ul className="memory-list">{lista.map(s => <li key={s.id}>
      <p><strong>{s.nome}</strong> · {s.tipo === 'local' ? `comando ${s.comando}` : s.url} · {s.erro ? `erro: ${s.erro}` : `${s.ferramentas.length} ${s.ferramentas.length === 1 ? 'ferramenta' : 'ferramentas'}`}</p>
      {s.ferramentas.length > 0 && <small>{s.ferramentas.map(f => `${f.nome}${f.leitura ? '' : ' (pede aprovação)'}`).join(' · ')}</small>}
      <div className="memory-actions">
        <label className="check"><input type="checkbox" checked={s.ativo} disabled={busy} onChange={e => void act(() => native('mcp_servidor_ativo', { id: s.id, ativo: e.target.checked }))} />Usar</label>
        <button type="button" disabled={busy} onClick={() => void salvar(s, s.argumentos)}>Atualizar ferramentas</button>
        <Confirm disabled={busy} question={`Remover "${s.nome}"? A Ayla deixa de usar as ferramentas dele e o token guardado sai do cofre.`} confirm="Remover" onConfirm={() => void act(() => native('mcp_servidor_remover', { id: s.id }))}>Remover</Confirm>
      </div>
    </li>)}</ul>}
    {form ? <form className="memory-list" onSubmit={e => { e.preventDefault(); void salvar(form, args.trim() ? args.trim().split(/\s+/) : []); }}>
      <label>Nome<input value={form.nome} onChange={e => setForm({ ...form, nome: e.target.value })} placeholder="Ex.: GitHub" /></label>
      <label>Tipo<select value={form.tipo} onChange={e => setForm({ ...form, tipo: e.target.value as Servidor['tipo'] })}><option value="local">Programa deste computador</option><option value="remoto">Serviço na internet (https)</option></select></label>
      {form.tipo === 'local' ? <>
        <label>Comando<input value={form.comando} onChange={e => setForm({ ...form, comando: e.target.value })} placeholder="Ex.: npx" /></label>
        <label>Argumentos<input value={args} onChange={e => setArgs(e.target.value)} placeholder="Ex.: -y @modelcontextprotocol/server-filesystem /home/eu/Documentos" /></label>
      </> : <>
        <label>Endereço<input value={form.url} onChange={e => setForm({ ...form, url: e.target.value })} placeholder="https://…/mcp" /></label>
        <label>Token (opcional, vai para o cofre do sistema)<input type="password" value={token} onChange={e => setToken(e.target.value)} /></label>
      </>}
      <div className="button-row"><button className="primary-action" disabled={busy}>{busy ? 'Conectando…' : 'Adicionar'}</button><button type="button" onClick={() => setForm(null)}>Cancelar</button></div>
    </form> : <button type="button" disabled={busy} onClick={() => { setForm({ ...vazio }); setArgs(''); setToken(''); }}>Adicionar servidor</button>}
  </div>;
}
