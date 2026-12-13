/** Segurança dos livros EPUB abertos na Athena.
 *
 * O foliate-js desenha cada capítulo num iframe da mesma origem da Ayla. Nenhum script do livro
 * pode rodar ali (alcançaria a ponte com o núcleo): arquivos de script nem carregam, cada página
 * (X)HTML recebe uma política que bloqueia scripts e rede, e SVGs perdem scripts e eventos.
 */
const BOOK_CSP = "default-src 'none'; img-src blob: data:; style-src blob: data: 'unsafe-inline'; font-src blob: data:; media-src blob: data:";
const COMMENTS = /<!--[\s\S]*?(?:-->|$)/g;
/** Tag de abertura do elemento raiz (fora de declarações e instruções), com atributos entre aspas. */
const ROOT = /<(?![?!/])[A-Za-z][^\s/>]*(?:\s+[^\s=/>]+(?:\s*=\s*(?:"[^"]*"|'[^']*'))?)*\s*>/;
/** A política vem antes de qualquer conteúdo do capítulo. Comentários saem antes (um `<head>`
 * dentro de um comentário levava a política para dentro dele). HTML: no começo (depois do
 * DOCTYPE), e o parser a põe no head antes de tudo. XHTML: logo depois da tag raiz. */
export function withPolicy(source: string, type = 'text/html') {
  const meta = `<meta http-equiv="Content-Security-Policy" content="${BOOK_CSP}"/>`;
  const text = source.replace(COMMENTS, '');
  if (!/xml/i.test(type)) {
    const doctype = /^\s*<!doctype[^>]*>/i.exec(text)?.[0] ?? '';
    return doctype + meta + text.slice(doctype.length);
  }
  const root = ROOT.exec(text);
  if (!root) return meta + text;
  const at = root.index + root[0].length;
  return `${text.slice(0, at)}<head xmlns="http://www.w3.org/1999/xhtml">${meta}</head>${text.slice(at)}`;
}
/** `javascript:` mesmo com espaços, tabs ou controles no meio (o navegador os ignora). */
const SCRIPT_URL = /j\s*a\s*v\s*a\s*s\s*c\s*r\s*i\s*p\s*t\s*:/i;
export function cleanSvg(svg: string) {
  const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
  // Animações (SMIL) trocam atributos depois da limpeza, inclusive para um `javascript:`.
  doc.querySelectorAll('script, foreignObject, animate, set, animateMotion, animateTransform, discard').forEach(node => node.remove());
  for (const node of doc.querySelectorAll('*')) {
    for (const attribute of [...node.attributes]) {
      const value = Array.from(attribute.value).filter(c => c.charCodeAt(0) > 31).join('');
      if (attribute.name.toLowerCase().startsWith('on') || SCRIPT_URL.test(value)) node.removeAttribute(attribute.name);
    }
  }
  return new XMLSerializer().serializeToString(doc);
}
