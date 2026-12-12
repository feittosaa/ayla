//! Odin › resumo da busca reversa: o que os sites acharam, juntado para a pessoa não precisar
//! abrir resultado por resultado (pedido do usuário, 09/12/2026).
//!
//! - **Provável original:** a maior cópia da imagem (outros tamanhos do Yandex e a imagem de cada
//!   página), com a página onde ela está.
//! - **O que é:** etiquetas do Yandex e, nos especialistas (trace.moe, SauceNAO, IQDB), o título
//!   do que bateu com semelhança alta.
//! - **Quem é:** o Odin lê as páginas achadas (até `PAGINAS`, em paralelo) e junta perfis
//!   (OnlyFans, Instagram, X, TikTok…) e nomes de modelo/artista que aparecem nelas. Um nome só
//!   entra se aparecer em mais de um site ou numa página que cita poucos nomes. Sem nada, diz que
//!   ninguém identificou e aponta os pedidos de identificação achados.
//!
//! Tudo por regras, sem IA, e nada da imagem sai daqui: só as páginas públicas são abertas.
use super::odin::{self as o, Leitura};
use super::odin_reversa::{Item, Resultado};
use futures_util::StreamExt;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Páginas lidas para achar nomes.
pub const PAGINAS: usize = 10;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Original { pub imagem: String, pub largura: u32, pub altura: u32, pub pagina: Option<String>, pub titulo: Option<String>, pub site: String }

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Nome {
    pub nome: String,
    /// "perfil" (OnlyFans, Instagram…), "nome" (página de modelo/artista num site) ou
    /// "reconhecido" (o próprio site de busca disse quem é).
    pub tipo: String,
    /// Onde: a rede do perfil ("OnlyFans") ou o site que a cita.
    pub rede: String,
    pub url: String,
    /// Sites em que apareceu.
    pub sites: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Pedido { pub titulo: String, pub url: String }

#[derive(Clone, Debug, Default, Serialize)]
pub struct Resumo {
    pub original: Option<Original>,
    pub o_que_e: Vec<String>,
    pub nomes: Vec<Nome>,
    /// Alguém já perguntou quem é (fóruns de identificação), sem o Odin achar a resposta.
    pub pedidos: Vec<Pedido>,
    pub paginas_lidas: usize,
    pub ms: u64,
}

/// O que dá para saber sem abrir página nenhuma.
pub fn basico(resultados: &[Resultado]) -> Resumo {
    let mut r = Resumo { original: original(resultados), ..Default::default() };
    for res in resultados {
        for e in &res.etiquetas { if !r.o_que_e.iter().any(|x| x.eq_ignore_ascii_case(e)) { r.o_que_e.push(e.clone()); } }
        // Especialistas: o que bateu com semelhança alta diz o que é (anime, arte, personagem).
        if matches!(res.site.as_str(), "tracemoe" | "saucenao" | "iqdb") {
            for i in res.itens.iter().filter(|i| i.semelhanca.is_some_and(|s| s >= 85.0)).take(2) {
                let t = if res.site == "iqdb" { i.detalhe.split(" · ").find(|d| !d.contains('×')).unwrap_or(&i.titulo).to_string() } else { i.titulo.clone() };
                if !t.is_empty() && !r.o_que_e.contains(&t) { r.o_que_e.push(t); }
            }
        }
    }
    r.o_que_e.truncate(8);
    r.pedidos = resultados.iter().flat_map(|x| &x.itens).filter(|i| pedido_de_identificacao(&i.titulo, &i.url))
        .map(|i| Pedido { titulo: i.titulo.clone(), url: i.url.clone() }).take(4).collect();
    r
}

/// A maior cópia: outros tamanhos e a imagem de cada página; a página é a que tem essa cópia
/// (ou, sem isso, uma do mesmo site).
pub fn original(resultados: &[Resultado]) -> Option<Original> {
    let itens: Vec<&Item> = resultados.iter().flat_map(|r| &r.itens).collect();
    let mut copias: Vec<(String, u32, u32)> = resultados.iter().flat_map(|r| &r.tamanhos).map(|t| (t.url.clone(), t.largura, t.altura)).collect();
    copias.extend(itens.iter().filter_map(|i| Some((i.imagem.clone()?, i.largura?, i.altura?))));
    let (imagem, largura, altura) = copias.into_iter().max_by_key(|(_, w, h)| *w as u64 * *h as u64)?;
    let site_da_imagem = raiz_de(&imagem);
    // Entre as páginas com a mesma cópia, a sem prefixo de idioma (xgroovy.com, não jp.xgroovy.com).
    let idioma = |i: &&&Item| { let h = o::dominio(&i.url); let p = h.trim_start_matches("www.").split('.').next().unwrap_or_default().to_string(); p.len() == 2 && h.matches('.').count() >= 2 };
    let mesma: Vec<&&Item> = itens.iter().filter(|i| i.imagem.as_deref() == Some(imagem.as_str())).collect();
    let pagina = mesma.iter().find(|i| !idioma(i)).or(mesma.first()).map(|i| **i)
        .or_else(|| itens.iter().find(|i| raiz_de(&i.url) == site_da_imagem).copied());
    Some(Original { site: pagina.map(|p| o::dominio(&p.url)).unwrap_or(site_da_imagem), pagina: pagina.map(|p| p.url.clone()), titulo: pagina.map(|p| p.titulo.clone()), imagem, largura, altura })
}

fn raiz_de(url: &str) -> String { raiz(&o::dominio(url)) }

/// "photos.xgroovy.com" → "xgroovy.com"; "jp.xgroovy.com" → "xgroovy.com".
fn raiz(host: &str) -> String {
    let partes: Vec<&str> = host.trim_start_matches("www.").split('.').collect();
    let curto = partes.len() >= 3 && partes[partes.len() - 2].len() <= 3 && partes[partes.len() - 1].len() == 2; // .com.br, .co.uk
    let n = if curto { 3 } else { 2 };
    partes[partes.len().saturating_sub(n)..].join(".")
}

const PEDIDOS: [&str; 12] = ["who is", "who's this", "who knows", "whos this", "name?", "quem é", "quem e ela", "sauce", "identify", "identificar", "need her name", "what is her name"];
const FORUNS: [&str; 6] = ["namethatporn.com", "/r/tipofmypenis", "/r/namethatporn", "/r/pornid", "/r/tipofmytongue", "/r/whoisthis"];

/// Pergunta de "quem é" (fórum de identificação ou título que pergunta).
pub fn pedido_de_identificacao(titulo: &str, url: &str) -> bool {
    let (t, u) = (titulo.to_lowercase(), url.to_lowercase());
    FORUNS.iter().any(|f| u.contains(f)) || PEDIDOS.iter().any(|p| t.contains(p))
}

/// Redes de perfil: host, nome para a tela e como o nome aparece no caminho.
const REDES: [(&str, &str); 14] = [
    ("onlyfans.com", "OnlyFans"), ("fansly.com", "Fansly"), ("instagram.com", "Instagram"), ("x.com", "X"), ("twitter.com", "X"),
    ("tiktok.com", "TikTok"), ("reddit.com", "Reddit"), ("patreon.com", "Patreon"), ("pixiv.net", "pixiv"), ("deviantart.com", "DeviantArt"),
    ("artstation.com", "ArtStation"), ("youtube.com", "YouTube"), ("twitch.tv", "Twitch"), ("linktr.ee", "Linktree"),
];
/// Caminhos que não são perfil.
const RESERVADOS: [&str; 40] = ["share", "intent", "home", "explore", "p", "reel", "reels", "stories", "hashtag", "search", "login", "signup", "about",
    "privacy", "terms", "i", "status", "watch", "channel", "c", "r", "settings", "help", "legal", "tos", "dmca", "accounts", "direct", "tags", "tag",
    "discover", "en", "artworks", "users", "user", "u", "embed", "oauth", "notifications", "messages"];

/// Perfil numa rede, pelo endereço: (rede, nome, endereço limpo).
pub fn perfil(url: &str) -> Option<(&'static str, String, String)> {
    let u = reqwest::Url::parse(url).ok()?;
    let host = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("mobile.");
    let (dominio, rede) = REDES.iter().find(|(d, _)| host == *d)?;
    let partes: Vec<&str> = u.path_segments()?.filter(|p| !p.is_empty()).collect();
    let nome = match *dominio {
        "reddit.com" => match partes.as_slice() { ["u" | "user", n, ..] => n.to_string(), _ => return None },
        "pixiv.net" => match partes.as_slice() { [.., "users", n] => n.to_string(), _ => return None },
        "tiktok.com" | "youtube.com" => partes.first().and_then(|p| p.strip_prefix('@'))?.to_string(),
        _ => partes.first()?.trim_start_matches('@').to_string(),
    };
    let baixo = nome.to_lowercase();
    if nome.len() < 2 || nome.len() > 40 || RESERVADOS.contains(&baixo.as_str()) || [".php", ".html", ".htm", ".jpg", ".png"].iter().any(|e| baixo.ends_with(e)) { return None; }
    if !nome.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-')) { return None; }
    let limpo = match *dominio {
        "reddit.com" => format!("https://www.reddit.com/user/{nome}"),
        "tiktok.com" | "youtube.com" => format!("https://www.{dominio}/@{nome}"),
        "pixiv.net" => format!("https://www.pixiv.net/users/{nome}"),
        _ => format!("https://{dominio}/{nome}"),
    };
    Some((rede, nome, limpo))
}

/// Página de modelo/artista num site ("/pornstars/fulana-de-tal/", "/models/x", "/artist/y").
pub fn nome_de_modelo(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let partes: Vec<&str> = u.path_segments()?.filter(|p| !p.is_empty()).collect();
    let i = partes.iter().position(|p| matches!(p.to_lowercase().as_str(), "pornstar" | "pornstars" | "model" | "models" | "performer" | "performers"
        | "actress" | "actresses" | "artist" | "artists" | "creator" | "creators" | "star" | "stars" | "girl" | "girls" | "celebrity" | "celebrities"))?;
    let slug = *partes.get(i + 1)?;
    if partes.len() > i + 3 || slug.len() < 3 || slug.chars().all(|c| c.is_ascii_digit()) { return None; }
    let palavras: Vec<String> = slug.split(['-', '_', '+']).filter(|p| !p.is_empty() && !p.chars().all(|c| c.is_ascii_digit()))
        .map(|p| { let mut c = p.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()).unwrap_or_default() }).collect();
    if palavras.is_empty() || palavras.len() > 5 || ["Page", "Top", "Popular", "New", "All", "Best", "Search", "List"].contains(&palavras[0].as_str()) { return None; }
    Some(palavras.join(" "))
}

/// O que uma página cita: perfis e nomes de modelo (os do próprio site, como a conta dele no X,
/// ficam de fora).
pub fn citados(pagina: &o::Pagina) -> Vec<Nome> {
    let site = o::dominio(&pagina.url);
    let marca = raiz(&site).split('.').next().unwrap_or_default().to_lowercase();
    let mut perfis: Vec<Nome> = Vec::new();
    let mut modelos: Vec<Nome> = Vec::new();
    let mut enderecos: Vec<String> = pagina.links.iter().map(|(u, _)| u.clone()).collect();
    // Perfis escritos no texto ("onlyfans.com/fulana").
    let texto = format!("{} {} {}", pagina.titulo, pagina.descricao, pagina.blocos.join(" "));
    for p in texto.split_whitespace() {
        let p = p.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '@');
        if REDES.iter().any(|(d, _)| p.to_lowercase().contains(&format!("{d}/"))) { enderecos.push(format!("https://{}", p.trim_start_matches("https://").trim_start_matches("http://"))); }
    }
    for u in enderecos {
        if let Some((rede, nome, url)) = perfil(&u) {
            let baixo = nome.to_lowercase();
            if baixo.contains(&marca) || marca.contains(&baixo) { continue; }
            if !perfis.iter().any(|n| n.url.eq_ignore_ascii_case(&url)) { perfis.push(Nome { nome, tipo: "perfil".into(), rede: rede.into(), url, sites: vec![site.clone()] }); }
        } else if o::dominio(&u).ends_with(&raiz(&site)) {
            if let Some(nome) = nome_de_modelo(&u) {
                if !modelos.iter().any(|n| n.nome == nome) { modelos.push(Nome { nome, tipo: "nome".into(), rede: site.clone(), url: u, sites: vec![site.clone()] }); }
            }
        }
    }
    // Lista de modelos populares (menu, barra lateral) não diz quem está na foto.
    if modelos.len() > 6 { modelos.clear(); }
    if perfis.len() > 8 { perfis.clear(); }
    perfis.extend(modelos);
    perfis
}

/// Junta o que cada página citou: o mesmo nome em mais sites sobe; um nome de um site só entra se
/// a página dele citou poucos nomes (página específica, não lista).
pub fn juntar(por_pagina: Vec<Vec<Nome>>) -> Vec<Nome> {
    let mut todos: Vec<Nome> = Vec::new();
    let mut especificos: HashSet<String> = HashSet::new();
    for citados in por_pagina {
        let poucos = citados.len() <= 3;
        for n in citados {
            let k = chave(&n.nome);
            if poucos { especificos.insert(k.clone()); }
            match todos.iter_mut().find(|x| chave(&x.nome) == k) {
                Some(x) => { for s in n.sites { if !x.sites.contains(&s) { x.sites.push(s); } } if x.tipo == "nome" && n.tipo == "perfil" { x.tipo = n.tipo; x.rede = n.rede; x.url = n.url; } }
                None => todos.push(n),
            }
        }
    }
    todos.retain(|n| n.sites.len() >= 2 || especificos.contains(&chave(&n.nome)));
    todos.sort_by(|a, b| b.sites.len().cmp(&a.sites.len()).then((a.tipo != "perfil").cmp(&(b.tipo != "perfil"))));
    todos.truncate(6);
    todos
}

/// Quem o próprio site de busca reconheceu (Bing) vem primeiro, sem repetir o nome.
pub fn com_reconhecidos(mut nomes: Vec<Nome>, resultados: &[Resultado]) -> Vec<Nome> {
    for res in resultados.iter().rev() {
        let (Some(nome), Some(url)) = (&res.reconhecido, &res.abrir) else { continue };
        nomes.retain(|n| chave(&n.nome) != chave(nome));
        nomes.insert(0, Nome { nome: nome.clone(), tipo: "reconhecido".into(), rede: res.nome.clone(), url: url.clone(), sites: vec![res.nome.clone()] });
    }
    nomes
}

/// Mesmo nome com outra grafia ("fulana_x", "Fulana X", "fulanax").
fn chave(nome: &str) -> String { nome.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() }

/// Páginas a ler: os pedidos de identificação primeiro (a resposta costuma estar neles), depois
/// a ordem dos sites, um endereço por site.
pub fn paginas_para_ler(resultados: &[Resultado]) -> Vec<String> {
    let itens: Vec<&Item> = resultados.iter().filter(|r| !matches!(r.site.as_str(), "tracemoe")).flat_map(|r| &r.itens).collect();
    let mut ordem: Vec<&Item> = itens.iter().copied().filter(|i| pedido_de_identificacao(&i.titulo, &i.url)).collect();
    ordem.extend(itens.iter().copied().filter(|i| !pedido_de_identificacao(&i.titulo, &i.url)));
    let mut por_site: HashMap<String, usize> = HashMap::new();
    let mut lista = Vec::new();
    for i in ordem {
        let n = por_site.entry(raiz_de(&i.url)).or_default();
        if *n >= 1 { continue; }
        *n += 1;
        lista.push(i.url.clone());
        if lista.len() >= PAGINAS { break; }
    }
    lista
}

/// Lê as páginas e monta o resumo. Página que não abre (bloqueio, só JavaScript) fica de fora.
pub async fn montar(client: &reqwest::Client, resultados: &[Resultado], token: &tokio_util::sync::CancellationToken) -> Resumo {
    let inicio = std::time::Instant::now();
    let mut r = basico(resultados);
    let enderecos = paginas_para_ler(resultados);
    let lidas: Vec<o::Pagina> = futures_util::stream::iter(enderecos).map(|u| async move {
        tokio::select! { _ = token.cancelled() => None, l = tokio::time::timeout(Duration::from_secs(12), o::ler(client, &u)) => match l { Ok(Leitura::Lida(p)) => Some(p), _ => None } }
    }).buffer_unordered(PAGINAS).filter_map(|p| async move { p }).collect().await;
    r.paginas_lidas = lidas.len();
    r.nomes = com_reconhecidos(juntar(lidas.iter().map(citados).collect()), resultados);
    r.ms = inicio.elapsed().as_millis() as u64;
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::odin_reversa::Tamanho;

    fn item(titulo: &str, url: &str) -> Item { Item { titulo: titulo.into(), url: url.into(), ..Default::default() } }

    #[test]
    fn nome_reconhecido_pelo_bing_vem_primeiro() {
        let citado = Nome { nome: "barack obama".into(), tipo: "nome".into(), rede: "x".into(), url: "https://x.com".into(), sites: vec!["x.com".into()] };
        let bing = Resultado { site: "bing".into(), nome: "Bing Visual Search".into(), reconhecido: Some("Barack Obama".into()), abrir: Some("https://www.bing.com/search?q=Barack+Obama".into()), ..Default::default() };
        let nomes = com_reconhecidos(vec![citado], &[bing]);
        assert_eq!(nomes.len(), 1, "o mesmo nome não repete");
        assert_eq!((nomes[0].nome.as_str(), nomes[0].tipo.as_str()), ("Barack Obama", "reconhecido"));
    }

    #[test]
    fn original_e_a_maior_copia_com_a_pagina_dela() {
        let mut a = item("Álbum", "https://jp.xgroovy.com/photos/1/a/");
        (a.imagem, a.largura, a.altura) = (Some("https://photos.xgroovy.com/sources/1.jpg".into()), Some(2316), Some(3088));
        let b = item("Outro", "https://imgbox.com/x");
        let mut c = a.clone();
        c.url = "https://xgroovy.com/photos/1/a/".into();
        let r = Resultado { site: "yandex".into(), itens: vec![b.clone(), a.clone(), c], tamanhos: vec![], ..Default::default() };
        assert_eq!(original(&[r]).unwrap().pagina.as_deref(), Some("https://xgroovy.com/photos/1/a/"));
        let r = Resultado { site: "yandex".into(), itens: vec![b, a], tamanhos: vec![Tamanho { url: "https://images2.imgbox.com/x_o.jpg".into(), largura: 2000, altura: 2666 }], ..Default::default() };
        let o = original(&[r]).unwrap();
        assert_eq!((o.largura, o.altura), (2316, 3088));
        assert_eq!(o.pagina.as_deref(), Some("https://jp.xgroovy.com/photos/1/a/"));
        assert_eq!(o.site, "jp.xgroovy.com");
        // Só nos outros tamanhos: a página é a do mesmo site.
        let r = Resultado { site: "yandex".into(), itens: vec![item("Imgbox", "https://imgbox.com/x")], tamanhos: vec![Tamanho { url: "https://images2.imgbox.com/x_o.jpg".into(), largura: 2000, altura: 2666 }], ..Default::default() };
        assert_eq!(original(&[r]).unwrap().pagina.as_deref(), Some("https://imgbox.com/x"));
        assert_eq!(raiz("photos.xgroovy.com"), "xgroovy.com");
        assert_eq!(raiz("www.globo.com.br"), "globo.com.br");
    }

    #[test]
    fn perfis_pelo_endereco() {
        assert_eq!(perfil("https://onlyfans.com/fulana_x?ref=1").map(|p| (p.0, p.1)), Some(("OnlyFans", "fulana_x".into())));
        assert_eq!(perfil("https://www.instagram.com/fulana/").map(|p| p.2), Some("https://instagram.com/fulana".into()));
        assert_eq!(perfil("https://www.tiktok.com/@fulana/video/1").map(|p| p.1), Some("fulana".into()));
        assert_eq!(perfil("https://www.reddit.com/user/fulana/").map(|p| p.1), Some("fulana".into()));
        assert_eq!(perfil("https://twitter.com/intent/tweet?url=x"), None);
        assert_eq!(perfil("https://www.instagram.com/p/abc/"), None);
        assert_eq!(perfil("https://www.reddit.com/r/pics/"), None);
        assert_eq!(perfil("https://exemplo.com/fulana"), None);
    }

    #[test]
    fn nomes_de_modelo_pelo_caminho() {
        assert_eq!(nome_de_modelo("https://xgroovy.com/pornstars/jane-doe/").as_deref(), Some("Jane Doe"));
        assert_eq!(nome_de_modelo("https://site.com/models/ana_paula"), Some("Ana Paula".into()));
        assert_eq!(nome_de_modelo("https://xgroovy.com/pornstars/"), None);
        assert_eq!(nome_de_modelo("https://site.com/models/popular/"), None);
        assert_eq!(nome_de_modelo("https://site.com/photos/123/jane-doe/"), None);
    }

    fn pagina(url: &str, links: &[&str]) -> o::Pagina {
        o::Pagina { url: url.into(), links: links.iter().map(|l| (l.to_string(), String::new())).collect(), ..Default::default() }
    }

    #[test]
    fn citados_sem_a_conta_do_site_nem_listas() {
        let p = pagina("https://xgroovy.com/photos/1/", &["https://twitter.com/xgroovy", "https://onlyfans.com/fulana", "https://xgroovy.com/pornstars/jane-doe/"]);
        let c = citados(&p);
        assert_eq!(c.iter().map(|n| n.nome.as_str()).collect::<Vec<_>>(), ["fulana", "Jane Doe"]);
        let lista: Vec<String> = (0..10).map(|i| format!("https://xgroovy.com/pornstars/modelo-{}/", ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"][i])).collect();
        let p = pagina("https://xgroovy.com/photos/1/", &lista.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(citados(&p).is_empty());
        // Perfil escrito no texto.
        let mut p = pagina("https://forum.com/t/1", &[]);
        p.blocos = vec!["ela é a onlyfans.com/beltrana, confere".into()];
        assert_eq!(citados(&p).first().map(|n| n.nome.as_str()), Some("beltrana"));
    }

    #[test]
    fn juntar_sobe_o_que_aparece_em_mais_sites() {
        let n = |nome: &str, site: &str| Nome { nome: nome.into(), tipo: "perfil".into(), rede: "OnlyFans".into(), url: format!("https://onlyfans.com/{nome}"), sites: vec![site.into()] };
        // Páginas que citam muitos nomes: só fica o que se repete entre sites (fulana); a página
        // específica (só beltrana) entra mesmo com um site.
        let muitos = |site: &str, p: &str| vec![n(&format!("{p}1"), site), n(&format!("{p}2"), site), n(&format!("{p}3"), site), n("Fulana", site)];
        let juntos = juntar(vec![muitos("a.com", "x"), muitos("b.com", "y"), vec![n("beltrana", "c.com")]]);
        assert_eq!(juntos.iter().map(|n| n.nome.as_str()).collect::<Vec<_>>(), ["Fulana", "beltrana"]);
        assert_eq!(juntos[0].sites, ["a.com", "b.com"]);
    }

    #[test]
    fn pedidos_de_identificacao() {
        assert!(pedido_de_identificacao("Who knows this insane PAWG? (1 reply)", "https://namethatporn.com/post/1"));
        assert!(pedido_de_identificacao("quem é ela?", "https://x.com/a"));
        assert!(!pedido_de_identificacao("Do you wanna taste", "https://xgroovy.com/photos/1"));
        let r = Resultado { site: "yandex".into(), itens: vec![item("A", "https://a.com/1"), item("B", "https://a.com/2"), item("Who is she?", "https://namethatporn.com/post/9"), item("C", "https://c.com/1")], ..Default::default() };
        assert_eq!(paginas_para_ler(&[r]), ["https://namethatporn.com/post/9", "https://a.com/1", "https://c.com/1"]);
    }
}

#[cfg(test)]
mod real {
    use super::*;
    use crate::core::odin_reversa::{yandex_extras, yandex_itens};

    /// Resumo real a partir de uma página do Yandex já salva (`AYLA_YANDEX_HTML`): não envia
    /// imagem nenhuma, só lê as páginas públicas achadas.
    #[tokio::test]
    #[ignore = "lê páginas da internet"]
    async fn resumo_de_uma_pagina_salva() {
        let html = std::fs::read_to_string(std::env::var("AYLA_YANDEX_HTML").unwrap()).unwrap();
        let (etiquetas, tamanhos) = yandex_extras(&html);
        let mut itens = yandex_itens(&html);
        for i in &mut itens { i.url = o::sem_rastreio(&i.url); }
        let r = Resultado { site: "yandex".into(), estado: "ok".into(), itens, etiquetas, tamanhos, ..Default::default() };
        let resumo = montar(&o::cliente().unwrap(), &[r], &tokio_util::sync::CancellationToken::new()).await;
        println!("RESUMO {}", serde_json::to_string_pretty(&resumo).unwrap());
    }
}
