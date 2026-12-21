import { useCallback, useEffect, useLayoutEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { errorText, native, type Snapshot } from '../services/Desktop';
import { DEFAULT_APPEARANCE, applyAppearance, useMode, type Appearance } from '../services/Appearance';
import BrandMark from './BrandMark';
import './UrgentModal.css';

type Urgent = { id: string; text: string; label: string; late: boolean };

/** Janela própria dos lembretes urgentes (pedido do usuário, 21/12/2026): grande, no centro da
 * tela, sem abrir a Ayla. Feito encerra só esta ocorrência; adiar traz o modal de volta depois.
 * Fechada sem resposta, volta no próximo início da Ayla. */
export default function UrgentModal() {
  const [items, setItems] = useState<Urgent[] | null>(null); const [error, setError] = useState('');
  const [look, setLook] = useState<Appearance>(DEFAULT_APPEARANCE);
  const mode = useMode(look);
  useLayoutEffect(() => { applyAppearance(look, mode); document.documentElement.dataset.mode = mode; }, [look, mode]);
  useEffect(() => { void native<Snapshot>('desktop_snapshot').then(s => setLook(s.preferences.appearance)).catch(() => {}); }, []);

  const load = useCallback(() => {
    void native<Urgent[]>('urgent_list').then(list => {
      setItems(list);
      if (!list.length) void getCurrentWindow().close();
    }).catch(e => setError(errorText(e)));
  }, []);
  useEffect(() => {
    load();
    const offs = [listen('urgent-updated', load), listen('reminders-updated', load)];
    return () => { offs.forEach(off => void off.then(f => f())); };
  }, [load]);

  // Mostra a janela (criada escondida) depois que o lembrete entrou na página. Escondida, ela não
  // dispara requestAnimationFrame; por isso um efeito e não um quadro de animação.
  const ready = Boolean(items?.length);
  useEffect(() => { if (ready) void getCurrentWindow().show(); }, [ready]);

  const answer = (id: string, snooze?: number) => {
    setError('');
    void native('urgent_answer', { id, snooze: snooze ?? null }).then(load).catch(e => setError(errorText(e)));
  };

  const first = items?.[0];
  return <main className="urgent" role="alertdialog" aria-modal="true" aria-labelledby="urgent-text" aria-describedby="urgent-when">
    <header className="urgent-head" data-tauri-drag-region>
      <BrandMark name="ayla" size={22} variant={look.icon_ayla} /><span data-tauri-drag-region>Lembrete urgente</span>
      {items && items.length > 1 && <small>{items.length} à espera</small>}
    </header>
    {first && <section className="urgent-body">
      <p id="urgent-when" className="urgent-when">{first.late ? `Era para ${first.label}` : first.label}</p>
      <h1 id="urgent-text">{first.text}</h1>
    </section>}
    {first && <footer className="urgent-actions">
      <button className="urgent-done" autoFocus onClick={() => answer(first.id)}>Feito</button>
      <button className="urgent-later" onClick={() => answer(first.id, 10)}>Adiar 10 min</button>
      <button className="urgent-later" onClick={() => answer(first.id, 60)}>Adiar 1 h</button>
    </footer>}
    {error && <p role="alert" className="urgent-error">{error}</p>}
  </main>;
}
