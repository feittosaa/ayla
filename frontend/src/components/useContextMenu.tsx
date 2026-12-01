import { useCallback, useState, type MouseEvent as ReactMouseEvent, type ReactNode } from 'react';
import ContextMenu from './ContextMenu';

/** Item do menu de contexto. Com `confirm`, o clique pede confirmação no próprio menu (dois passos). */
export type MenuItem = {
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
  /** Pergunta de confirmação; o botão de confirmar usa `confirmLabel` (padrão: o próprio rótulo). */
  confirm?: string;
  confirmLabel?: string;
} | 'separator';

export type MenuState = { x: number; y: number; items: MenuItem[]; label: string };

/** Menu do clique direito, no lugar do clique: Esc, clique fora, rolar ou trocar de janela fecham;
 * setas e Enter escolhem. Uso: `const menu = useContextMenu();` → `onContextMenu={menu.open(items, rótulo)}`
 * e `{menu.element}` uma vez no componente. */
export function useContextMenu() {
  const [state, setState] = useState<MenuState | null>(null);
  const close = useCallback(() => setState(null), []);
  const open = useCallback((items: MenuItem[] | (() => MenuItem[]), label: string) => (event: ReactMouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    const list = typeof items === 'function' ? items() : items;
    if (!list.some(i => i !== 'separator')) return;
    setState({ x: event.clientX, y: event.clientY, items: list, label });
  }, []);
  const element = state ? <ContextMenu key={`${state.x},${state.y}`} {...state} onClose={close} /> : null;
  return { open, close, element };
}

