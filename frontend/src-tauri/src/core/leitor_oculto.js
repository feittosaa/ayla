/* global module */
// Leitor oculto do Odin (decisão do usuário, 11/12/2026): roda numa janela invisível do WebKit, sem
// acesso ao núcleo da Ayla. Nas páginas de resultado do Google Lens e do Bing, espera os links
// aparecerem, junta os de fora desses sites e os devolve navegando para `ayla-leitura://r?d=…`,
// que a Ayla intercepta. Captcha ou teste de robô: devolve `bloqueado` e não tenta contornar.

/** Sites dos próprios buscadores: links deles não são resultado. */
const PROPRIOS = /(^|\.)(google\.[a-z.]+|gstatic\.com|googleusercontent\.com|googleadservices\.com|doubleclick\.net|bing\.com|microsoft\.com|msn\.com|live\.com|bing\.net|withgoogle\.com|googleapis\.com)$/i;

/** Lista de {href, texto, img} → itens {titulo, url, miniatura}: só links de fora, sem repetir. */
function filtrar(lista, base) {
  const vistos = new Set();
  const itens = [];
  for (const bruto of lista) {
    let url;
    try { url = new URL(bruto.href, base); } catch { continue; }
    // Google embrulha links em /url?q=… ou /url?url=…
    if (/(^|\.)google\./i.test(url.hostname) && url.pathname === '/url') {
      const dentro = url.searchParams.get('q') || url.searchParams.get('url');
      if (!dentro) continue;
      try { url = new URL(dentro); } catch { continue; }
    }
    // Bing embrulha os resultados da web em /ck/a?…&u=a1<endereço em base64url>.
    if (/(^|\.)bing\.com$/i.test(url.hostname) && url.pathname === '/ck/a') {
      const u = url.searchParams.get('u') || '';
      if (!u.startsWith('a1')) continue;
      try { url = new URL(atob(u.slice(2).replace(/-/g, '+').replace(/_/g, '/'))); } catch { continue; }
    }
    if (!/^https?:$/.test(url.protocol) || PROPRIOS.test(url.hostname)) continue;
    url.hash = '';
    const chave = url.href;
    if (vistos.has(chave)) continue;
    vistos.add(chave);
    // O Bing cola o endereço ("Wikipédia https://pt.wikipedia.org › wiki …") no texto do link.
    const texto = (bruto.texto || '').replace(/\s+/g, ' ').split(/ https?:\/\//)[0].trim().slice(0, 200);
    const img = /^https?:/.test(bruto.img || '') ? bruto.img : null;
    itens.push({ titulo: texto.length >= 3 ? texto : url.hostname.replace(/^www\./, ''), url: chave, miniatura: img });
  }
  return itens;
}

/** Página de resultado (e não a de envio, consentimento ou redirecionamento). */
function eResultado(endereco) {
  let u;
  try { u = new URL(endereco); } catch { return false; }
  const google = /(^|\.)google\.[a-z.]+$/i.test(u.hostname) && (u.pathname === '/search' || u.pathname.startsWith('/search'));
  const bing = /(^|\.)bing\.com$/i.test(u.hostname) && (u.pathname.startsWith('/images/search') || u.pathname === '/search');
  return google || bing;
}

function bloqueado(endereco, texto) {
  return /\/sorry\/|captcha|challenge|\/turing\//i.test(endereco) || /unusual traffic|tráfego incomum|not a robot|não sou um robô|verify you are human/i.test(texto || '');
}

if (typeof module !== 'undefined') {
  module.exports = { filtrar, eResultado, bloqueado };
} else if (!window.__aylaLeitor && location.protocol !== 'file:') {
  window.__aylaLeitor = true;
  const enviar = pacote => { location.href = 'ayla-leitura://r?d=' + encodeURIComponent(JSON.stringify(pacote)); };
  const coletar = () => Array.from(document.querySelectorAll('a[href]')).map(a => {
    // Bing: o endereço da página vem no atributo `m` (JSON) dos resultados de imagem.
    let href = a.href;
    const m = a.getAttribute('m');
    if (m) { try { const j = JSON.parse(m); if (j.purl) href = j.purl; } catch { /* sem m */ } }
    return { href, texto: a.innerText || a.getAttribute('aria-label') || a.title || '', img: a.querySelector('img')?.src || '' };
  });
  let ultimo = -1, estavel = 0, voltas = 0;
  const passo = () => {
    voltas++;
    if (bloqueado(location.href, document.body ? document.body.innerText.slice(0, 4000) : '')) { enviar({ bloqueado: true, itens: [], endereco: location.origin + location.pathname }); return; }
    if (!eResultado(location.href)) { if (voltas < 25) setTimeout(passo, 1000); return; }
    const itens = filtrar(coletar(), location.href);
    if (itens.length === ultimo) estavel++; else { estavel = 0; ultimo = itens.length; }
    // Pronto quando a lista para de crescer por 2 s (ou depois de ~20 s).
    if ((itens.length && estavel >= 2) || voltas >= 20) { enviar({ bloqueado: false, itens: itens.slice(0, 60) }); return; }
    setTimeout(passo, 1000);
  };
  setTimeout(passo, 2500);
}
