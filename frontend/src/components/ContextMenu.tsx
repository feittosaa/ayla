import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { MenuItem, MenuState } from './useContextMenu';

/** Menu do clique direito, no lugar do clique (ver `useContextMenu`). */
export default function ContextMenu({ x, y, items, label, onClose }: MenuState & { onClose: () => void }) {
  const menu = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState({ left: x, top: y });
  const [asking, setAsking] = useState<Exclude<MenuItem, 'separator'> | null>(null);
  // Não passa da borda da janela: abre para a esquerda ou para cima quando falta espaço.
  useLayoutEffect(() => {
    const el = menu.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setPosition({ left: Math.max(4, Math.min(x, window.innerWidth - width - 4)), top: Math.max(4, Math.min(y, window.innerHeight - height - 4)) });
  }, [x, y, asking]);
  useEffect(() => {
    menu.current?.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus();
  }, [asking]);
  useEffect(() => {
    const outside = (e: Event) => { if (!menu.current?.contains(e.target as Node)) onClose(); };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); if (asking) setAsking(null); else onClose(); return; }
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      e.preventDefault();
      const buttons = [...(menu.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];
      const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
      buttons[(at + (e.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length]?.focus();
    };
    window.addEventListener('pointerdown', outside, true);
    window.addEventListener('contextmenu', outside, true);
    window.addEventListener('keydown', key, true);
    window.addEventListener('blur', onClose);
    window.addEventListener('resize', onClose);
    window.addEventListener('wheel', onClose, { passive: true });
    return () => {
      window.removeEventListener('pointerdown', outside, true);
      window.removeEventListener('contextmenu', outside, true);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('blur', onClose);
      window.removeEventListener('resize', onClose);
      window.removeEventListener('wheel', onClose);
    };
  }, [onClose, asking]);
  const choose = (item: Exclude<MenuItem, 'separator'>) => {
    if (item.confirm && !asking) { setAsking(item); return; }
    onClose();
    item.onSelect();
  };
  return <div ref={menu} className="context-menu" role="menu" aria-label={label} style={position} onContextMenu={e => e.preventDefault()}>
    {asking
      ? <div className="context-menu-confirm" role="group" aria-label="Confirmar">
          <p>{asking.confirm}</p>
          <div className="row-actions">
            <button className="danger-action" role="menuitem" onClick={() => choose(asking)}>{asking.confirmLabel ?? asking.label.replace(/…$/, '')}</button>
            <button className="ghost-button" role="menuitem" onClick={() => setAsking(null)}>Cancelar</button>
          </div>
        </div>
      : items.map((item, k) => item === 'separator'
        ? <hr key={`sep-${k}`} className="context-menu-separator" />
        : <button key={item.label} role="menuitem" className={item.danger ? 'context-menu-item danger' : 'context-menu-item'} disabled={item.disabled} onClick={() => choose(item)}>
            <span className="context-menu-icon" aria-hidden="true">{item.icon}</span>{item.label}
          </button>)}
  </div>;
}
