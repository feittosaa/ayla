import test from 'node:test';
import assert from 'node:assert/strict';
import { citacoes, comoNota } from '../src/services/OdinTexto.ts';

const fontes = [
  { n: 1, url: 'https://a.com/x', titulo: 'Guia A', dominio: 'a.com', motores: ['Bing'], estado: 'citada' },
  { n: 2, url: 'https://b.org/y', titulo: '', dominio: 'b.org', motores: [], estado: 'citada' },
  { url: 'https://c.net/', titulo: 'Bloqueada', dominio: 'c.net', motores: [], estado: 'bloqueada' },
];

test('citações viram links para a fonte; números sem fonte e links prontos ficam como estão', () => {
  const t = citacoes('Café a 92 °C [1][2]. Outra [9]. Link [3](https://z.com).', fontes);
  assert.equal(t, 'Café a 92 °C [\\[1\\]](https://a.com/x)[\\[2\\]](https://b.org/y). Outra [9]. Link [3](https://z.com).');
});

test('nota da Athena leva o relatório e só as fontes citadas', () => {
  const nota = comoNota({ id: 'p', tipo: 'pesquisa', titulo: 'Café', criada: 0, pergunta: 'café coado', nivel: 'rapida', estado: 'pronta', relatorio: 'Resumo [1].\n', origem: '', consultas: [], fontes, medidas: {} });
  assert.match(nota, /^Resumo \[1\]\.\n\n## Fontes\n\n1\. \[Guia A\]\(https:\/\/a\.com\/x\)\n2\. \[b\.org\]\(https:\/\/b\.org\/y\)\n/);
  assert.ok(!nota.includes('c.net'));
  assert.match(nota, /Pesquisa do Odin \(Rápida\)/);
});
