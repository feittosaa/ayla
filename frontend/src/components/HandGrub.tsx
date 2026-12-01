import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import Confirm from './Confirm';
import { CloseIcon, FileIcon, RefreshIcon } from './Icons';
import { errorText, native } from '../services/Desktop';

type Tema = { id: string; nome: string; descricao: string; instalado: boolean; tem_preview: boolean };
type Estado = { pasta: string; ativo: string | null; temas: Tema[] };
type Resultado = { ativo: string; saida: string };
type RepoMudanca = { caminho: string; estado: 'modificado' | 'novo' | 'apagado' | 'renomeado' | 'fora' };
type Repo = { pasta: string; ramo: string; remoto: string | null; endereco: string | null; a_enviar: number; a_trazer: number; mudancas: RepoMudanca[] };
type Sync = { commit: boolean; trazidos: number; enviados: number };
const hoje = () => new Date().toLocaleDateString('pt-BR');
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
const ROTULO: Record<RepoMudanca['estado'], string> = { modificado: 'mudou', renomeado: 'renomeado', novo: 'novo', fora: 'novo', apagado: 'apagado' };

/** Tema do GRUB: os temas da pasta `~/grub-themes` com a captura de cada um, qual está em uso e um
 * botão para aplicar (o `sudo` pede a senha num modal; ela só passa pelo sudo, nunca é guardada). */
export default function HandGrub({ active }: { active: boolean }) {
  const [estado, setEstado] = useState<Estado | null>(null);
  const [sel, setSel] = useState('');
  const [previews, setPreviews] = useState<Record<string, string>>({});
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState('');
  const [saida, setSaida] = useState('');
  const [error, setError] = useState('');
  const [repo, setRepo] = useState<Repo | null>(null);
  const [repoErro, setRepoErro] = useState('');
  const [message, setMessage] = useState(`Atualização pela Ayla em ${hoje()}`);
  const [syncing, setSyncing] = useState(false);
  const [syncNotice, setSyncNotice] = useState('');
  const [syncError, setSyncError] = useState('');
  const asked = useRef(new Set<string>());
  const loadRepo = useCallback(() => native<Repo>('hand_grub_repo').then(r => { setRepo(r); setRepoErro(''); }).catch(e => { setRepo(null); setRepoErro(errorText(e)); }), []);
  const load = useCallback(() => native<Estado>('hand_grub_estado').then(e => {
    setEstado(e); setError('');
    setSel(cur => e.temas.some(t => t.id === cur) ? cur : e.ativo && e.temas.some(t => t.id === e.ativo) ? e.ativo : e.temas[0]?.id ?? '');
  }).catch(e => setError(errorText(e))), []);
  useEffect(() => { if (active) { void load(); void loadRepo(); } }, [active, load, loadRepo]);
  // As capturas vêm uma a uma (cada uma é uma imagem inteira); a do tema escolhido vem primeiro.
  useEffect(() => {
    if (!estado) return;
    const ordem = [...estado.temas].sort((a, b) => Number(b.id === sel) - Number(a.id === sel));
    let alive = true;
    void (async () => {
      for (const t of ordem) {
        if (!alive) return;
        if (!t.tem_preview || asked.current.has(t.id)) continue;
        asked.current.add(t.id);
        try { const url = await native<string>('hand_grub_preview', { id: t.id }); if (alive) setPreviews(p => ({ ...p, [t.id]: url })); }
        catch { asked.current.delete(t.id); }
      }
    })();
    return () => { alive = false; };
  }, [estado, sel]);

  if (!estado) return <div className="hand-panel">{error ? <p role="alert" className="app-error">{error}</p> : <p role="status" className="panel-muted">Lendo os temas…</p>}</div>;
  const tema = estado.temas.find(t => t.id === sel);
  const emUso = !!tema && tema.id === estado.ativo;
  const ativoNome = estado.temas.find(t => t.id === estado.ativo)?.nome ?? estado.ativo;

  async function sync() {
    if (!repo) return;
    setSyncing(true); setSyncNotice(''); setSyncError('');
    try {
      const r = await native<Sync>('hand_grub_sincronizar', { arquivos: repo.mudancas.map(m => m.caminho), mensagem: message });
      const parts = [r.commit ? `commit de ${plural(repo.mudancas.length, 'arquivo', 'arquivos')}` : '', r.trazidos ? `${plural(r.trazidos, 'mudança trazida', 'mudanças trazidas')} do GitHub` : '', r.enviados ? plural(r.enviados, 'commit enviado', 'commits enviados') : ''].filter(Boolean);
      setSyncNotice(parts.length ? `Sincronizado: ${parts.join(', ')}.` : 'Já estava tudo igual ao GitHub.');
      setMessage(`Atualização pela Ayla em ${hoje()}`);
    } catch (e) { setSyncError(errorText(e)); } finally { await Promise.all([loadRepo(), load()]); setSyncing(false); }
  }

  /** Devolve o erro (para o modal mostrar) ou null se deu certo. */
  async function aplicar(senha: string): Promise<string | null> {
    if (!tema) return 'Escolha um tema.';
    setBusy(true); setError(''); setNotice(''); setSaida('');
    try {
      const r = await native<Resultado>('hand_grub_aplicar', { id: tema.id, senha });
      setNotice(`${tema.nome} aplicado. Ele aparece na próxima vez que o computador ligar.`); setSaida(r.saida);
      await load();
      return null;
    } catch (e) { return errorText(e); } finally { setBusy(false); }
  }

  return <div className="hand-panel">
    <div className="hand-search">
      <code className="hand-repo">{estado.pasta.replace(/^\/home\/[^/]+/, '~')} · em uso: {ativoNome ?? 'nenhum (GRUB padrão)'}</code>
      <button className="icon-button" aria-label="Atualizar" data-tip="Atualizar" onClick={() => { void load(); void loadRepo(); }}><RefreshIcon size={16} /></button>
    </div>
    {estado.temas.length === 0 ? <p className="panel-muted">Nenhum tema em {estado.pasta}. Cada pasta precisa de um theme.txt.</p> : <div className="hand-grub">
      <ul className="hand-grub-list" aria-label="Temas">{estado.temas.map(t => <li key={t.id}>
        <button className="hand-grub-item" aria-pressed={t.id === sel} onClick={() => { setSel(t.id); setNotice(''); setSaida(''); }}>
          <span className="hand-grub-thumb">{previews[t.id] ? <img src={previews[t.id]} alt="" /> : null}</span>
          <span className="hand-grub-name"><b>{t.nome}</b>{t.id === estado.ativo && <small className="hand-grub-badge">em uso</small>}</span>
        </button>
      </li>)}</ul>
      {tema && <section className="hand-grub-detail" aria-label={`Tema ${tema.nome}`}>
        <div className="hand-grub-shot">{previews[tema.id] ? <img src={previews[tema.id]} alt={`Captura do tema ${tema.nome}`} /> : <span className="panel-muted">{tema.tem_preview ? 'Abrindo a captura…' : 'Sem captura'}</span>}</div>
        <h3>{tema.nome}{emUso && <small className="hand-grub-badge">em uso</small>}</h3>
        {tema.descricao && <p className="panel-muted">{tema.descricao}</p>}
        <p className="hand-grub-cmd"><code>{tema.id}</code> → copia para /usr/share/grub/themes, ajusta o GRUB_THEME em /etc/default/grub e roda o grub2-mkconfig.</p>
        <div className="row-actions">
          <button className="primary-action" disabled={busy} onClick={() => { setError(''); setNotice(''); setAsking(true); }}>{busy ? 'Aplicando…' : emUso ? 'Reaplicar (atualizar a cópia)' : 'Aplicar este tema'}</button>
        </div>
      </section>}
    </div>}
    <section className="hand-grub-sync" aria-label="Sincronizar com o GitHub">
      <h3>Sincronizar com o GitHub</h3>
      {!repo ? <p className="panel-muted">{repoErro || 'Lendo o repositório…'}</p> : <>
        <code className="hand-repo">{repo.pasta.replace(/^\/home\/[^/]+/, '~')} · {repo.ramo} → {repo.remoto ?? 'sem remoto'}</code>
        <p className="panel-muted">Sincronizar envia os temas abaixo para {repo.endereco ?? 'o remoto'} (pela sua chave SSH) e traz o que mudou lá.{repo.a_enviar || repo.a_trazer ? ` Pelo último contato: ${repo.a_enviar} para enviar, ${repo.a_trazer} para trazer.` : ''}</p>
        {repo.mudancas.length === 0 ? <p className="panel-muted">Nada mudou aqui desde o último commit.</p> : <ul className="hand-dot-files">{repo.mudancas.map(m => <li key={m.caminho}>
          <span className={`hand-dot-file ${m.estado}`}><FileIcon size={14} /><span className="hand-dot-path">{m.caminho}</span><small className="panel-muted">{ROTULO[m.estado]}</small></span>
        </li>)}</ul>}
        {repo.mudancas.length > 0 && <input value={message} aria-label="Mensagem do commit" placeholder="Mensagem do commit" onChange={e => setMessage(e.target.value)} />}
        <div className="row-actions">
          <Confirm className="primary-action" disabled={syncing || !repo.remoto || (repo.mudancas.length > 0 && !message.trim())}
            question={repo.mudancas.length ? `Enviar ${plural(repo.mudancas.length, 'arquivo', 'arquivos')} para ${repo.remoto ?? 'o remoto'} e trazer o que mudou lá?` : `Trazer o que mudou em ${repo.remoto ?? 'o remoto'}?`}
            confirm="Sincronizar" onConfirm={() => void sync()}>{syncing ? 'Sincronizando…' : 'Sincronizar'}</Confirm>
        </div>
      </>}
      {syncNotice && <p role="status" className="hand-done">{syncNotice}</p>}
      {syncError && <p role="alert" className="app-error">{syncError}</p>}
    </section>
    {notice && <p role="status" className="hand-done">{notice}</p>}
    {saida && <pre className="hand-diff hand-grub-out">{saida}</pre>}
    {error && <p role="alert" className="app-error">{error}</p>}
    {asking && tema && <SenhaModal tema={tema.nome} busy={busy} close={() => setAsking(false)} submit={aplicar} />}
  </div>;
}

/** Pede a senha do sudo. O texto sai do estado assim que é enviado; errou, o campo limpa e volta. */
function SenhaModal({ tema, busy, close, submit }: { tema: string; busy: boolean; close: () => void; submit: (senha: string) => Promise<string | null> }) {
  const [senha, setSenha] = useState('');
  const [erro, setErro] = useState('');
  const ref = useRef<HTMLInputElement>(null);
  async function enviar(e: FormEvent) {
    e.preventDefault();
    if (!senha || busy) return;
    const enviada = senha;
    setSenha(''); setErro('');
    const falha = await submit(enviada);
    if (falha === null) close(); else { setErro(falha); ref.current?.focus(); }
  }
  return <div className="dialog-backdrop" onClick={busy ? undefined : close}>
    <form className="dialog hand-dialog" role="dialog" aria-modal="true" aria-labelledby="hand-grub-senha" onSubmit={e => void enviar(e)} onClick={e => e.stopPropagation()} onKeyDown={e => { if (e.key === 'Escape' && !busy) close(); }}>
      <header className="hand-file-head">
        <h2 id="hand-grub-senha">Senha de administrador</h2>
        <button type="button" className="icon-button" aria-label="Fechar" disabled={busy} onClick={close}><CloseIcon size={16} /></button>
      </header>
      <p>Aplicar «{tema}» muda arquivos do sistema e precisa do sudo. A senha vai só para o sudo, uma vez, e não fica guardada.</p>
      <label>Senha<input ref={ref} type="password" autoFocus autoComplete="off" value={senha} disabled={busy} onChange={e => setSenha(e.target.value)} /></label>
      {erro && <p role="alert" className="app-error hand-grub-erro">{erro}</p>}
      <div className="row-actions dialog-actions">
        <button type="button" className="ghost-button" disabled={busy} onClick={close}>Cancelar</button>
        <button type="submit" className="primary-action" disabled={busy || !senha}>{busy ? 'Aplicando…' : 'Aplicar'}</button>
      </div>
    </form>
  </div>;
}
