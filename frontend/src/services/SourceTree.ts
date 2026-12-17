/** Fontes do projeto em árvore: raiz (pasta da Iris, cofre da Athena) › pastas › notas e imagens. */

export type SourceItem = { kind: string; root: string; path: string; name: string };
/** Nó da árvore: `item` existe quando dá para conectar; pastas só de passagem (ex.: pasta de notas
 * da Athena) não têm. */
export type SourceNode<T extends SourceItem = SourceItem> = { key: string; label: string; item?: T; children: SourceNode<T>[] };

const collator = new Intl.Collator('pt-BR', { numeric: true, sensitivity: 'base' });

export function sourceTree<T extends SourceItem>(items: T[]): SourceNode<T>[] {
  const top: SourceNode<T>[] = [];
  const byKey = new Map<string, SourceNode<T>>();
  const node = (key: string, label: string, siblings: SourceNode<T>[]) => {
    let found = byKey.get(key);
    if (!found) { found = { key, label, children: [] }; byKey.set(key, found); siblings.push(found); }
    return found;
  };
  for (const item of items) {
    // Bases do catálogo e raízes: um nó no topo.
    const root = node(item.root, item.path ? item.root : item.name, top);
    if (!item.path) { root.item = item; root.label = item.name; continue; }
    // Imagens da Iris chegam com a chave "raiz|caminho".
    const path = item.path.startsWith(`${item.root}|`) ? item.path.slice(item.root.length + 1) : item.path;
    const parts = path.split('/').filter(Boolean);
    let at = root;
    parts.forEach((part, i) => { at = node(`${item.root}\u0000${parts.slice(0, i + 1).join('/')}`, part, at.children); });
    at.item = item;
    if (item.kind === 'image' && item.name) at.label = item.name;
  }
  const sort = (list: SourceNode<T>[]) => {
    // Pastas (com filhos) antes dos arquivos, cada grupo em ordem alfabética.
    const file = (n: SourceNode<T>) => Number(!n.children.length && !['folder', 'vault'].includes(n.item?.kind ?? 'folder'));
    list.sort((a, b) => file(a) - file(b) || collator.compare(a.label, b.label));
    for (const n of list) sort(n.children);
  };
  sort(top);
  return top;
}
