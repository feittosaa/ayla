/** Duas janelas da Ayla (a Ayla e a Athena separada) no mesmo processo disputam a seleção primária do
 * Linux: quando uma janela passa a ter texto selecionado, a outra, que ainda segurava a seleção, recebe o aviso
 * de perda e o WebKitGTK desfaz a seleção da janela que está em foco. Resultado: Ctrl+A numa janela
 * "pisca" e some se a outra tinha algo selecionado. Aqui, ao perder o foco a janela solta a seleção (guardando-a)
 * e a devolve ao ganhar o foco; assim só a janela em foco segura a seleção. Os editores (CodeMirror) repõem a
 * seleção no DOM logo depois do blur; enquanto a janela está sem foco, isso é desfeito de novo. */
export function installSelectionHandoff() {
  let held: Range | null = null;
  let away = false;
  const release = () => {
    const selection = window.getSelection();
    if (!selection || selection.rangeCount === 0 || selection.isCollapsed) return;
    held = selection.getRangeAt(0).cloneRange();
    selection.removeAllRanges();
  };
  document.addEventListener('selectionchange', () => { if (away && !document.hasFocus()) release(); });
  window.addEventListener('blur', () => { away = true; held = null; release(); });
  window.addEventListener('focus', () => {
    away = false;
    const range = held; held = null;
    const selection = window.getSelection();
    if (!range || !selection || !range.startContainer.isConnected || !range.endContainer.isConnected) return;
    if (selection.rangeCount > 0 && !selection.isCollapsed) return;
    selection.removeAllRanges();
    selection.addRange(range);
  });
}
