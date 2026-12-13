import test from 'node:test';
import assert from 'node:assert/strict';
import { withPolicy } from '../src/services/BookSafety.ts';

test('toda página de EPUB recebe a política que bloqueia scripts e rede', () => {
  const policy = /<meta http-equiv="Content-Security-Policy" content="default-src 'none';[^"]*"\/>/;
  const xhtml = withPolicy('<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>C</title><script>x()</script></head><body onload="x()"></body></html>');
  assert.match(xhtml, policy);
  assert.ok(xhtml.indexOf('Content-Security-Policy') < xhtml.indexOf('<script>'), 'antes de qualquer script');
  assert.ok(!/script-src/.test(xhtml.match(policy)[0]), 'sem exceção para scripts (vale o default-src none)');
  assert.ok(!/https?:|'self'/.test(xhtml.match(policy)[0]), 'nada da rede nem da origem da Ayla');
  assert.match(withPolicy('<html><body>sem head</body></html>'), /^<meta http-equiv="Content-Security-Policy"/);
  assert.match(withPolicy('<p>fragmento</p>'), /^<meta http-equiv="Content-Security-Policy"/);
  assert.match(withPolicy('<!DOCTYPE html><html><head></head></html>'), /^<!DOCTYPE html><meta http-equiv/, 'depois do DOCTYPE');
});

test('a política não fica presa num comentário nem num atributo', () => {
  const first = html => html.indexOf('Content-Security-Policy');
  // Antes, a política entrava depois do primeiro "<head>" do texto, mesmo dentro de um comentário.
  const comentario = withPolicy('<html><!-- <head> --><head><script>x()</script></head></html>');
  assert.ok(!comentario.includes('<!--') && first(comentario) < comentario.indexOf('<script>'));
  const atributo = withPolicy('<p title="<head>">a</p><script>x()</script>');
  assert.ok(atributo.startsWith('<meta http-equiv="Content-Security-Policy"'), 'no começo, fora do atributo');
  // XHTML (inclusive com tipo "application/xml"): logo depois da tag raiz, antes de qualquer script.
  for (const type of ['application/xhtml+xml', 'application/xml']) {
    const xml = withPolicy('<?xml version="1.0"?><!-- <head> --><html xmlns="http://www.w3.org/1999/xhtml" data-x="a>b"><script>x()</script></html>', type);
    assert.match(xml, /data-x="a>b"><head xmlns="http:\/\/www.w3.org\/1999\/xhtml"><meta http-equiv="Content-Security-Policy"/);
    assert.ok(first(xml) < xml.indexOf('<script>'));
  }
});
