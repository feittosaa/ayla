/** Comparação de duas versões de um texto, linha a linha, para mostrar lado a lado (como no Git). */

export type Side = { n: number; text: string };
/** Uma linha da tela: igual dos dois lados, só antes (removida), só agora (adicionada) ou alterada
 * (a de antes ao lado da de agora). */
export type Row = { kind: 'same' | 'removed' | 'added' | 'changed'; left?: Side; right?: Side };
/** Trecho igual escondido entre alterações (clicável para mostrar). */
export type Gap = { kind: 'gap'; rows: Row[] };

const lines = (text: string) => { const out = text.replace(/\r\n/g, '\n').split('\n'); if (out.at(-1) === '') out.pop(); return out; };

/** Operações mínimas (Myers): 'same', 'del' (só antes) e 'add' (só agora), na ordem do texto. */
export function diffLines(a: string[], b: string[]): { op: 'same' | 'del' | 'add'; a?: number; b?: number }[] {
  const n = a.length, m = b.length, max = n + m;
  const v: number[] = new Array(2 * max + 2).fill(0);
  const trace: number[][] = [];
  let found = false;
  for (let d = 0; d <= max && !found; d++) {
    trace.push(v.slice());
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[max + k - 1] < v[max + k + 1]) ? v[max + k + 1] : v[max + k - 1] + 1;
      let y = x - k;
      while (x < n && y < m && a[x] === b[y]) { x++; y++; }
      v[max + k] = x;
      if (x >= n && y >= m) { found = true; break; }
    }
  }
  // Volta pelo caminho, do fim para o começo.
  const out: { op: 'same' | 'del' | 'add'; a?: number; b?: number }[] = [];
  let x = n, y = m;
  for (let d = trace.length - 1; d >= 0; d--) {
    const vv = trace[d]; const k = x - y;
    const prevK = k === -d || (k !== d && vv[max + k - 1] < vv[max + k + 1]) ? k + 1 : k - 1;
    const px = vv[max + prevK], py = px - prevK;
    while (x > px && y > py) { x--; y--; out.push({ op: 'same', a: x, b: y }); }
    if (d === 0) break;
    if (x === px) { y--; out.push({ op: 'add', b: y }); } else { x--; out.push({ op: 'del', a: x }); }
  }
  return out.reverse();
}

/** As linhas lado a lado: um bloco removido seguido de um adicionado vira linhas alteradas (pareadas). */
export function sideBySide(before: string | null, after: string | null): Row[] {
  const a = before === null ? [] : lines(before), b = after === null ? [] : lines(after);
  const rows: Row[] = [];
  let dels: number[] = [], adds: number[] = [];
  const flush = () => {
    const pairs = Math.min(dels.length, adds.length);
    for (let i = 0; i < pairs; i++) rows.push({ kind: 'changed', left: { n: dels[i] + 1, text: a[dels[i]] }, right: { n: adds[i] + 1, text: b[adds[i]] } });
    for (const i of dels.slice(pairs)) rows.push({ kind: 'removed', left: { n: i + 1, text: a[i] } });
    for (const i of adds.slice(pairs)) rows.push({ kind: 'added', right: { n: i + 1, text: b[i] } });
    dels = []; adds = [];
  };
  for (const step of diffLines(a, b)) {
    if (step.op === 'del') dels.push(step.a!);
    else if (step.op === 'add') adds.push(step.b!);
    else { flush(); rows.push({ kind: 'same', left: { n: step.a! + 1, text: a[step.a!] }, right: { n: step.b! + 1, text: b[step.b!] } }); }
  }
  flush();
  return rows;
}

/** Esconde trechos iguais longos, deixando `context` linhas em volta de cada alteração. */
export function collapse(rows: Row[], context = 3): (Row | Gap)[] {
  const near = rows.map(() => false);
  rows.forEach((r, i) => { if (r.kind !== 'same') for (let j = Math.max(0, i - context); j <= Math.min(rows.length - 1, i + context); j++) near[j] = true; });
  const out: (Row | Gap)[] = [];
  let hidden: Row[] = [];
  const close = () => { if (hidden.length > 1) out.push({ kind: 'gap', rows: hidden }); else out.push(...hidden); hidden = []; };
  rows.forEach((r, i) => { if (r.kind === 'same' && !near[i]) hidden.push(r); else { close(); out.push(r); } });
  close();
  return out;
}

/** Partes de uma linha alterada: o começo e o fim iguais ficam normais, o meio é o que mudou. */
export function changedSpan(before: string, after: string) {
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let end = 0;
  while (end < before.length - start && end < after.length - start && before[before.length - 1 - end] === after[after.length - 1 - end]) end++;
  return { start, beforeEnd: before.length - end, afterEnd: after.length - end };
}

/** Quantas linhas saíram e entraram (alterada conta como uma de cada). */
export function counts(rows: Row[]) {
  let removed = 0, added = 0;
  for (const r of rows) { if (r.kind === 'removed' || r.kind === 'changed') removed++; if (r.kind === 'added' || r.kind === 'changed') added++; }
  return { removed, added };
}
