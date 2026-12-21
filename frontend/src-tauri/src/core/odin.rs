//! Odin: pesquisa profunda na internet. Vários buscadores ao mesmo tempo, junção dos resultados
//! (sem repetidos), leitura das páginas públicas em paralelo, com limite por site, e escolha dos
//! trechos que respondem ao pedido. Não contorna captcha, teste de navegador nem login: página
//! bloqueada fica marcada para abrir no navegador (decisões do usuário, 06/12/2026).
//!
//! Aqui ficam só a rede e o texto; o plano, o relatório e o histórico ficam em `services::odin`.
use super::bases::fold;
use super::hand_abas::{endereco_publico, teste_de_navegador};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Navegador comum: os buscadores devolvem a página sem JavaScript para ele.
pub const NAVEGADOR: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
/// Identificação nas APIs públicas, que pedem um nome de programa.
pub const PROGRAMA: &str = "Ayla-Odin/0.1 (assistente local de pesquisa)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nivel { Rapida, Profunda, Exaustiva }

impl Nivel {
    pub fn de(texto: &str) -> Self {
        match texto { "rapida" => Self::Rapida, "exaustiva" => Self::Exaustiva, _ => Self::Profunda }
    }
    pub fn nome(self) -> &'static str {
        match self { Self::Rapida => "rapida", Self::Profunda => "profunda", Self::Exaustiva => "exaustiva" }
    }
    /// Páginas lidas no total.
    pub fn paginas(self) -> usize { match self { Self::Rapida => 20, Self::Profunda => 100, Self::Exaustiva => 400 } }
    /// Consultas da primeira rodada.
    pub fn consultas(self) -> usize { match self { Self::Rapida => 3, Self::Profunda => 6, Self::Exaustiva => 10 } }
    /// Rodadas: a segunda e a terceira buscam o que faltou e seguem links das páginas lidas.
    pub fn rodadas(self) -> usize { match self { Self::Rapida => 1, Self::Profunda => 2, Self::Exaustiva => 3 } }
    /// Páginas baixadas ao mesmo tempo.
    pub fn paralelo(self) -> usize { match self { Self::Rapida => 16, Self::Profunda => 24, Self::Exaustiva => 32 } }
    /// Páginas do mesmo site por rodada (variedade de fontes).
    pub fn por_dominio(self) -> usize { match self { Self::Rapida => 3, Self::Profunda => 4, Self::Exaustiva => 6 } }
    /// Trechos de uma mesma fonte no relatório.
    pub fn trechos_por_fonte(self) -> usize { match self { Self::Rapida => 4, Self::Profunda => 5, Self::Exaustiva => 6 } }
    /// Caracteres de trechos mandados ao relatório pela nuvem.
    pub fn orcamento_nuvem(self) -> usize { match self { Self::Rapida => 40_000, Self::Profunda => 90_000, Self::Exaustiva => 160_000 } }
    /// Tempo máximo da busca e da leitura (o relatório vem depois).
    pub fn prazo(self) -> Duration { Duration::from_secs(match self { Self::Rapida => 45, Self::Profunda => 240, Self::Exaustiva => 840 }) }
}

// ---------------------------------------------------------------------------------------------
// Buscadores

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Motor { DuckDuckGo, Bing, Mojeek, Brave, BraveApi, WikipediaPt, WikipediaEn, HackerNews, GitHub, StackOverflow }

impl Motor {
    pub const WEB: [Motor; 4] = [Motor::DuckDuckGo, Motor::Bing, Motor::Mojeek, Motor::Brave];
    pub const APIS: [Motor; 5] = [Motor::WikipediaPt, Motor::WikipediaEn, Motor::HackerNews, Motor::GitHub, Motor::StackOverflow];
    /// Buscadores com a chave da pessoa (no cofre): entram em todas as consultas quando houver chave.
    pub const COM_CHAVE: [Motor; 1] = [Motor::BraveApi];
    /// Conta da chave da Brave Search no cofre do sistema.
    pub const CHAVE_BRAVE: &'static str = "busca:brave";
    /// Buscadores que pedem calma: uma busca por vez, com intervalo.
    pub fn devagar(self) -> bool { matches!(self, Self::DuckDuckGo | Self::Mojeek | Self::Brave) }
    /// APIs públicas pedem que o programa se identifique (política da Wikimedia, GitHub, Stack Exchange).
    pub fn api(self) -> bool { Self::APIS.contains(&self) }
    pub fn nome(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo", Self::Bing => "Bing", Self::Mojeek => "Mojeek", Self::Brave => "Brave", Self::BraveApi => "Brave (API)",
            Self::WikipediaPt => "Wikipédia", Self::WikipediaEn => "Wikipedia (en)", Self::HackerNews => "Hacker News",
            Self::GitHub => "GitHub", Self::StackOverflow => "Stack Overflow",
        }
    }
    /// Endereço da busca. Os buscadores por API não entendem `site:` e aspas: vão sem eles.
    /// Sem filtro de conteúdo dos buscadores (decisão do usuário, 07/12/2026).
    pub fn endereco(self, consulta: &str) -> String {
        let q = |s: &str| encode(s);
        let simples = sem_operadores(consulta);
        match self {
            Self::DuckDuckGo => format!("https://html.duckduckgo.com/html/?q={}&kl=br-pt&kp=-2", q(consulta)),
            Self::Bing => format!("https://www.bing.com/search?q={}&format=rss&count=30&setlang=pt-BR&adlt=off", q(consulta)),
            Self::Mojeek => format!("https://www.mojeek.com/search?q={}&safe=0", q(consulta)),
            Self::Brave => format!("https://search.brave.com/search?q={}&source=web&safesearch=off", q(consulta)),
            Self::BraveApi => format!("https://api.search.brave.com/res/v1/web/search?q={}&count=20&safesearch=off&search_lang=pt-br&extra_snippets=1", q(consulta)),
            Self::WikipediaPt => format!("https://pt.wikipedia.org/w/api.php?action=query&list=search&format=json&srlimit=6&srsearch={}", q(&simples)),
            Self::WikipediaEn => format!("https://en.wikipedia.org/w/api.php?action=query&list=search&format=json&srlimit=6&srsearch={}", q(&simples)),
            Self::HackerNews => format!("https://hn.algolia.com/api/v1/search?hitsPerPage=10&query={}", q(&simples)),
            Self::GitHub => format!("https://api.github.com/search/repositories?per_page=6&q={}", q(&simples)),
            Self::StackOverflow => format!("https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&site=stackoverflow&pagesize=6&q={}", q(&simples)),
        }
    }
    /// Resultados da resposta do buscador, na ordem dele.
    pub fn ler(self, corpo: &str) -> Vec<Achado> {
        let mut lista = match self {
            Self::DuckDuckGo => duckduckgo(corpo),
            Self::Bing => bing_rss(corpo),
            Self::Mojeek => html_resultados(corpo, "ul.results-standard > li", "a.ob, h2 a", "p.s"),
            Self::Brave => html_resultados(corpo, "div.snippet[data-type=web]", "a", ".snippet-description, .description"),
            Self::BraveApi => json_lista(corpo, "/web/results", |r| {
                let mut trecho = tirar_tags(r["description"].as_str().unwrap_or_default());
                for extra in r["extra_snippets"].as_array().into_iter().flatten().filter_map(Value::as_str).take(3) { trecho.push(' '); trecho.push_str(&tirar_tags(extra)); }
                Some((r["url"].as_str()?.to_string(), entidades(&tirar_tags(r["title"].as_str()?)), entidades(&trecho)))
            }),
            Self::WikipediaPt => wikipedia(corpo, "pt"),
            Self::WikipediaEn => wikipedia(corpo, "en"),
            Self::HackerNews => json_lista(corpo, "/hits", |h| {
                let url = h["url"].as_str().filter(|u| !u.is_empty()).map(str::to_string)
                    .unwrap_or_else(|| format!("https://news.ycombinator.com/item?id={}", h["objectID"].as_str().unwrap_or_default()));
                Some((url, h["title"].as_str()?.to_string(), String::new()))
            }),
            Self::GitHub => json_lista(corpo, "/items", |r| Some((r["html_url"].as_str()?.to_string(), r["full_name"].as_str()?.to_string(), r["description"].as_str().unwrap_or_default().to_string()))),
            Self::StackOverflow => json_lista(corpo, "/items", |r| Some((r["link"].as_str()?.to_string(), entidades(r["title"].as_str()?), String::new()))),
        };
        lista.retain(|a| endereco_publico(&a.url) && !buscador(&a.url));
        for (i, a) in lista.iter_mut().enumerate() { a.motor = self.nome().to_string(); a.posicao = i; }
        lista
    }
}

/// Correção de digitação que o buscador sugere ("você quis dizer"): a Brave corrige sozinha e
/// diz o que buscou; a Wikipédia sugere.
pub fn correcao_do_buscador(motor: Motor, corpo: &str) -> Option<String> {
    let v: Value = serde_json::from_str(corpo).ok()?;
    let texto = match motor {
        Motor::BraveApi => v.pointer("/query/altered"),
        Motor::WikipediaPt | Motor::WikipediaEn => v.pointer("/query/searchinfo/suggestion"),
        _ => None,
    }?.as_str()?.trim().to_string();
    (!texto.is_empty()).then_some(texto)
}

/// Um resultado de um buscador.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Achado { pub url: String, pub titulo: String, pub trecho: String, pub motor: String, pub posicao: usize }

pub fn encode(texto: &str) -> String {
    let mut s = String::new();
    for b in texto.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => s.push(b as char),
            b' ' => s.push('+'),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

fn decode(texto: &str) -> String {
    let bytes = texto.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = |c: u8| (c as char).to_digit(16);
                match (hex(bytes[i + 1]), hex(bytes[i + 2])) { (Some(a), Some(b)) => { out.push((a * 16 + b) as u8); i += 3; } _ => { out.push(b'%'); i += 1; } }
            }
            b'+' => { out.push(b' '); i += 1; }
            b => { out.push(b); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Consulta sem `site:`, `filetype:` e aspas (para os buscadores por API).
pub fn sem_operadores(consulta: &str) -> String {
    consulta.split_whitespace().filter(|p| !p.contains(':')).map(|p| p.trim_matches('"')).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

fn corte(texto: &str, max: usize) -> String {
    let t = espacos(texto);
    if t.chars().count() <= max { t } else { format!("{}…", t.chars().take(max).collect::<String>()) }
}

fn espacos(texto: &str) -> String { texto.split_whitespace().collect::<Vec<_>>().join(" ") }

/// Entidades HTML mais comuns (títulos que chegam escapados nas APIs e no RSS).
/// Entidades comuns e numéricas numa passada só (antes, cada `&#…;` reconstruía o texto inteiro:
/// quadrático numa página cheia delas).
pub fn entidades(texto: &str) -> String {
    if !texto.contains('&') { return texto.to_string(); }
    let mut out = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(i) = resto.find('&') {
        out.push_str(&resto[..i]);
        resto = &resto[i..];
        let fim = resto.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let nome = fim.map(|f| &resto[1..f]).unwrap_or("");
        let troca = match nome {
            "quot" => Some('"'), "#39" | "#x27" | "apos" => Some('\''), "lt" => Some('<'), "gt" => Some('>'), "nbsp" => Some(' '), "amp" => Some('&'),
            n if n.starts_with('#') => {
                let num = &n[1..];
                num.strip_prefix(['x', 'X']).map_or_else(|| num.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok()).and_then(char::from_u32)
            }
            _ => None,
        };
        match (troca, fim) {
            (Some(c), Some(f)) => { out.push(c); resto = &resto[f + 1..]; }
            _ => { out.push('&'); resto = &resto[1..]; }
        }
    }
    out.push_str(resto);
    out
}

/// Páginas dos próprios buscadores (anúncios, outra busca) não são fontes.
fn buscador(url: &str) -> bool {
    let h = super::hand_abas::host(url);
    ["duckduckgo.com", "bing.com", "mojeek.com", "search.brave.com", "google.com", "go.microsoft.com"].iter().any(|b| h == *b || h.ends_with(&format!(".{b}")))
}

fn duckduckgo(corpo: &str) -> Vec<Achado> {
    let doc = scraper::Html::parse_document(corpo);
    let item = scraper::Selector::parse("div.result.results_links, div.web-result").unwrap();
    let link = scraper::Selector::parse("a.result__a").unwrap();
    let trecho = scraper::Selector::parse(".result__snippet").unwrap();
    doc.select(&item).filter(|e| !e.value().classes().any(|c| c == "result--ad")).filter_map(|e| {
        let a = e.select(&link).next()?;
        let href = a.value().attr("href")?;
        // Links passam pelo redirecionador: o destino vem em `uddg`.
        let url = match href.split_once("uddg=") { Some((_, resto)) => decode(resto.split('&').next().unwrap_or_default()), None => href.to_string() };
        let url = if url.starts_with("//") { format!("https:{url}") } else { url };
        Some(Achado { url, titulo: espacos(&a.text().collect::<String>()), trecho: e.select(&trecho).next().map(|t| espacos(&t.text().collect::<String>())).unwrap_or_default(), ..Default::default() })
    }).collect()
}

/// RSS do Bing: `<item><title>…</title><link>…</link><description>…</description></item>`.
fn bing_rss(corpo: &str) -> Vec<Achado> {
    let campo = |bloco: &str, tag: &str| -> String {
        let (a, f) = (format!("<{tag}>"), format!("</{tag}>"));
        bloco.split_once(&a).and_then(|(_, r)| r.split_once(&f)).map(|(v, _)| entidades(v.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>"))).unwrap_or_default()
    };
    corpo.split("<item>").skip(1).map(|b| b.split("</item>").next().unwrap_or_default())
        .map(|b| Achado { url: campo(b, "link"), titulo: campo(b, "title"), trecho: campo(b, "description"), ..Default::default() })
        .filter(|a| !a.url.is_empty()).collect()
}

fn html_resultados(corpo: &str, item: &str, link: &str, trecho: &str) -> Vec<Achado> {
    let doc = scraper::Html::parse_document(corpo);
    let (item, link, trecho) = (scraper::Selector::parse(item).unwrap(), scraper::Selector::parse(link).unwrap(), scraper::Selector::parse(trecho).unwrap());
    doc.select(&item).filter_map(|e| {
        let a = e.select(&link).find(|a| a.value().attr("href").is_some_and(|h| h.starts_with("http")))?;
        Some(Achado { url: a.value().attr("href")?.to_string(), titulo: espacos(&a.text().collect::<String>()),
            trecho: e.select(&trecho).next().map(|t| espacos(&t.text().collect::<String>())).unwrap_or_default(), ..Default::default() })
    }).collect()
}

fn wikipedia(corpo: &str, lingua: &str) -> Vec<Achado> {
    json_lista(corpo, "/query/search", |r| {
        let titulo = r["title"].as_str()?.to_string();
        let trecho = entidades(&tirar_tags(r["snippet"].as_str().unwrap_or_default()));
        Some((format!("https://{lingua}.wikipedia.org/wiki/{}", encode(&titulo.replace(' ', "_")).replace('+', "_")), titulo, trecho))
    })
}

fn tirar_tags(texto: &str) -> String {
    let mut s = String::new();
    let mut dentro = false;
    for c in texto.chars() { match c { '<' => dentro = true, '>' => dentro = false, c if !dentro => s.push(c), _ => {} } }
    s
}

fn json_lista(corpo: &str, caminho: &str, item: impl Fn(&Value) -> Option<(String, String, String)>) -> Vec<Achado> {
    let Ok(v) = serde_json::from_str::<Value>(corpo) else { return Vec::new() };
    v.pointer(caminho).and_then(Value::as_array).map(|l| l.iter().filter_map(&item)
        .map(|(url, titulo, trecho)| Achado { url, titulo: espacos(&titulo), trecho: espacos(&trecho), ..Default::default() }).collect()).unwrap_or_default()
}

/// Endereços citados num texto (resposta da pesquisa da nuvem): links Markdown e endereços soltos.
pub fn enderecos_no_texto(texto: &str) -> Vec<Achado> {
    let mut vistos = HashSet::new();
    let mut lista = Vec::new();
    for (i, _) in texto.match_indices("http") {
        let resto = &texto[i..];
        if !(resto.starts_with("http://") || resto.starts_with("https://")) { continue; }
        let fim = resto.find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\'' | '<')).unwrap_or(resto.len());
        let url = resto[..fim].trim_end_matches(['.', ',', ';', ':']).to_string();
        // Título: o texto do link Markdown logo antes, se houver.
        let titulo = texto[..i].strip_suffix("](").and_then(|a| a.rsplit_once('[')).map(|(_, t)| t.to_string()).unwrap_or_default();
        if endereco_publico(&url) && vistos.insert(chave(&url)) {
            lista.push(Achado { url, titulo, motor: "Pesquisa da nuvem".into(), posicao: lista.len(), ..Default::default() });
        }
    }
    lista
}

// ---------------------------------------------------------------------------------------------
// Junção dos resultados

/// Uma fonte candidata: um endereço achado por um ou mais buscadores.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Fonte { pub url: String, pub titulo: String, pub trecho: String, pub dominio: String, pub motores: Vec<String>, pub pontos: f64 }

/// Chave do endereço para não repetir: sem esquema, `www.`, âncora, barra final e parâmetros de
/// rastreio (`utm_*`, `fbclid`…).
pub fn chave(url: &str) -> String {
    let Ok(mut u) = reqwest::Url::parse(url) else { return url.to_lowercase() };
    u.set_fragment(None);
    let pares: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| !(k.starts_with("utm_") || matches!(k.as_ref(), "fbclid" | "gclid" | "ref" | "ref_src" | "mc_cid" | "mc_eid" | "si" | "share" | "replytocom" | "amp")))
        .map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    if pares.is_empty() { u.set_query(None) } else { u.query_pairs_mut().clear().extend_pairs(pares); }
    let host = u.host_str().unwrap_or_default().trim_start_matches("www.").to_lowercase();
    let caminho = u.path().trim_end_matches('/');
    format!("{host}{caminho}{}", u.query().map(|q| format!("?{q}")).unwrap_or_default())
}

pub fn dominio(url: &str) -> String { super::hand_abas::host(url) }

/// O endereço sem parâmetros de rastreio (`utm_*`, `fbclid`…), para mostrar e abrir.
pub fn sem_rastreio(url: &str) -> String {
    let Ok(mut u) = reqwest::Url::parse(url) else { return url.to_string() };
    let pares: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| !(k.starts_with("utm_") || matches!(k.as_ref(), "fbclid" | "gclid" | "mc_cid" | "mc_eid"))).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    if pares.is_empty() { u.set_query(None) } else { u.query_pairs_mut().clear().extend_pairs(pares); }
    u.to_string()
}

/// Junta os resultados de todos os buscadores: cada endereço uma vez, com a soma das posições
/// (fusão por posição recíproca) e um bônus por buscador a mais que o achou.
pub fn juntar(achados: Vec<Achado>) -> Vec<Fonte> {
    let mut por_chave: HashMap<String, Fonte> = HashMap::new();
    let mut ordem: Vec<String> = Vec::new();
    for a in achados {
        let k = chave(&a.url);
        let f = por_chave.entry(k.clone()).or_insert_with(|| { ordem.push(k.clone()); Fonte { url: a.url.clone(), dominio: dominio(&a.url), ..Default::default() } });
        f.pontos += 1.0 / (8.0 + a.posicao as f64);
        if f.titulo.is_empty() { f.titulo = a.titulo.clone(); }
        if f.trecho.len() < a.trecho.len() { f.trecho = a.trecho.clone(); }
        if !f.motores.contains(&a.motor) { if !f.motores.is_empty() { f.pontos += 0.03; } f.motores.push(a.motor.clone()); }
    }
    let mut lista: Vec<Fonte> = ordem.into_iter().filter_map(|k| por_chave.remove(&k)).collect();
    lista.sort_by(|a, b| b.pontos.total_cmp(&a.pontos));
    lista
}

/// Resultado sem as palavras do pedido no título, no trecho ou no endereço perde prioridade
/// (ex.: "temperatura" trazendo previsão do tempo); com resultados bons de sobra, os que têm menos
/// de um terço das palavras saem. Resultado sem nenhuma palavra do pedido sai sempre: buscador que
/// não acha o termo costuma devolver páginas populares sem relação, e lê-las só gasta a pesquisa.
/// A pesquisa da nuvem fica (ela já escolheu as páginas, que às vezes vêm sem título).
/// `pesos` com peso 2 são as palavras do pedido.
pub fn relevancia(fontes: &mut Vec<Fonte>, pesos: &HashMap<String, f64>) {
    let cob: Vec<f64> = fontes.iter().map(|f| cobertura(&format!("{} {} {}", f.titulo, f.trecho, f.url.replace(['/', '-', '_', '.'], " ")), pesos)).collect();
    let bons = cob.iter().filter(|&&c| c >= 0.5).count();
    let mut i = 0;
    fontes.retain(|f| {
        let da_nuvem = f.motores.iter().any(|m| m == "Pesquisa da nuvem");
        let fica = da_nuvem || (cob[i] > 0.0 && (bons < 8 || cob[i] >= 0.34));
        i += 1;
        fica
    });
    let cob: Vec<f64> = fontes.iter().map(|f| cobertura(&format!("{} {} {}", f.titulo, f.trecho, f.url.replace(['/', '-', '_', '.'], " ")), pesos)).collect();
    for (f, c) in fontes.iter_mut().zip(cob) { f.pontos *= 0.2 + 0.8 * c; }
    fontes.sort_by(|a, b| b.pontos.total_cmp(&a.pontos));
}

/// Quanto das palavras do pedido (peso 2) um texto tem, de 0 a 1. Aceita erro de digitação de
/// um lado ou do outro (uma letra em palavras de 5 a 7, duas a partir de 8).
pub fn cobertura(texto: &str, pesos: &HashMap<String, f64>) -> f64 {
    let total: f64 = pesos.values().filter(|&&p| p >= 2.0).sum();
    if total <= 0.0 { return 1.0; }
    let ws: HashSet<String> = termos(texto).into_iter().collect();
    pesos.iter().filter(|(_, &p)| p >= 2.0).filter(|(w, _)| tem_palavra(&ws, w)).map(|(_, p)| p).sum::<f64>() / total
}

/// A palavra está no conjunto, igual ou com erro de digitação tolerável.
fn tem_palavra(ws: &HashSet<String>, palavra: &str) -> bool {
    if ws.contains(palavra) { return true; }
    let tol = tolerancia(palavra);
    tol > 0 && ws.iter().any(|w| perto(w, palavra, tol))
}

/// Erro de digitação aceito numa palavra: nenhum até 4 letras, um até 7, dois a partir de 8.
pub fn tolerancia(palavra: &str) -> usize {
    match palavra.chars().count() { 0..=4 => 0, 5..=7 => 1, _ => 2 }
}

fn perto(a: &str, b: &str, tol: usize) -> bool {
    a.chars().count().abs_diff(b.chars().count()) <= tol && distancia(a, b) <= tol
}

/// Distância de edição com troca de letras vizinhas ("rivres" → "rivers" custa 1).
pub fn distancia(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, linha) in d.iter_mut().enumerate() { linha[0] = i; }
    for (j, celula) in d[0].iter_mut().enumerate() { *celula = j; }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let custo = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + custo);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1); }
        }
    }
    d[a.len()][b.len()]
}

/// Erros de digitação do pedido, pelos resultados da primeira busca: uma palavra do pedido que
/// quase não aparece nos resultados, com uma parecida que aparece em vários deles junto com as
/// outras palavras do pedido (ex.: "marcla fereira" → "marcela ferreira"). A correção sugerida por um
/// buscador conta como mais evidência. Devolve os pares (como foi escrito, correção).
pub fn correcoes(pedido: &str, achados: &[Achado], sugestoes: &[String]) -> Vec<(String, String)> {
    let mut palavras: Vec<String> = Vec::new();
    for t in termos(&sem_operadores(pedido)) { if !palavras.contains(&t) { palavras.push(t); } }
    let textos: Vec<HashSet<String>> = achados.iter()
        .map(|a| termos(&format!("{} {} {}", a.titulo, a.trecho, a.url.replace(['/', '-', '_', '.'], " "))).into_iter().collect()).collect();
    let sugeridas: HashSet<String> = sugestoes.iter().flat_map(|s| termos(s)).collect();
    let mut trocas = Vec::new();
    for p in &palavras {
        let tol = tolerancia(p);
        if tol == 0 { continue; }
        let exatas = textos.iter().filter(|t| t.contains(p)).count();
        if exatas >= 2 || sugeridas.contains(p) { continue; }
        // Candidatas: palavras perto, contadas nos resultados que também têm as outras palavras.
        let outras: Vec<&String> = palavras.iter().filter(|o| *o != p).collect();
        let mut conta: HashMap<&str, usize> = HashMap::new();
        for t in &textos {
            let junto = outras.is_empty() || outras.iter().filter(|o| tem_palavra(t, o)).count() * 2 >= outras.len();
            if !junto { continue; }
            for w in t.iter().filter(|w| *w != p && perto(w, p, tol)) { *conta.entry(w.as_str()).or_default() += 1; }
        }
        for w in sugeridas.iter().filter(|w| *w != p && perto(w, p, tol)) { *conta.entry(w.as_str()).or_default() += 3; }
        let minimo = if outras.is_empty() { 4 } else { 3 };
        if let Some((w, n)) = conta.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(distancia(b.0, p).cmp(&distancia(a.0, p)))) {
            if n >= minimo && n > exatas * 3 { trocas.push((p.clone(), w.to_string())); }
        }
    }
    trocas
}

/// O pedido com as correções: troca as palavras escritas errado, mantendo o resto como está.
pub fn corrigir(pedido: &str, trocas: &[(String, String)]) -> String {
    pedido.split(' ').map(|palavra| {
        let nucleo = palavra.trim_matches(|c: char| !c.is_alphanumeric());
        match trocas.iter().find(|(errada, _)| !nucleo.is_empty() && fold(nucleo).trim() == errada) {
            Some((_, certa)) => palavra.replacen(nucleo, certa, 1),
            None => palavra.to_string(),
        }
    }).collect::<Vec<_>>().join(" ")
}

/// As próximas fontes a ler: as de mais pontos ainda não lidas, até `por_dominio` de cada site.
pub fn escolher(fontes: &[Fonte], lidas: &HashSet<String>, quantas: usize, por_dominio: usize, ja_por_dominio: &mut HashMap<String, usize>) -> Vec<Fonte> {
    let mut lista = Vec::new();
    for f in fontes {
        if lista.len() >= quantas { break; }
        if lidas.contains(&chave(&f.url)) { continue; }
        let n = ja_por_dominio.entry(f.dominio.clone()).or_default();
        if *n >= por_dominio { continue; }
        *n += 1;
        lista.push(f.clone());
    }
    lista
}

// ---------------------------------------------------------------------------------------------
// Leitura das páginas

/// Texto útil de uma página: título, descrição, blocos (parágrafos, títulos, itens) e links.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Pagina { pub url: String, pub titulo: String, pub descricao: String, pub blocos: Vec<String>, pub links: Vec<(String, String)>, pub bytes: usize,
    /// Página que não abriu e entrou só com o texto que o buscador mostrou dela (o motivo).
    pub pelo_buscador: Option<String>,
    pub video: Option<super::odin_video::Video> }

/// Página que não abriu (bloqueio, só JavaScript, quase sem texto), mas com um texto bom no
/// buscador: entra com esse texto, para não perder a fonte.
pub fn pagina_do_buscador(f: &Fonte, motivo: &str) -> Option<Pagina> {
    (f.trecho.chars().count() >= 80).then(|| Pagina { url: f.url.clone(), titulo: f.titulo.clone(), blocos: vec![f.trecho.clone()], pelo_buscador: Some(motivo.to_string()), ..Default::default() })
}

#[derive(Debug)]
pub enum Leitura { Lida(Pagina), Bloqueada(String), Falhou(String) }

const MAX_HTML: usize = 3 * 1024 * 1024;
const MAX_PDF: usize = 20 * 1024 * 1024;

/// Cliente HTTP do Odin: compressão, conexões reaproveitadas e redirecionamentos só para
/// endereços públicos.
pub fn cliente() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(NAVEGADOR)
        .connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(15))
        .pool_max_idle_per_host(4).tcp_nodelay(true)
        .default_headers({
            let mut h = reqwest::header::HeaderMap::new();
            h.insert(reqwest::header::ACCEPT_LANGUAGE, "pt-BR,pt;q=0.9,en;q=0.8".parse().unwrap());
            h.insert(reqwest::header::ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,application/json;q=0.8,*/*;q=0.5".parse().unwrap());
            h
        })
        .redirect(reqwest::redirect::Policy::custom(|a| if a.previous().len() < 6 && endereco_publico(a.url().as_str()) { a.follow() } else { a.stop() }))
        .dns_resolver(super::hand_abas::SoPublico)
        .build().map_err(|_| "Não consegui preparar a conexão".to_string())
}

/// Resposta de um buscador: os resultados e a correção de digitação que ele sugerir. Erro com
/// "bloqueou" quando o buscador recusa robôs (ou a chave/cota acabou): ele sai da pesquisa.
pub async fn buscar(client: &reqwest::Client, motor: Motor, consulta: &str, chave: Option<&str>) -> Result<(Vec<Achado>, Option<String>), String> {
    let mut pedido = client.get(motor.endereco(consulta)).timeout(Duration::from_secs(if motor.api() { 6 } else { 8 }));
    if motor.api() { pedido = pedido.header(reqwest::header::USER_AGENT, PROGRAMA); }
    if matches!(motor, Motor::GitHub) { pedido = pedido.header(reqwest::header::ACCEPT, "application/vnd.github+json"); }
    if matches!(motor, Motor::BraveApi) {
        let Some(chave) = chave else { return Err("sem chave".into()) };
        pedido = pedido.header(reqwest::header::ACCEPT, "application/json").header("X-Subscription-Token", chave);
    }
    let resposta = pedido.send().await.map_err(|_| "não respondeu".to_string())?;
    let codigo = resposta.status().as_u16();
    let corpo = resposta.text().await.map_err(|_| "parou de responder".to_string())?;
    if matches!(motor, Motor::BraveApi) {
        match codigo {
            401 | 403 | 422 => return Err("bloqueou: a Brave recusou a chave".into()),
            429 => return Err("bloqueou: limite de buscas por segundo da Brave".into()),
            402 => return Err("bloqueou: o crédito do mês da chave da Brave acabou".into()),
            _ => {}
        }
    }
    if codigo == 429 || codigo == 403 || teste_de_navegador(codigo, &corpo) || corpo.contains("anomaly-modal") { return Err("bloqueou buscas automáticas".into()); }
    if !(200..300).contains(&codigo) { return Err(format!("respondeu {codigo}")); }
    Ok((motor.ler(&corpo), correcao_do_buscador(motor, &corpo)))
}

/// Baixa e lê uma página pública (HTML, texto ou PDF). Reddit vem pela versão JSON da discussão.
pub async fn ler(client: &reqwest::Client, url: &str) -> Leitura {
    if !endereco_publico(url) { return Leitura::Falhou("endereço fora da internet pública".into()); }
    let reddit = dominio(url).ends_with("reddit.com") && url.contains("/comments/");
    let alvo = if reddit { format!("{}.json?limit=60&raw_json=1", url.split('?').next().unwrap_or(url).trim_end_matches('/')) } else { url.to_string() };
    let mut pedido = client.get(&alvo);
    // A Wikimedia pede que programas se identifiquem (e recusa os que se passam por navegador).
    if ["wikipedia.org", "wikimedia.org", "wiktionary.org", "wikibooks.org"].iter().any(|w| dominio(url).ends_with(w)) { pedido = pedido.header(reqwest::header::USER_AGENT, PROGRAMA); }
    let mut resposta = match pedido.send().await { Ok(r) => r, Err(e) => return Leitura::Falhou(if e.is_timeout() { "demorou demais".into() } else { "não respondeu".into() }) };
    let codigo = resposta.status().as_u16();
    let tipo = resposta.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_lowercase();
    let pdf = tipo.contains("pdf") || (tipo.is_empty() && url.to_lowercase().ends_with(".pdf"));
    if !pdf && !(tipo.is_empty() || tipo.contains("html") || tipo.contains("text") || tipo.contains("json") || tipo.contains("xml")) {
        return Leitura::Falhou(format!("não é texto ({})", tipo.split(';').next().unwrap_or_default()));
    }
    let limite = if pdf { MAX_PDF } else { MAX_HTML };
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        match resposta.chunk().await {
            Ok(Some(parte)) => { bytes.extend_from_slice(&parte); if bytes.len() > limite { if pdf { return Leitura::Falhou("PDF grande demais".into()); } bytes.truncate(limite); break; } }
            Ok(None) => break,
            Err(_) => return Leitura::Falhou("parou de responder".into()),
        }
    }
    let tamanho = bytes.len();
    if pdf {
        if !(200..300).contains(&codigo) { return Leitura::Falhou(format!("respondeu {codigo}")); }
        let url = url.to_string();
        return match tokio::task::spawn_blocking(move || std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes))).await {
            Ok(Ok(Ok(texto))) => {
                let blocos = blocos_de_texto(&texto);
                if blocos.is_empty() { return Leitura::Falhou("PDF sem texto (só imagem)".into()); }
                let titulo = url.rsplit('/').next().unwrap_or_default().to_string();
                Leitura::Lida(Pagina { url, titulo, blocos, bytes: tamanho, ..Default::default() })
            }
            _ => Leitura::Falhou("não deu para ler o PDF".into()),
        };
    }
    let corpo = String::from_utf8_lossy(&bytes).into_owned();
    if teste_de_navegador(codigo, &corpo) || codigo == 429 || ((codigo == 403 || codigo == 401) && corpo.len() < 200_000) || captcha(&corpo) {
        return Leitura::Bloqueada(if codigo == 401 { "pede login".into() } else { "o site bloqueia leitura automática".into() });
    }
    if !(200..300).contains(&codigo) { return Leitura::Falhou(format!("respondeu {codigo}")); }
    let url = url.to_string();
    let pagina = tokio::task::spawn_blocking(move || {
        let mut p = if reddit { reddit_json(&corpo, &url) } else if tipo.contains("html") || tipo.is_empty() || corpo.trim_start().starts_with('<') { extrair(&corpo, &url) }
            else { Pagina { url: url.clone(), blocos: blocos_de_texto(&corpo), ..Default::default() } };
        p.bytes = tamanho;
        p
    }).await;
    match pagina {
        Ok(p) if p.video.is_some() || p.blocos.iter().map(String::len).sum::<usize>() >= 120 => Leitura::Lida(p),
        Ok(p) if p.blocos.is_empty() && p.links.len() < 3 => Leitura::Bloqueada("a página só abre com JavaScript".into()),
        Ok(_) => Leitura::Falhou("quase sem texto".into()),
        Err(_) => Leitura::Falhou("não deu para ler".into()),
    }
}

pub(super) fn captcha(corpo: &str) -> bool {
    // O corte cai sempre entre letras (uma letra acentuada tem mais de um byte).
    let fim = (0..=corpo.len().min(60_000)).rev().find(|&i| corpo.is_char_boundary(i)).unwrap_or(0);
    let inicio = &corpo[..fim];
    let c = inicio.to_lowercase();
    ["g-recaptcha", "h-captcha", "cf-turnstile", "/showcaptcha", "captcha-delivery.com", "px-captcha", "are you a robot", "verify you are human"].iter().any(|m| c.contains(m))
}

/// Texto solto (PDF, texto puro) em blocos por parágrafo.
pub fn blocos_de_texto(texto: &str) -> Vec<String> {
    let mut blocos = Vec::new();
    for parte in texto.split("\n\n").flat_map(|p| if p.len() > 2500 { p.split('\n').map(str::to_string).collect::<Vec<_>>() } else { vec![p.to_string()] }) {
        let t = espacos(&parte);
        if t.chars().count() >= 30 { blocos.push(t); }
    }
    blocos
}

const PULAR: [&str; 15] = ["script", "style", "noscript", "svg", "nav", "footer", "aside", "form", "button", "select", "iframe", "template", "canvas", "dialog", "menu"];
const BLOCO: [&str; 24] = ["p", "div", "section", "article", "main", "li", "ul", "ol", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "blockquote", "td", "th", "tr", "table", "dd", "dt", "figcaption", "summary"];

/// Lê o HTML: percorre a árvore juntando o texto em blocos (cada elemento de bloco fecha um),
/// fora de menus, rodapés, formulários e scripts. Títulos de seção ganham `## `.
/// Aninhamento máximo antes de analisar: o parser de HTML é quadrático na profundidade (100 mil
/// níveis levam ~14 s de CPU em release; o limite de 3 MB permite ~270 mil). Páginas reais ficam
/// abaixo de 100.
const MAX_ANINHAMENTO: usize = 1000;

/// O HTML até onde o aninhamento aproximado passa de `MAX_ANINHAMENTO` (contagem linear das tags;
/// vazias, as que se fecham sozinhas, comentários, scripts e estilos não contam).
pub(super) fn cortar_aninhamento(html: &str) -> &str {
    const SEM_FECHO: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
        "p", "li", "dt", "dd", "option", "optgroup", "tr", "td", "th", "thead", "tbody", "tfoot", "rb", "rt", "rp", "colgroup", "caption", "!doctype"];
    let bytes = html.as_bytes();
    let (mut i, mut nivel) = (0usize, 0usize);
    while let Some(at) = html[i..].find('<').map(|a| i + a) {
        i = at + 1;
        if html[at..].starts_with("<!--") { i = html[at..].find("-->").map_or(html.len(), |e| at + e + 3); continue; }
        let fecha = bytes.get(i) == Some(&b'/');
        let inicio = if fecha { i + 1 } else { i };
        let fim = html[inicio..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '!')).map_or(html.len(), |e| inicio + e);
        let nome = html[inicio..fim].to_ascii_lowercase();
        if nome.is_empty() || SEM_FECHO.contains(&nome.as_str()) { continue; }
        let fim_tag = html[fim..].find('>').map_or(html.len(), |e| fim + e);
        if fecha { nivel = nivel.saturating_sub(1); continue; }
        if html[..fim_tag].ends_with('/') { continue; }
        if matches!(nome.as_str(), "script" | "style" | "textarea" | "title") {
            // Fecho do bloco sem copiar o resto da página (`</script`, maiúsculas ou não).
            let mut k = fim_tag;
            i = loop {
                match html[k..].find("</") {
                    Some(e) if bytes.get(k + e + 2..k + e + 2 + nome.len()).is_some_and(|b| b.eq_ignore_ascii_case(nome.as_bytes())) => break k + e,
                    Some(e) => k += e + 2,
                    None => break html.len(),
                }
            };
            continue;
        }
        nivel += 1;
        if nivel > MAX_ANINHAMENTO { return &html[..at]; }
    }
    html
}

pub fn extrair(html: &str, url: &str) -> Pagina {
    let html = cortar_aninhamento(html);
    let doc = scraper::Html::parse_document(html);
    let sel = |s: &str| scraper::Selector::parse(s).unwrap();
    let titulo = doc.select(&sel("meta[property='og:title']")).next().and_then(|m| m.value().attr("content")).map(espacos)
        .or_else(|| doc.select(&sel("title")).next().map(|t| espacos(&t.text().collect::<String>()))).unwrap_or_default();
    let descricao = doc.select(&sel("meta[name='description'], meta[property='og:description']")).next().and_then(|m| m.value().attr("content")).map(espacos).unwrap_or_default();
    let mut blocos = Vec::new();
    let mut atual = String::new();
    let mut vistos = HashSet::new();
    let raiz = doc.select(&sel("body")).next();
    if let Some(body) = raiz { andar(body, false, 0, &mut atual, &mut blocos, &mut vistos); }
    fechar(&mut atual, &mut blocos, &mut vistos, false);
    let base = reqwest::Url::parse(url).ok();
    let mut links = Vec::new();
    let mut ja = HashSet::new();
    for a in doc.select(&sel("a[href]")) {
        let Some(href) = a.value().attr("href") else { continue };
        if href.starts_with('#') || href.starts_with("javascript:") || href.starts_with("mailto:") { continue; }
        let Some(abs) = base.as_ref().and_then(|b| b.join(href).ok()) else { continue };
        let abs = abs.to_string();
        let texto = corte(&a.text().collect::<String>(), 120);
        if endereco_publico(&abs) && ja.insert(chave(&abs)) { links.push((abs, texto)); }
        if links.len() >= 400 { break; }
    }
    let titulo = entidades(&titulo);
    let video = super::odin_video::extrair(&doc, &titulo);
    Pagina { url: url.to_string(), titulo, descricao: entidades(&descricao), blocos, links, video, bytes: html.len(), pelo_buscador: None }
}

/// Profundidade máxima lida: uma página com milhares de elementos aninhados estouraria a pilha
/// e derrubaria a Ayla; texto real não fica tão fundo.
const MAX_PROFUNDIDADE: usize = 256;

fn andar(el: scraper::ElementRef<'_>, em_artigo: bool, profundidade: usize, atual: &mut String, blocos: &mut Vec<String>, vistos: &mut HashSet<String>) {
    if profundidade > MAX_PROFUNDIDADE { return; }
    let e = el.value();
    let nome = e.name();
    if PULAR.contains(&nome) || (nome == "header" && !em_artigo) { return; }
    if e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") || matches!(e.attr("role"), Some("navigation" | "banner" | "contentinfo" | "dialog" | "alert")) { return; }
    let classe = e.attr("class").unwrap_or_default().to_lowercase();
    if ["cookie", "consent", "newsletter", "share", "breadcrumb", "sidebar", "related", "advert", "promo"].iter().any(|c| classe.contains(c)) { return; }
    let em_artigo = em_artigo || nome == "article" || nome == "main";
    let titulo = matches!(nome, "h1" | "h2" | "h3" | "h4");
    if nome == "br" { atual.push(' '); return; }
    let bloco = BLOCO.contains(&nome) || titulo;
    if bloco { fechar(atual, blocos, vistos, false); }
    for filho in el.children() {
        if let Some(t) = filho.value().as_text() { atual.push_str(t); }
        else if let Some(f) = scraper::ElementRef::wrap(filho) { andar(f, em_artigo, profundidade + 1, atual, blocos, vistos); }
    }
    if bloco { fechar(atual, blocos, vistos, titulo); } else if matches!(nome, "span" | "a" | "strong" | "em" | "b" | "i" | "code") { atual.push(' '); }
}

fn fechar(atual: &mut String, blocos: &mut Vec<String>, vistos: &mut HashSet<String>, titulo: bool) {
    let t = entidades(&espacos(atual));
    atual.clear();
    let n = t.chars().count();
    if (titulo && (3..=200).contains(&n)) || n >= 40 {
        let t = if titulo { format!("## {t}") } else { t };
        if vistos.insert(t.clone()) { blocos.push(t); }
    }
}

/// Discussão do Reddit pela API pública: a postagem e os comentários mais votados.
fn reddit_json(corpo: &str, url: &str) -> Pagina {
    let Ok(v) = serde_json::from_str::<Value>(corpo) else { return Pagina { url: url.into(), ..Default::default() } };
    let post = &v[0]["data"]["children"][0]["data"];
    let mut blocos = Vec::new();
    if let Some(t) = post["selftext"].as_str().filter(|t| !t.is_empty()) { blocos.extend(blocos_de_texto(t)); }
    fn comentarios(lista: &Value, blocos: &mut Vec<String>, nivel: usize) {
        for c in lista["data"]["children"].as_array().into_iter().flatten() {
            if blocos.len() >= 80 { return; }
            let d = &c["data"];
            if let Some(texto) = d["body"].as_str() {
                let t = espacos(texto);
                if t.chars().count() >= 40 { blocos.push(format!("{} ({} pontos): {t}", if nivel == 0 { "Comentário" } else { "Resposta" }, d["score"].as_i64().unwrap_or(0))); }
                if nivel < 2 { comentarios(&d["replies"], blocos, nivel + 1); }
            }
        }
    }
    comentarios(&v[1], &mut blocos, 0);
    Pagina { url: url.into(), titulo: post["title"].as_str().unwrap_or_default().into(), blocos, ..Default::default() }
}

// ---------------------------------------------------------------------------------------------
// Trechos para o relatório

const VAZIAS: &[&str] = &["voce", "voces", "seu", "sua", "seus", "suas", "pode", "podem", "bem", "muito", "muita", "tambem", "ainda", "cada", "forma", "fazer", "ter", "tem", "vez", "mas", "pela", "pelo", "num", "numa", "aqui", "assim", "porque", "pois", "the", "you", "can", "will", "que", "para", "com", "uma", "como", "por", "mais", "dos", "das", "nos", "nas", "ser", "sao", "sobre", "qual", "quais", "quando", "onde",
    "isso", "esse", "essa", "este", "esta", "the", "and", "for", "with", "what", "how", "are", "from", "that", "this", "you", "your", "melhor", "melhores", "entre", "ate", "sem"];

/// Palavras de busca: minúsculas, sem acento, com 3 letras ou mais, fora das muito comuns.
pub fn termos(texto: &str) -> Vec<String> {
    fold(texto).split_whitespace().filter(|w| w.chars().count() >= 3 && !VAZIAS.contains(w)).map(str::to_string).collect()
}

/// Pesos das palavras: as do pedido valem 2, as das consultas geradas 1.
pub fn pesos(pedido: &str, consultas: &[String]) -> HashMap<String, f64> {
    let mut p = HashMap::new();
    for c in consultas { for t in termos(&sem_operadores(c)) { p.entry(t).or_insert(1.0); } }
    for t in termos(pedido) { p.insert(t, 2.0); }
    p
}

#[derive(Clone, Debug, Serialize)]
pub struct Trecho { pub fonte: usize, pub texto: String, pub pontos: f64 }

/// Junta blocos vizinhos em trechos de até ~900 caracteres (títulos ficam com o texto seguinte).
pub fn trechos_da_pagina(p: &Pagina) -> Vec<String> {
    let mut lista = Vec::new();
    let mut atual = String::new();
    for b in std::iter::once(&p.descricao).filter(|d| d.chars().count() >= 40).chain(p.blocos.iter()) {
        if !atual.is_empty() && atual.len() + b.len() > 900 && !atual.ends_with('\n') { lista.push(std::mem::take(&mut atual)); }
        if !atual.is_empty() { atual.push('\n'); }
        atual.push_str(&corte(b, 1600));
    }
    if !atual.trim().is_empty() { lista.push(atual); }
    lista
}

/// Os trechos que mais respondem ao pedido (BM25), até `orcamento` caracteres e `por_fonte` por
/// página, de volta na ordem das fontes. `paginas[i]` é a fonte `i`.
pub fn escolher_trechos(paginas: &[&Pagina], pesos: &HashMap<String, f64>, orcamento: usize, por_fonte: usize) -> Vec<Trecho> {
    let mut todos: Vec<(usize, String, Vec<String>)> = Vec::new();
    for (i, p) in paginas.iter().enumerate() {
        for t in trechos_da_pagina(p) { let palavras = termos(&t); todos.push((i, t, palavras)); }
    }
    if todos.is_empty() { return Vec::new(); }
    let n = todos.len() as f64;
    let media = todos.iter().map(|(_, _, w)| w.len()).sum::<usize>() as f64 / n;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for (_, _, w) in &todos { for t in w.iter().map(String::as_str).collect::<HashSet<_>>() { if pesos.contains_key(t) { *df.entry(t).or_default() += 1; } } }
    let (k, b) = (1.2, 0.75);
    let mut pontuados: Vec<(Trecho, f64)> = todos.iter().enumerate().map(|(j, (fonte, texto, w))| {
        let mut tf: HashMap<&str, usize> = HashMap::new();
        for t in w { if pesos.contains_key(t.as_str()) { *tf.entry(t).or_default() += 1; } }
        let len = w.len().max(1) as f64;
        let mut s: f64 = tf.iter().map(|(t, &f)| {
            let idf = ((n - df[t] as f64 + 0.5) / (df[t] as f64 + 0.5) + 1.0).ln();
            pesos[*t] * idf * (f as f64 * (k + 1.0)) / (f as f64 + k * (1.0 - b + b * len / media))
        }).sum();
        // Palavras diferentes do pedido no mesmo trecho valem mais que uma repetida.
        s *= 1.0 + 0.15 * tf.len() as f64;
        // Começo da página (resumo, introdução) e fontes melhor colocadas ganham um pouco.
        if j == 0 || todos.get(j.wrapping_sub(1)).is_some_and(|(f, _, _)| f != fonte) { s *= 1.15; }
        s *= 1.0 + 0.3 / (1.0 + *fonte as f64 / 5.0);
        // Trecho que só tem uma palavra solta do pedido (ex.: "temperatura" numa previsão do tempo) não entra.
        let c = cobertura(texto, pesos);
        let s = if c < 0.5 { 0.0 } else { s };
        (Trecho { fonte: *fonte, texto: texto.clone(), pontos: s }, c)
    }).filter(|(t, _)| t.pontos > 0.0).collect();
    // Com trechos de sobra (de fontes diferentes) com todas as palavras do pedido, os que têm só
    // parte delas saem (ex.: "marcela souza" numa pesquisa por "marcela ferreira").
    let completas: HashSet<usize> = pontuados.iter().filter(|(_, c)| *c > 0.99).map(|(t, _)| t.fonte).collect();
    if completas.len() >= 4 { pontuados.retain(|(_, c)| *c > 0.99); }
    let mut pontuados: Vec<Trecho> = pontuados.into_iter().map(|(t, _)| t).collect();
    pontuados.sort_by(|a, b| b.pontos.total_cmp(&a.pontos));
    let mut usados = 0;
    let mut por: HashMap<usize, usize> = HashMap::new();
    let mut escolhidos: Vec<(usize, Trecho)> = Vec::new();
    for (ordem, t) in pontuados.into_iter().enumerate() {
        let c = por.entry(t.fonte).or_default();
        if *c >= por_fonte || usados + t.texto.len() > orcamento { continue; }
        *c += 1;
        usados += t.texto.len();
        escolhidos.push((ordem, t));
    }
    escolhidos.sort_by_key(|(ordem, t)| (t.fonte, *ordem));
    escolhidos.into_iter().map(|(_, t)| t).collect()
}

/// Botões de compartilhar, login e comentários não são páginas do assunto.
pub fn link_de_servico(url: &str) -> bool {
    let h = dominio(url);
    let u = url.to_lowercase();
    ["api.whatsapp.com", "wa.me", "t.me", "telegram.me", "facebook.com", "twitter.com", "x.com", "linkedin.com", "pinterest.com", "threads.net", "bsky.app", "instagram.com", "tiktok.com"].iter().any(|s| h == *s || h.ends_with(&format!(".{s}")))
        || ["share=", "/share", "sharer", "intent/", "/login", "/signin", "/cadastro", "/wp-login", "replytocom", "/feed", "/tag/", "/author/", "/autor/", "/page/", "#comment"].iter().any(|m| u.contains(m))
}

/// Links das páginas lidas que parecem continuar o assunto (para a próxima rodada): palavras do
/// pedido no texto do link ou no endereço.
pub fn links_promissores(paginas: &[&Pagina], pesos: &HashMap<String, f64>, lidas: &HashSet<String>, quantos: usize) -> Vec<Achado> {
    let mut vistos = HashSet::new();
    let mut lista: Vec<(f64, Achado)> = Vec::new();
    for p in paginas {
        let origem = dominio(&p.url);
        for (url, texto) in &p.links {
            let k = chave(url);
            if lidas.contains(&k) || buscador(url) || link_de_servico(url) || !vistos.insert(k) { continue; }
            let ext = url.rsplit('.').next().unwrap_or_default().to_lowercase();
            if ["jpg", "jpeg", "png", "gif", "webp", "svg", "zip", "exe", "mp4", "mp3", "css", "js"].contains(&ext.as_str()) { continue; }
            let palavras: HashSet<String> = termos(&format!("{texto} {}", url.replace(['/', '-', '_', '.'], " "))).into_iter().collect();
            let s: f64 = palavras.iter().filter_map(|w| pesos.get(w)).sum();
            if s < 3.0 { continue; }
            // Links para outros sites trazem variedade; os do mesmo site, aprofundamento.
            let s = s * if dominio(url) == origem { 1.0 } else { 1.2 };
            lista.push((s, Achado { url: url.clone(), titulo: texto.clone(), motor: "Links das páginas".into(), ..Default::default() }));
        }
    }
    lista.sort_by(|a, b| b.0.total_cmp(&a.0));
    lista.into_iter().take(quantos).enumerate().map(|(i, (_, mut a))| { a.posicao = i; a }).collect()
}

// ---------------------------------------------------------------------------------------------
// Sem IA: consultas por regras e relatório montado com trechos das fontes (decisão do usuário,
// 06/12/2026: o Odin funciona independente de IA; a IA, quando houver, só redige uma versão a mais).

/// Consultas da primeira rodada sem modelo: o pedido de vários ângulos (opiniões, guias,
/// comparações, documentos, enciclopédia).
pub fn consultas_por_regras(pedido: &str, quantas: usize) -> Vec<String> {
    let simples = sem_operadores(pedido);
    let chave: String = termos(&simples).into_iter().take(6).collect::<Vec<_>>().join(" ");
    let base = if chave.split_whitespace().count() >= 2 { chave } else { simples.clone() };
    let modelos = ["{} site:reddit.com", "{} guia completo", "\"{}\"", "{} comparação", "{} problemas", "{} filetype:pdf", "{} site:wikipedia.org", "{} dicas", "{} review", "{} forum", "{} 2026"];
    let mut vistos = HashSet::new();
    vistos.insert(fold(&simples));
    modelos.iter().map(|m| m.replace("{}", &base)).filter(|c| vistos.insert(fold(c))).take(quantas).collect()
}

/// Consultas das rodadas seguintes sem modelo: as palavras do pedido com as palavras que mais
/// aparecem nos melhores trechos lidos e ainda não foram buscadas (expansão pelo que se leu).
pub fn consultas_seguintes(pedido: &str, trechos: &[Trecho], ja: &[String], quantas: usize) -> Vec<String> {
    let base: Vec<String> = termos(pedido).into_iter().take(4).collect();
    if base.is_empty() { return Vec::new(); }
    let buscadas: HashSet<String> = ja.iter().flat_map(|c| termos(c)).chain(base.iter().cloned()).collect();
    let mut freq: HashMap<String, (usize, HashSet<usize>)> = HashMap::new();
    for t in trechos.iter().take(60) {
        for w in termos(&t.texto) {
            if buscadas.contains(&w) || w.chars().all(|c| c.is_ascii_digit()) || w.chars().count() < 4 { continue; }
            let e = freq.entry(w).or_default();
            e.0 += 1;
            e.1.insert(t.fonte);
        }
    }
    // Palavras que aparecem em várias fontes valem mais que as repetidas numa só.
    let mut lista: Vec<(String, f64)> = freq.into_iter().filter(|(_, (_, f))| f.len() >= 2).map(|(w, (n, f))| (w, n as f64 * f.len() as f64)).collect();
    lista.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let base = base.join(" ");
    lista.chunks(2).take(quantas).map(|par| format!("{base} {}", par.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(" "))).collect()
}

/// Frases de um trecho (sem os títulos de seção), entre 40 e 420 caracteres.
pub fn frases(texto: &str) -> Vec<String> {
    let mut lista = Vec::new();
    for linha in texto.lines().filter(|l| !l.starts_with("## ")) {
        let mut atual = String::new();
        let chars: Vec<char> = linha.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            atual.push(c);
            let fim = matches!(c, '.' | '!' | '?') && chars.get(i + 1).is_some_and(|n| n.is_whitespace()) && chars.get(i + 2).is_some_and(|n| n.is_uppercase() || n.is_ascii_digit() || *n == '"' || *n == '“');
            if fim { lista.push(std::mem::take(&mut atual)); }
        }
        lista.push(atual);
    }
    lista.into_iter().map(|f| espacos(&f)).filter(|f| { let n = f.chars().count(); (40..=420).contains(&n) }).collect()
}

/// Frases de chamada do site ("Descubra…", "Veja o guia…", "Confira…"), que não informam nada.
fn chamada(frase: &str) -> bool {
    let f = fold(frase);
    [" descubra ", " veja ", " confira ", " saiba ", " clique ", " leia ", " acesse ", " inscreva ", " assine ", " baixe ", " siga ", " compartilhe ", " se quiser ", " um salve ", " neste artigo ", " neste post ", " nesse artigo ", " learn more ", " click ", " read more ", " subscribe "]
        .iter().any(|c| f.starts_with(c)) || f.contains(" nosso post ") || f.contains(" nosso guia ") || f.contains(" nosso artigo ")
}

/// Uma fonte citada no relatório: número, título, domínio e os trechos escolhidos.
pub struct Citada<'a> { pub n: usize, pub titulo: &'a str, pub dominio: &'a str, pub trechos: &'a [String] }

/// Relatório sem IA: resumo com as frases que mais respondem ao pedido (de fontes diferentes,
/// sem repetir a mesma ideia), o que cada fonte diz e os números encontrados. Tudo é texto das
/// próprias páginas, citado com [n].
pub fn relatorio_extrativo(pedido: &str, pesos: &HashMap<String, f64>, fontes: &[Citada<'_>]) -> String {
    struct Frase { n: usize, texto: String, termos: HashSet<String>, pontos: f64, numero: bool, inteira: bool }
    let mut todas: Vec<Frase> = Vec::new();
    for f in fontes {
        for (j, t) in f.trechos.iter().enumerate() {
            for fr in frases(t) {
                let ts: HashSet<String> = termos(&fr).into_iter().collect();
                let casadas: f64 = ts.iter().filter_map(|w| pesos.get(w)).sum();
                // Perguntas e frases que só repetem o pedido não respondem nada: a frase precisa de
                // palavras novas e de parte do pedido.
                let novas = ts.iter().filter(|w| !pesos.contains_key(*w)).count();
                if casadas <= 0.0 || fr.ends_with('?') || novas < 3 || cobertura(&fr, pesos) < 0.34 || chamada(&fr) { continue; }
                let numero = fr.chars().any(|c| c.is_ascii_digit());
                // Frase inteira termina com pontuação (títulos e chamadas de lista não).
                let inteira = fr.ends_with(['.', '!', ';']) || fr.ends_with(".\"") || fr.ends_with(".”");
                // Relato em primeira pessoa ("me deparei", "eu acho") informa menos que um fato.
                let dobrado = fold(&fr);
                let relato = [" me ", " eu ", " meu ", " minha ", " nos ", " i ", " my "].iter().any(|w| dobrado.contains(w));
                // Frases diretas, do primeiro trecho e com números (dados) ganham.
                let pontos = casadas * (1.0 + if numero { 0.4 } else { 0.0 } + if j == 0 { 0.1 } else { 0.0 }) * if relato { 0.5 } else { 1.0 } / (1.0 + fr.chars().count() as f64 / 600.0);
                todas.push(Frase { n: f.n, texto: fr, termos: ts, pontos, numero, inteira });
            }
        }
    }
    if todas.is_empty() { return String::new(); }
    let parecida = |a: &HashSet<String>, b: &HashSet<String>| { let i = a.intersection(b).count() as f64; i / (a.len() + b.len()).saturating_sub(i as usize).max(1) as f64 > 0.55 };
    let mut ordem: Vec<usize> = (0..todas.len()).collect();
    ordem.sort_by(|&a, &b| todas[b].pontos.total_cmp(&todas[a].pontos));
    let mut usadas: Vec<usize> = Vec::new();
    let mut resumo = Vec::new();
    let mut por_fonte: HashMap<usize, usize> = HashMap::new();
    for &i in &ordem {
        if resumo.len() >= 5 { break; }
        let c = por_fonte.entry(todas[i].n).or_default();
        if *c >= 2 || !todas[i].inteira || usadas.iter().any(|&u| parecida(&todas[u].termos, &todas[i].termos)) { continue; }
        *c += 1;
        usadas.push(i);
        resumo.push(format!("{} [{}]", todas[i].texto, todas[i].n));
    }
    let mut s = format!("_Resumo montado sem IA com trechos de {} {} sobre “{}”._\n\n## Resumo\n\n{}\n", fontes.len(), if fontes.len() == 1 { "página" } else { "páginas" }, corte(pedido, 140), resumo.join(" "));
    let numeros: Vec<String> = ordem.iter().filter(|&&i| todas[i].numero && todas[i].inteira && !usadas.contains(&i)).filter(|&&i| !usadas.iter().any(|&u| parecida(&todas[u].termos, &todas[i].termos)))
        .take(6).map(|&i| format!("- {} [{}]", todas[i].texto, todas[i].n)).collect();
    if !numeros.is_empty() { s.push_str(&format!("\n## Números e dados\n\n{}\n", numeros.join("\n"))); }
    s.push_str("\n## O que cada fonte diz\n");
    for f in fontes.iter().take(15) {
        let mut minhas: Vec<&Frase> = todas.iter().filter(|x| x.n == f.n).collect();
        minhas.sort_by(|a, b| b.pontos.total_cmp(&a.pontos));
        let mut escolhidas: Vec<&Frase> = Vec::new();
        for fr in minhas { if escolhidas.len() < 3 && !escolhidas.iter().any(|e| parecida(&e.termos, &fr.termos)) { escolhidas.push(fr); } }
        if escolhidas.is_empty() { continue; }
        s.push_str(&format!("\n### [{}] {} · {}\n\n{}\n", f.n, if f.titulo.is_empty() { f.dominio } else { f.titulo }, f.dominio, escolhidas.iter().map(|e| format!("- {}", e.texto)).collect::<Vec<_>>().join("\n")));
    }
    s
}

// ---------------------------------------------------------------------------------------------
// Medições (latência, CPU e RAM do processo)

/// Tempo de CPU do processo (usuário + sistema), em segundos.
pub fn cpu_segundos() -> f64 {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else { return 0.0 };
    // Os campos depois do nome do programa (entre parênteses): utime e stime são o 12º e o 13º.
    let campos: Vec<&str> = stat.rsplit_once(')').map(|(_, r)| r.split_whitespace().collect()).unwrap_or_default();
    let ticks: f64 = campos.get(11).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) + campos.get(12).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    ticks / 100.0
}

/// Memória residente do processo, em MB.
pub fn ram_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok())).map_or(0.0, |kb| kb / 1024.0)
}

/// Cronômetro das fases.
pub struct Relogio { inicio: Instant }
impl Default for Relogio { fn default() -> Self { Self { inicio: Instant::now() } } }
impl Relogio { pub fn ms(&self) -> u64 { self.inicio.elapsed().as_millis() as u64 } }

#[cfg(test)]
mod tests {
    #[test]
    fn pagina_muito_aninhada_nao_derruba_o_processo() {
        // Antes, cada nível era uma chamada recursiva: 30 mil `<div>` estouravam a pilha.
        let html = format!("<html><body><p>Topo do artigo com texto suficiente para virar bloco.</p>{}fundo{}</body></html>", "<div>".repeat(30_000), "</div>".repeat(30_000));
        let pagina = std::thread::Builder::new().stack_size(2 << 20).spawn(move || extrair(&html, "https://exemplo.com/a")).unwrap().join().unwrap();
        assert!(pagina.blocos.iter().any(|b| b.contains("Topo do artigo")));
        // O pré-passo corta o aninhamento absurdo antes do parser (quadrático na profundidade).
        let fundo = format!("<body><p>a</p>{}x", "<div>".repeat(5_000));
        assert!(cortar_aninhamento(&fundo).len() < fundo.len());
        let normal = "<!doctype html><html><head><script>if (a<b) x()</script><style>p{}</style></head><body><ul><li>1<li>2</ul><p>um<p>dois<br><img src=a.png><div><span>x</span></div></body></html>";
        assert_eq!(cortar_aninhamento(normal), normal, "página comum fica inteira");
        let t = std::time::Instant::now();
        let _ = extrair(&format!("<body>{}fundo</body>", "<div>".repeat(200_000)), "https://exemplo.com/b");
        assert!(t.elapsed() < std::time::Duration::from_secs(20), "{:?}", t.elapsed());
    }

    use super::*;

    #[test]
    fn duckduckgo_tira_o_redirecionador_e_os_anuncios() {
        let html = r#"<div class="result results_links result--ad"><a class="result__a" href="https://anuncio.com/x">Anúncio</a></div>
            <div class="result results_links"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexemplo.org%2Fartigo%3Fa%3D1&amp;rut=x">Artigo &amp; mais</a>
            <a class="result__snippet">Um trecho do artigo.</a></div>"#;
        let r = Motor::DuckDuckGo.ler(html);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].url, "https://exemplo.org/artigo?a=1");
        assert_eq!(r[0].titulo, "Artigo & mais");
        assert_eq!(r[0].trecho, "Um trecho do artigo.");
        assert_eq!(r[0].motor, "DuckDuckGo");
    }

    #[test]
    fn bing_rss_e_apis() {
        let rss = "<rss><channel><item><title>Título &amp; A</title><link>https://a.com/1</link><description>Desc</description></item><item><title>B</title><link>http://localhost/x</link></item></channel></rss>";
        let r = Motor::Bing.ler(rss);
        assert_eq!(r.len(), 1, "localhost fica de fora");
        assert_eq!(r[0].titulo, "Título & A");
        let wiki = r#"{"query":{"search":[{"title":"Café com leite","snippet":"bebida <span class=\"searchmatch\">quente</span>"}]}}"#;
        let w = Motor::WikipediaPt.ler(wiki);
        assert_eq!(w[0].url, "https://pt.wikipedia.org/wiki/Caf%C3%A9_com_leite");
        assert_eq!(w[0].trecho, "bebida quente");
        assert!(Motor::WikipediaPt.api() && !Motor::Bing.api() && Motor::DuckDuckGo.devagar());
        let hn = r#"{"hits":[{"title":"Show HN","url":"","objectID":"42"},{"title":"Link","url":"https://b.org/p","objectID":"1"}]}"#;
        let h = Motor::HackerNews.ler(hn);
        assert_eq!(h[0].url, "https://news.ycombinator.com/item?id=42");
        assert_eq!(h[1].url, "https://b.org/p");
    }

    #[test]
    fn apis_vao_sem_operadores() {
        assert_eq!(sem_operadores("\"rust async\" site:reddit.com tokio"), "rust async tokio");
        assert!(Motor::GitHub.endereco("tokio site:github.com").ends_with("q=tokio"));
        assert!(Motor::DuckDuckGo.endereco("a site:b.com").contains("site%3Ab.com"));
    }

    #[test]
    fn juntar_sem_repetir_e_com_bonus() {
        let a = |url: &str, motor: &str, posicao| Achado { url: url.into(), titulo: "t".into(), motor: motor.into(), posicao, ..Default::default() };
        let f = juntar(vec![a("https://www.x.com/a/?utm_source=z#topo", "Bing", 3), a("https://x.com/a", "DuckDuckGo", 4), a("https://y.com/b", "Bing", 0)]);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].dominio, "x.com", "achada por dois buscadores fica à frente");
        assert_eq!(f[0].motores, vec!["Bing", "DuckDuckGo"]);
        assert_eq!(chave("https://www.x.com/a/?utm_source=z&id=3#t"), "x.com/a?id=3");
        assert_eq!(sem_rastreio("https://a.com/p/?utm_medium=organic&id=2&utm_source=y"), "https://a.com/p/?id=2");
    }

    #[test]
    fn relevancia_rebaixa_o_que_nao_e_do_assunto() {
        let mut f = vec![
            Fonte { url: "https://clima.com/previsao/cachoeirinha".into(), titulo: "Previsão do tempo em Cachoeirinha".into(), trecho: "Temperatura máxima de 30 graus".into(), pontos: 1.0, ..Default::default() },
            Fonte { url: "https://cafe.com/temperatura-agua-cafe-coado".into(), titulo: "Temperatura da água para café coado".into(), pontos: 0.5, ..Default::default() },
        ];
        relevancia(&mut f, &pesos("temperatura ideal da água para café coado", &[]));
        assert_eq!(f[0].url, "https://cafe.com/temperatura-agua-cafe-coado");
        // Com 8 resultados bons, os fora do assunto saem.
        let mut g: Vec<Fonte> = (0..8).map(|i| Fonte { url: format!("https://c{i}.com/agua-cafe-coado"), titulo: "Temperatura ideal da água do café coado".into(), pontos: 0.1, ..Default::default() }).collect();
        g.push(Fonte { url: "https://clima.com/".into(), titulo: "Previsão do tempo".into(), trecho: "temperatura".into(), pontos: 9.0, ..Default::default() });
        relevancia(&mut g, &pesos("temperatura ideal da água para café coado", &[]));
        assert_eq!(g.len(), 8);
        // Sem nenhuma palavra do pedido sai mesmo com poucos resultados bons; a pesquisa da nuvem fica.
        let mut h = vec![
            Fonte { url: "https://claro.com.br/tv".into(), titulo: "Claro encerra TV via satélite".into(), pontos: 5.0, ..Default::default() },
            Fonte { url: "https://exemplo.org/p/1".into(), motores: vec!["Pesquisa da nuvem".into()], pontos: 0.1, ..Default::default() },
            Fonte { url: "https://cafe.com/".into(), titulo: "Café coado em casa".into(), pontos: 0.1, ..Default::default() },
        ];
        relevancia(&mut h, &pesos("temperatura ideal da água para café coado", &[]));
        assert_eq!(h.iter().map(|f| f.url.as_str()).collect::<Vec<_>>().len(), 2);
        assert!(h.iter().all(|f| !f.url.contains("claro")));
    }

    #[test]
    fn erros_de_digitacao() {
        assert_eq!(distancia("rivres", "rivers"), 1);
        assert_eq!(distancia("marcla", "marcela"), 1);
        assert_eq!(distancia("tempratura", "temperatura"), 1);
        let p = pesos("marcla fereira instagram", &[]);
        assert!(cobertura("Marcela Ferreira Instagram profile", &p) > 0.99, "aceita o erro do pedido");
        assert!(cobertura("Pedra no rio", &pesos("cafe coado", &[])) < 0.01, "palavra curta só igual");
        let achado = |t: &str| Achado { url: "https://x.com/a".into(), titulo: t.into(), ..Default::default() };
        let lixo = [achado("Claro encerra TV via satélite"), achado("WhatsApp Web"), achado("Ferreiro Vasco")];
        let bons = [achado("Marcela Ferreira Instagram"), achado("marcela ferreira instagram fotos"), achado("Marcela Ferreira perfil instagram"), achado("Marcela Ferreira")];
        let t = correcoes("marcla fereira instagram", &bons, &[]);
        assert_eq!(corrigir("Marcla fereira, instagram", &t), "marcela ferreira, instagram");
        assert!(correcoes("marcela ferreira instagram", &lixo, &[]).is_empty(), "nome raro com lixo não vira outro nome");
        assert!(correcoes("marcela ferreira instagram", &bons, &[]).is_empty(), "escrito certo não muda");
        let t = correcoes("tempratura ideal agua cafe", &[], &["temperatura ideal agua cafe".to_string()]);
        assert_eq!(t, vec![("tempratura".to_string(), "temperatura".to_string())], "correção do buscador");
    }

    #[test]
    fn pagina_que_nao_abre_entra_pelo_texto_do_buscador() {
        let f = Fonte { url: "https://x.com/p".into(), titulo: "Marcela Ferreira".into(), trecho: "Marcela Ferreira tem um perfil com fotos, vídeos e preço da assinatura mensal informado na página.".into(), ..Default::default() };
        let p = pagina_do_buscador(&f, "a página só abre com JavaScript").unwrap();
        assert_eq!((p.blocos.len(), p.pelo_buscador.as_deref()), (1, Some("a página só abre com JavaScript")));
        assert!(pagina_do_buscador(&Fonte { trecho: "curto".into(), ..f }, "x").is_none());
    }

    #[test]
    fn com_trechos_completos_de_sobra_os_parciais_saem() {
        let pag = |t: &str| Pagina { url: "https://a.com".into(), blocos: vec![t.into()], ..Default::default() };
        let mut ps: Vec<Pagina> = (0..4).map(|i| pag(&format!("Marcela Ferreira tem perfil no Instagram com fotos número {i}."))).collect();
        ps.push(pag("Marcela Souza tem perfil no Instagram com muitas fotos."));
        let refs: Vec<&Pagina> = ps.iter().collect();
        let t = escolher_trechos(&refs, &pesos("marcela ferreira instagram", &[]), 50_000, 3);
        assert_eq!(t.len(), 4);
        assert!(t.iter().all(|t| t.fonte < 4));
        // Com poucos completos, os parciais continuam.
        let t = escolher_trechos(&refs[2..], &pesos("marcela ferreira instagram", &[]), 50_000, 3);
        assert_eq!(t.len(), 3);
    }

    #[test]
    fn brave_api_le_resultados_e_correcao() {
        let corpo = r#"{"query":{"original":"marcla fereira","altered":"marcela ferreira"},"web":{"results":[{"url":"https://exemplo.org/b","title":"<strong>Marcela</strong> Ferreira","description":"Perfil &amp; fotos","extra_snippets":["mais um trecho"]}]}}"#;
        let l = Motor::BraveApi.ler(corpo);
        assert_eq!((l[0].titulo.as_str(), l[0].trecho.as_str(), l[0].motor.as_str()), ("Marcela Ferreira", "Perfil & fotos mais um trecho", "Brave (API)"));
        assert_eq!(correcao_do_buscador(Motor::BraveApi, corpo).as_deref(), Some("marcela ferreira"));
        assert_eq!(correcao_do_buscador(Motor::WikipediaEn, r#"{"query":{"searchinfo":{"suggestion":"joan rivers"},"search":[]}}"#).as_deref(), Some("joan rivers"));
        assert!(Motor::BraveApi.endereco("x").contains("safesearch=off"));
    }

    #[test]
    fn buscadores_sem_filtro_de_conteudo() {
        assert!(Motor::DuckDuckGo.endereco("x").contains("kp=-2"));
        assert!(Motor::Bing.endereco("x").contains("adlt=off"));
        assert!(Motor::Brave.endereco("x").contains("safesearch=off"));
        assert!(Motor::Mojeek.endereco("x").contains("safe=0"));
    }

    #[test]
    fn escolher_limita_por_site() {
        let f: Vec<Fonte> = (0..5).map(|i| Fonte { url: format!("https://a.com/{i}"), dominio: "a.com".into(), ..Default::default() })
            .chain(std::iter::once(Fonte { url: "https://b.com/".into(), dominio: "b.com".into(), ..Default::default() })).collect();
        let mut por = HashMap::new();
        let e = escolher(&f, &HashSet::new(), 10, 2, &mut por);
        assert_eq!(e.iter().map(|f| f.dominio.as_str()).collect::<Vec<_>>(), vec!["a.com", "a.com", "b.com"]);
    }

    #[test]
    fn extrair_pula_menus_e_junta_paragrafos() {
        let html = r#"<html><head><title>Pagina</title><meta name="description" content="Resumo da página sobre café"></head><body>
            <nav><a href="/menu">Menu principal com muitos itens de navegação aqui</a></nav>
            <header><p>Cabeçalho do site que não interessa a ninguém mesmo</p></header>
            <article><header><h1>Como fazer café coado</h1></header>
            <p>O café coado precisa de água a 92 graus e moagem média para extrair bem o sabor.</p>
            <div class="cookie-banner"><p>Aceite os cookies para continuar navegando neste site agora</p></div>
            <ul><li>Use 10 gramas de pó para cada 100 ml de água <a href="/proporcao">proporção</a> ideal.</li></ul>
            <script>var x = "texto de script que não deve aparecer em lugar nenhum";</script></article>
            <footer><p>Rodapé com direitos reservados e outras coisas do site</p></footer></body></html>"#;
        let p = extrair(html, "https://cafe.com/guia");
        assert_eq!(p.titulo, "Pagina");
        assert_eq!(p.descricao, "Resumo da página sobre café");
        assert_eq!(p.blocos[0], "## Como fazer café coado");
        assert!(p.blocos.iter().any(|b| b.contains("92 graus")));
        assert!(p.blocos.iter().any(|b| b.contains("10 gramas") && b.contains("proporção ideal")), "{:?}", p.blocos);
        assert!(!p.blocos.iter().any(|b| b.contains("Menu") || b.contains("Cabeçalho") || b.contains("cookies") || b.contains("script") || b.contains("Rodapé")), "{:?}", p.blocos);
        assert!(p.links.iter().any(|(u, _)| u == "https://cafe.com/proporcao"));
    }

    #[test]
    fn trechos_relevantes_primeiro_e_na_ordem_das_fontes() {
        let p0 = Pagina { url: "https://a.com".into(), blocos: vec!["Receita de bolo de cenoura com cobertura de chocolate e muito amor.".into(); 1], ..Default::default() };
        let p1 = Pagina { url: "https://b.com".into(), blocos: vec!["História do futebol brasileiro e campeonatos mundiais disputados.".into(), "O café coado na temperatura certa de 92 graus fica muito melhor.".into()], ..Default::default() };
        let pesos = pesos("café coado temperatura", &["temperatura ideal café".into()]);
        let t = escolher_trechos(&[&p0, &p1], &pesos, 10_000, 3);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].fonte, 1);
        assert!(t[0].texto.contains("92 graus"));
    }

    #[test]
    fn enderecos_da_resposta_da_nuvem() {
        let texto = "Veja [Guia do café](https://cafe.com/guia). Também https://outro.org/p, e http://192.168.0.1/x.";
        let l = enderecos_no_texto(texto);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].titulo, "Guia do café");
        assert_eq!(l[1].url, "https://outro.org/p");
    }

    #[test]
    fn captcha_corta_entre_letras() {
        let corpo = format!("{}í{}", "a".repeat(59_999), " g-recaptcha");
        assert!(!captcha(&corpo), "o marcador está depois do corte");
        assert!(captcha(&format!("çã{}", "<div class=\"g-recaptcha\">")));
    }

    #[test]
    fn links_de_servico_e_chamadas() {
        assert!(link_de_servico("https://api.whatsapp.com/send?text=x") && link_de_servico("https://a.com/post/?share=facebook") && !link_de_servico("https://a.com/cafe-coado"));
        assert_eq!(chave("https://a.com/post/?share=telegram"), chave("https://a.com/post/"));
        assert!(chamada("Descubra a temperatura ideal da água para o café.") && chamada("Se quiser aprofundar, veja o guia.") && !chamada("A água deve estar entre 90 e 96 graus."));
    }

    #[test]
    fn entidades_numericas() {
        assert_eq!(entidades("P&#227;o &#x26; caf&eacute;"), "Pão & caf&eacute;");
        assert_eq!(entidades("&amp;lt; &lt;b&gt; çã&quot; &#999999999; & fim"), "&lt; <b> çã\" &#999999999; & fim");
        let longo = "&#65;".repeat(50_000);
        let t = std::time::Instant::now();
        assert_eq!(entidades(&longo).len(), 50_000);
        assert!(t.elapsed() < std::time::Duration::from_secs(1), "linear");
    }

    #[test]
    fn reddit_pela_api() {
        let corpo = r#"[{"data":{"children":[{"data":{"title":"Melhor moedor?","selftext":"Quero um moedor manual bom para café coado em casa."}}]}},
            {"data":{"children":[{"data":{"body":"O Timemore C2 é ótimo pelo preço e mói bem para coado.","score":40,"replies":""}}]}}]"#;
        let p = reddit_json(corpo, "https://www.reddit.com/r/cafe/comments/x/y/");
        assert_eq!(p.titulo, "Melhor moedor?");
        assert_eq!(p.blocos.len(), 2);
        assert!(p.blocos[1].starts_with("Comentário (40 pontos)"));
    }

    #[test]
    fn links_que_seguem_o_assunto() {
        let p = Pagina { url: "https://a.com/x".into(), links: vec![("https://a.com/cafe-coado-temperatura".into(), "Temperatura do café coado".into()), ("https://a.com/contato".into(), "Contato".into()), ("https://b.com/foto.jpg".into(), "café coado".into())], ..Default::default() };
        let l = links_promissores(&[&p], &pesos("café coado temperatura", &[]), &HashSet::new(), 5);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].url, "https://a.com/cafe-coado-temperatura");
    }

    #[test]
    fn consultas_sem_ia() {
        let c = consultas_por_regras("qual a temperatura ideal para café coado?", 4);
        assert_eq!(c, vec!["temperatura ideal cafe coado site:reddit.com", "temperatura ideal cafe coado guia completo", "\"temperatura ideal cafe coado\"", "temperatura ideal cafe coado comparação"]);
        let trechos = vec![
            Trecho { fonte: 0, texto: "A moagem média e o filtro de papel mudam a extração do café coado.".into(), pontos: 1.0 },
            Trecho { fonte: 1, texto: "Use moagem média; o filtro de papel segura os óleos.".into(), pontos: 1.0 },
            Trecho { fonte: 1, texto: "Chaleira elétrica ajuda.".into(), pontos: 1.0 },
        ];
        let s = consultas_seguintes("temperatura café coado", &trechos, &["temperatura cafe coado guia".into()], 2);
        assert_eq!(s, vec!["temperatura cafe coado filtro media", "temperatura cafe coado moagem papel"], "só palavras de duas fontes ou mais, sem a da chaleira");
    }

    #[test]
    fn frases_separadas_sem_titulos() {
        let f = frases("## Título da seção\nA água deve estar entre 90 e 96 graus para o café coado. Use 10 g de pó para cada 100 ml de água sempre. ok.");
        assert_eq!(f, vec!["A água deve estar entre 90 e 96 graus para o café coado.", "Use 10 g de pó para cada 100 ml de água sempre. ok."]);
    }

    #[test]
    fn relatorio_sem_ia_cita_e_nao_repete() {
        let a = vec!["A temperatura ideal da água para o café coado fica entre 90 e 96 graus Celsius. Água fervendo queima o pó e deixa o café amargo.".to_string()];
        let b = vec!["Para café coado, a temperatura ideal da água fica entre 90 e 96 graus Celsius. O tempo total de preparo deve ser de três a quatro minutos para a temperatura certa.".to_string()];
        let pesos = pesos("temperatura ideal café coado", &[]);
        let r = relatorio_extrativo("temperatura ideal café coado", &pesos, &[Citada { n: 1, titulo: "Guia", dominio: "a.com", trechos: &a }, Citada { n: 2, titulo: "", dominio: "b.org", trechos: &b }]);
        assert!(r.starts_with("_Resumo montado sem IA com trechos de 2 páginas"), "{r}");
        assert!(r.contains("## Resumo") && r.contains("## O que cada fonte diz") && r.contains("### [2] b.org · b.org"), "{r}");
        let resumo = r.split("## Resumo").nth(1).unwrap().split("\n## ").next().unwrap();
        assert_eq!(resumo.matches("entre 90 e 96 graus").count(), 1, "a mesma ideia de duas fontes aparece uma vez: {resumo}");
        assert!(resumo.contains("[1]") || resumo.contains("[2]"));
        assert!(relatorio_extrativo("x", &pesos, &[]).is_empty());
        // Relato em primeira pessoa e título sem pontuação ficam fora do resumo.
        let c = vec!["Dias atrás me deparei com uma conversa sobre a temperatura ideal do café coado em casa. A temperatura ideal da água para café coado fica entre 92 e 96 graus segundo baristas. Moagem V60 e café coado em 7 segredos do melhor preparo".to_string()];
        let r = relatorio_extrativo("temperatura ideal café coado", &pesos, &[Citada { n: 1, titulo: "", dominio: "c.com", trechos: &c }]);
        let resumo = r.split("## Resumo").nth(1).unwrap().split("\n## ").next().unwrap();
        assert!(resumo.trim_start().starts_with("A temperatura ideal da água"), "{resumo}");
        assert!(!r.split("## O que cada fonte diz").next().unwrap().contains("7 segredos"), "{r}");
    }
}
