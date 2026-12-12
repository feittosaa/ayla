import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

// O script do leitor oculto roda no WebKit; aqui só a parte pura (filtrar, eResultado, bloqueado).
const codigo = readFileSync(new URL('../src-tauri/src/core/leitor_oculto.js', import.meta.url), 'utf8');
const contexto = { module: { exports: {} }, URL, atob };
vm.runInNewContext(codigo, contexto);
const { filtrar, eResultado, bloqueado } = contexto.module.exports;

test('leitor junta só os links de fora dos buscadores, sem repetir', () => {
  const itens = filtrar([
    { href: 'https://www.google.com/url?q=https://www.instagram.com/fulano/&sa=U', texto: 'Fulano (@fulano) • Instagram', img: 'https://encrypted-tbn0.gstatic.com/a.jpg' },
    { href: 'https://www.instagram.com/fulano/', texto: 'repetido', img: '' },
    { href: 'https://www.google.com/search?q=outra', texto: 'Mais resultados', img: '' },
    { href: '/preferences', texto: 'Configurações', img: '' },
    { href: 'https://www.bing.com/images/search?q=x', texto: 'Bing', img: '' },
    { href: 'https://x.com/fulano#topo', texto: '', img: 'data:image/png;base64,AA' },
    { href: 'javascript:void(0)', texto: 'nada', img: '' },
  ], 'https://www.google.com/search?udm=26');
  assert.deepEqual(JSON.parse(JSON.stringify(itens)), [
    { titulo: 'Fulano (@fulano) • Instagram', url: 'https://www.instagram.com/fulano/', miniatura: 'https://encrypted-tbn0.gstatic.com/a.jpg' },
    { titulo: 'x.com', url: 'https://x.com/fulano', miniatura: null },
  ]);
});

test('leitor desembrulha os resultados da web do Bing', () => {
  const alvo = 'https://www.instagram.com/fulano/';
  const u = 'a1' + Buffer.from(alvo).toString('base64').replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  const itens = filtrar([
    { href: `https://www.bing.com/ck/a?!&&p=abc&u=${u}&ntb=1`, texto: 'Fulano no Instagram', img: '' },
    { href: 'https://www.bing.com/ck/a?!&&p=abc&u=zz', texto: 'inválido', img: '' },
    { href: 'https://pt.wikipedia.org/wiki/Mona_Lisa', texto: 'Wikipédia\nhttps://pt.wikipedia.org › wiki › Mona_Lisa', img: '' },
  ], 'https://www.bing.com/search?q=Fulano');
  assert.deepEqual(JSON.parse(JSON.stringify(itens)), [{ titulo: 'Fulano no Instagram', url: alvo, miniatura: null }, { titulo: 'Wikipédia', url: 'https://pt.wikipedia.org/wiki/Mona_Lisa', miniatura: null }]);
});

test('leitor reconhece a página de resultado e o pedido de verificação', () => {
  assert.equal(eResultado('https://www.google.com/search?vsrid=abc&udm=26'), true);
  assert.equal(eResultado('https://lens.google.com/v3/upload?hl=pt-BR'), false);
  assert.equal(eResultado('https://www.bing.com/images/search?view=detailv2&insightsToken=x'), true);
  assert.equal(eResultado('https://exemplo.com/search'), false);
  assert.equal(bloqueado('https://www.google.com/sorry/index?continue=x', ''), true);
  assert.equal(bloqueado('https://www.google.com/search', 'Our systems have detected unusual traffic'), true);
  assert.equal(bloqueado('https://www.google.com/search', 'Resultados visuais'), false);
});
