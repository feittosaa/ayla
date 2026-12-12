/** Barras laterais (`.conversation-list`): a barra de rolagem só aparece enquanto a pessoa rola. */
export function installScrollbarAoRolar() {
  const timers = new WeakMap<HTMLElement, number>();
  document.addEventListener('scroll', e => {
    const el = e.target;
    if (!(el instanceof HTMLElement) || !el.classList.contains('conversation-list')) return;
    el.classList.add('rolando');
    window.clearTimeout(timers.get(el));
    timers.set(el, window.setTimeout(() => el.classList.remove('rolando'), 900));
  }, { capture: true, passive: true });
}
