import { useCallback, useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import Confirm from './Confirm';
import { native, errorText, type Perfil } from '../services/Desktop';

const LIMITE = 1500;

/** "O que a Ayla sabe de você": o perfil vivo, escrito a partir das memórias, editável e restaurável. */
export default function MemoryPerfil() {
  const [perfil, setPerfil] = useState<Perfil | null>(null);
  const [rascunho, setRascunho] = useState<string | null>(null);
  const [error, setError] = useState(''); const [busy, setBusy] = useState(false);
  const load = useCallback(async () => { try { setPerfil(await native<Perfil>('perfil_ler')); } catch (e) { setError(errorText(e)); } }, []);
  useEffect(() => {
    void load();
    const stop = listen('perfil-atualizado', () => void load());
    return () => { void stop.then(f => f()); };
  }, [load]);
  async function act(comando: 'perfil_salvar' | 'perfil_restaurar', args: Record<string, unknown> = {}) {
    setBusy(true); setError('');
    try { setPerfil(await native<Perfil>(comando, args)); setRascunho(null); } catch (e) { setError(errorText(e)); } finally { setBusy(false); }
  }
  const nuvem = !perfil?.texto ? '' : perfil.pendente ? 'Conferindo o que pode ir à nuvem; até lá, o perfil fica neste computador.'
    : perfil.retido ? 'Nada do perfil vai à nuvem: a conferência achou algo pessoal.'
      : perfil.publico ? 'À nuvem vai só a parte sem dados pessoais (estilo, idioma, projetos e forma de trabalhar).' : 'Nada do perfil vai à nuvem.';
  return <div className="group-row stacked">
    <span className="row-title">O que a Ayla sabe de você</span>
    <span className="row-hint">Escrito pela Ayla a partir das memórias e usado em todas as respostas. {perfil?.editado ? 'Você editou este texto; a Ayla não o muda sozinha.' : 'Ela o atualiza sozinha quando aprende algo novo.'}</span>
    {error && <p role="alert" className="app-error">{error}</p>}
    {rascunho !== null ? <form className="memory-list" onSubmit={e => { e.preventDefault(); void act('perfil_salvar', { texto: rascunho }); }}>
      <textarea aria-label="Editar perfil" rows={8} maxLength={LIMITE} value={rascunho} onChange={e => setRascunho(e.target.value)} />
      <div className="button-row"><button className="primary-action" disabled={busy}>Salvar</button><button type="button" onClick={() => setRascunho(null)}>Cancelar</button></div>
    </form> : <>
      <p className="perfil-texto">{perfil?.texto || 'Ainda não há o bastante para um perfil. Ele aparece conforme a Ayla aprende sobre você nas conversas.'}</p>
      {nuvem && <small className="row-hint">{nuvem}</small>}
      <div className="memory-actions">
        <button disabled={busy || !perfil} onClick={() => setRascunho(perfil?.texto ?? '')}>Editar</button>
        {perfil?.editado && <Confirm disabled={busy} question="Voltar ao perfil automático? A Ayla reescreve o texto a partir das memórias e sua edição se perde." confirm="Restaurar" onConfirm={() => void act('perfil_restaurar')}>Restaurar</Confirm>}
      </div>
    </>}
  </div>;
}
