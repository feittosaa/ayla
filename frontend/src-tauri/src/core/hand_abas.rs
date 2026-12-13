//! Abas abertas no Zen e vídeos delas ("baixa os vídeos abertos no site X em todas as abas").
//! A lista vem do arquivo de sessão que o próprio navegador grava no perfil (só leitura, neste
//! computador); nada sai daqui até a pessoa aprovar o download no cartão.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aba {
    pub url: String,
    pub titulo: String,
}

/// Descompacta um bloco LZ4 (o formato `mozLz4` dos arquivos de sessão do Firefox e do Zen).
pub fn lz4_bloco(src: &[u8], tamanho: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(tamanho);
    let mut i = 0;
    let comprimento = |i: &mut usize, mut n: usize| -> Option<usize> {
        if n == 15 { loop { let b = *src.get(*i)? as usize; *i += 1; n += b; if b != 255 { break; } } }
        Some(n)
    };
    while i < src.len() {
        let token = src[i]; i += 1;
        let literais = comprimento(&mut i, (token >> 4) as usize)?;
        out.extend_from_slice(src.get(i..i + literais)?); i += literais;
        if i >= src.len() { break; }
        let deslocamento = *src.get(i)? as usize | (*src.get(i + 1)? as usize) << 8; i += 2;
        if deslocamento == 0 || deslocamento > out.len() { return None; }
        let copia = comprimento(&mut i, (token & 15) as usize)? + 4;
        for _ in 0..copia { out.push(out[out.len() - deslocamento]); }
        if out.len() > tamanho.max(1) * 4 + 1024 { return None; }
    }
    Some(out)
}

/// Abas da sessão gravada (uma por aba, na entrada em que ela está agora). Só http(s).
pub fn abas_da_sessao(bytes: &[u8]) -> Option<Vec<Aba>> {
    if bytes.len() < 12 || &bytes[..8] != b"mozLz40\0" { return None; }
    let tamanho = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    if tamanho > 256 * 1024 * 1024 { return None; }
    let json: Value = serde_json::from_slice(&lz4_bloco(&bytes[12..], tamanho)?).ok()?;
    let mut abas = Vec::new();
    for janela in json["windows"].as_array()? {
        for aba in janela["tabs"].as_array().into_iter().flatten() {
            let entradas = aba["entries"].as_array()?;
            let atual = (aba["index"].as_u64().unwrap_or(1) as usize).clamp(1, entradas.len().max(1)) - 1;
            let Some(entrada) = entradas.get(atual) else { continue };
            let url = entrada["url"].as_str().unwrap_or_default();
            if url.starts_with("http://") || url.starts_with("https://") {
                abas.push(Aba { url: url.to_string(), titulo: entrada["title"].as_str().unwrap_or_default().to_string() });
            }
        }
    }
    Some(abas)
}

/// Onde o Zen guarda o perfil: instalação comum e Flatpak.
fn pastas_do_zen(home: &Path) -> Vec<PathBuf> {
    [".zen", ".var/app/app.zen_browser.zen/.zen", ".var/app/io.github.zen_browser.zen/.zen", ".config/zen"].iter().map(|p| home.join(p)).collect()
}

/// Arquivo de sessão mais recente entre os perfis do Zen.
pub fn arquivo_de_sessao(home: &Path) -> Option<PathBuf> {
    let mut achados: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for base in pastas_do_zen(home) {
        for perfil in std::fs::read_dir(&base).into_iter().flatten().flatten() {
            let arquivo = perfil.path().join("sessionstore-backups").join("recovery.jsonlz4");
            if let Some(modificado) = std::fs::metadata(&arquivo).ok().and_then(|m| m.modified().ok()) { achados.push((modificado, arquivo)); }
        }
    }
    achados.into_iter().max_by_key(|(m, _)| *m).map(|(_, p)| p)
}

/// Abas abertas no Zen agora (a última sessão gravada pelo navegador, sem repetir endereços).
pub fn abas_do_zen(home: &Path) -> Result<Vec<Aba>, String> {
    let arquivo = arquivo_de_sessao(home).ok_or("Não achei o perfil do Zen neste computador")?;
    let bytes = std::fs::read(&arquivo).map_err(|_| "Não consegui ler a sessão do Zen")?;
    let mut abas = abas_da_sessao(&bytes).ok_or("Não consegui entender a sessão do Zen")?;
    let mut vistos = std::collections::HashSet::new();
    abas.retain(|a| vistos.insert(a.url.clone()));
    Ok(abas)
}

/// Endereço do site (sem `www.`), em minúsculas.
pub fn host(url: &str) -> String {
    let resto = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = resto.split(['/', '?', '#']).next().unwrap_or_default().rsplit('@').next().unwrap_or_default();
    host.split(':').next().unwrap_or_default().trim_start_matches("www.").to_lowercase()
}

/// As abas do site pedido ("desktophut", "desktophut.com"): o nome precisa estar no endereço.
pub fn do_site(abas: Vec<Aba>, site: &str) -> Vec<Aba> {
    let site = site.trim().to_lowercase();
    if site.is_empty() { return Vec::new(); }
    abas.into_iter().filter(|a| host(&a.url).contains(&site)).collect()
}

/// Sem site no pedido ("baixa todos os wallpapers abertos no meu zen"): as abas de wallpaper,
/// pelo endereço ou pelo título da página.
pub fn de_wallpaper(abas: Vec<Aba>) -> Vec<Aba> {
    abas.into_iter().filter(|a| endereco_publico(&a.url) && {
        let texto = format!("{} {}", a.url, a.titulo).to_lowercase();
        texto.contains("wallpaper") || texto.contains("papel de parede") || host(&a.url).contains("wall")
    }).collect()
}

/// Resposta de proteção contra robôs (Sucuri, Cloudflare e afins): a página só abre depois de um
/// teste em JavaScript que o navegador faz. Não é erro do endereço.
pub fn teste_de_navegador(codigo: u16, corpo: &str) -> bool {
    let c = corpo.to_lowercase();
    matches!(codigo, 202 | 307 | 403 | 429 | 503)
        && ["sucuri_cloudproxy", "cf-chl", "challenge-platform", "just a moment", "you are being redirected", "javascript is required", "ddos-guard"].iter().any(|m| c.contains(m))
}

/// Dos arquivos baixados, os que vieram dessas abas: o nome traz o site (sem `www.` e sem o fim
/// `.com`) ou a maior parte das palavras do título do wallpaper ("Anime Goth Girl" em
/// `mylivewallpapers-com-Anime-Goth-Girl-4K.mp4`).
pub fn baixados_das_abas(abas: &[Aba], arquivos: &[PathBuf]) -> Vec<PathBuf> {
    let palavras = |t: &str| -> Vec<String> { super::hand::fold(t).split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3).map(str::to_string).collect() };
    let sites: Vec<String> = abas.iter().map(|a| host(&a.url)).filter_map(|h| h.split('.').next().map(str::to_string)).filter(|s| s.len() >= 4).collect();
    let genericas = ["live", "wallpaper", "wallpapers", "anime", "the", "and", "com", "4k", "hd"];
    arquivos.iter().filter(|arquivo| {
        let nome = arquivo.file_name().map(|n| super::hand::fold(&n.to_string_lossy())).unwrap_or_default();
        let do_nome = palavras(&nome);
        sites.iter().any(|s| nome.contains(s.as_str())) || abas.iter().any(|a| {
            let titulo: Vec<String> = palavras(a.titulo.split(" – ").next().unwrap_or_default()).into_iter().filter(|w| !genericas.contains(&w.as_str())).collect();
            !titulo.is_empty() && titulo.iter().filter(|w| do_nome.contains(w)).count() * 3 >= titulo.len() * 2
        })
    }).cloned().collect()
}

/// IP da internet pública: nem este computador, nem a rede local (nem CGNAT, link-local ou reservados).
pub fn ip_publico(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast()
                || ip.is_documentation() || ip.is_multicast() || a == 0 || a >= 240 || (a == 100 && (b & 0xc0) == 64))
        }
        std::net::IpAddr::V6(ip) => {
            let s = ip.segments();
            let v4 = |hi: u16, lo: u16| std::net::Ipv4Addr::from(((hi as u32) << 16) | lo as u32);
            if let Some(v4) = ip.to_ipv4_mapped() { return ip_publico(v4.into()); }
            // Endereços que levam a um IPv4: compatível (::a.b.c.d), NAT64 (64:ff9b::/96) e 6to4 (2002::/16).
            if s[..6] == [0; 6] && !ip.is_loopback() && !ip.is_unspecified() { return ip_publico(v4(s[6], s[7]).into()); }
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] { return ip_publico(v4(s[6], s[7]).into()); }
            if s[0] == 0x2002 { return ip_publico(v4(s[1], s[2]).into()); }
            let first = s[0];
            !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
                // Site-local (obsoleto, ainda roteado em redes antigas) e Teredo (túnel para IPv4).
                || (first & 0xffc0) == 0xfec0 || (first == 0x2001 && s[1] == 0))
        }
    }
}

/// Só endereços públicos: o download nunca mira o próprio computador nem a rede local. O host é
/// lido como o cliente HTTP o lê (WHATWG): `127.1` e `0x7f.1` também são 127.0.0.1. Um nome que
/// resolve para um IP local é barrado na conexão, por `SoPublico`.
pub fn endereco_publico(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") { return false; }
    let Some(h) = parsed.host_str() else { return false };
    // IPv6 literal fica de fora (como antes): página pública usa nome.
    if h.starts_with('[') { return false; }
    if let Ok(ip) = h.parse::<std::net::Ipv4Addr>() { return ip_publico(ip.into()); }
    let h = h.trim_end_matches('.');
    !(h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal")) && h.contains('.')
}

/// Resolvedor de nomes que descarta IPs que não são públicos: um domínio que aponta para
/// 127.0.0.1 ou para a rede local não conecta (nem depois de um redirecionamento).
pub struct SoPublico;

impl reqwest::dns::Resolve for SoPublico {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.filter(|a| ip_publico(a.ip())).collect();
            if addrs.is_empty() { return Err("endereço fora da internet pública".into()); }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Endereços de vídeo que a página mostra (`<video>`, `<source>`, `og:video` e links .mp4/.webm/…),
/// completos, sem repetir.
pub fn videos_da_pagina(html: &str, pagina: &str) -> Vec<String> {
    let mut achados: Vec<String> = Vec::new();
    let extensoes = [".mp4", ".webm", ".mkv", ".mov", ".m4v"];
    let base = pagina.split(['?', '#']).next().unwrap_or(pagina);
    let origem = pagina.split_once("://").map(|(e, r)| format!("{e}://{}", r.split('/').next().unwrap_or_default())).unwrap_or_default();
    let completa = |bruto: &str| -> Option<String> {
        let bruto = bruto.replace("&amp;", "&").replace("\\/", "/");
        let bruto = bruto.trim();
        if bruto.starts_with("http://") || bruto.starts_with("https://") { Some(bruto.to_string()) }
        else if let Some(r) = bruto.strip_prefix("//") { Some(format!("https://{r}")) }
        else if bruto.starts_with('/') { Some(format!("{origem}{bruto}")) }
        else if bruto.is_empty() || bruto.contains(['<', '>', ' ', '"', '\'']) { None }
        else { Some(format!("{}/{bruto}", base.rsplit_once('/').map(|(a, _)| a).unwrap_or(base))) }
    };
    // Todo trecho que termina numa extensão de vídeo, voltando até um delimitador.
    let minusculo = html.to_ascii_lowercase(); // ASCII: mesmas posições em bytes que o original (to_lowercase muda o tamanho de İ, K, Ω…).
    for ext in extensoes {
        let mut de = 0;
        while let Some(p) = minusculo[de..].find(ext) {
            let fim = de + p + ext.len();
            de = fim;
            if minusculo[fim..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') { continue; }
            let inicio = html[..fim].rfind(['"', '\'', '(', ' ', '>', '=', '\n', '\t']).map(|i| i + 1).unwrap_or(0);
            // Mantém a consulta (`?token=…`), que alguns sites exigem.
            let cauda_fim = html[fim..].find(['"', '\'', ')', ' ', '<', '>', '\n', '\\']).map(|i| fim + i).unwrap_or(fim);
            let cauda = if html[fim..].starts_with('?') { &html[inicio..cauda_fim] } else { &html[inicio..fim] };
            if let Some(url) = completa(cauda) { if !achados.contains(&url) { achados.push(url); } }
        }
    }
    achados.retain(|u| endereco_publico(u));
    achados
}

/// Nome do arquivo: o final do endereço da página (o nome do wallpaper), com a extensão do vídeo.
pub fn nome_do_arquivo(pagina: &str, video: &str) -> String {
    let ext = [".mp4", ".webm", ".mkv", ".mov", ".m4v"].into_iter().find(|e| video.split(['?', '#']).next().unwrap_or_default().to_lowercase().ends_with(e)).unwrap_or(".mp4");
    let caminho = pagina.split(['?', '#']).next().unwrap_or_default().split_once("://").map(|(_, r)| r).unwrap_or_default().split_once('/').map(|(_, c)| c).unwrap_or_default();
    let slug = caminho.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let limpo: String = slug.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let limpo = limpo.trim_matches('-');
    format!("{}{ext}", if limpo.is_empty() { "video" } else { limpo })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compressor LZ4 mínimo (só literais) para testar o formato sem depender do navegador.
    fn so_literais(dados: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let n = dados.len();
        out.push(if n >= 15 { 0xF0 } else { (n as u8) << 4 });
        if n >= 15 { let mut r = n - 15; while r >= 255 { out.push(255); r -= 255; } out.push(r as u8); }
        out.extend_from_slice(dados);
        out
    }
    fn arquivo(json: &str) -> Vec<u8> {
        let mut b = b"mozLz40\0".to_vec();
        b.extend_from_slice(&(json.len() as u32).to_le_bytes());
        b.extend(so_literais(json.as_bytes()));
        b
    }

    #[test]
    fn lz4_com_repeticao() {
        // "abcabcabcabc": literais "abc" + cópia de 9 bytes com deslocamento 3.
        let bloco = [0x35, b'a', b'b', b'c', 3, 0];
        assert_eq!(lz4_bloco(&bloco, 12).unwrap(), b"abcabcabcabc");
        assert!(lz4_bloco(&[0x10, b'a', 9, 0], 4).is_none(), "deslocamento além do que existe");
        assert!(lz4_bloco(&[0xF0], 4).is_none(), "bloco truncado");
    }

    #[test]
    fn abas_da_sessao_pela_entrada_atual() {
        let json = r#"{"windows":[{"tabs":[
            {"index":2,"entries":[{"url":"https://a.com/velha","title":"A"},{"url":"https://www.desktophut.com/um","title":"Um"}]},
            {"index":1,"entries":[{"url":"about:newtab","title":""}]},
            {"index":1,"entries":[{"url":"https://desktophut.com/dois","title":"Dois"}]}]}]}"#;
        let abas = abas_da_sessao(&arquivo(json)).unwrap();
        assert_eq!(abas.iter().map(|a| a.url.as_str()).collect::<Vec<_>>(), ["https://www.desktophut.com/um", "https://desktophut.com/dois"]);
        assert!(abas_da_sessao(b"nao e sessao").is_none());
        assert_eq!(do_site(abas, "DesktopHut").len(), 2);
    }

    #[test]
    fn filtra_por_site_e_bloqueia_rede_local() {
        let abas = vec![Aba { url: "https://youtube.com/watch?v=1".into(), titulo: String::new() }, Aba { url: "https://www.desktophut.com/x".into(), titulo: String::new() }];
        assert_eq!(do_site(abas.clone(), "desktophut").len(), 1);
        assert!(do_site(abas, "").is_empty(), "sem site não lista nada");
        assert_eq!(host("https://user@www.Exemplo.com:8080/a?b"), "exemplo.com");
        assert!(endereco_publico("https://media.desktophut.com/a.mp4"));
        assert!(endereco_publico("http://8.8.8.8/a") && endereco_publico("https://exemplo.com.br:8443/x?y=1"));
        assert!(ip_publico("2001:4860:4860::8888".parse().unwrap()) && !ip_publico("::ffff:127.0.0.1".parse().unwrap()) && !ip_publico("fd00::1".parse().unwrap()));
        for local in ["64:ff9b::7f00:1", "64:ff9b::c0a8:101", "2002:7f00:1::1", "2002:c0a8:101::1", "fec0::1", "2001:0:4136:e378::1", "::7f00:1", "::c0a8:101"] {
            assert!(!ip_publico(local.parse().unwrap()), "{local}");
        }
        assert!(ip_publico("64:ff9b::808:808".parse().unwrap()) && ip_publico("2002:808:808::1".parse().unwrap()), "NAT64 e 6to4 de IP público");
        for ruim in ["http://localhost/a.mp4", "http://127.0.0.1/a", "http://192.168.0.2/a", "http://10.0.0.1/a", "http://169.254.169.254/x", "file:///etc/passwd", "https://intranet/a", "http://[::1]/a",
            // Formas que o cliente HTTP lê como 127.0.0.1 ou rede local.
            "http://127.1/a", "http://0x7f.1/a", "http://0177.0.0.1/a", "http://2130706433/a", "http://192.168.1/a", "http://user@127.0.0.1/a", "http://app.localhost/a", "http://localhost./a", "http://100.64.0.1/a", "ftp://exemplo.com/a"] {
            assert!(!endereco_publico(ruim), "{ruim}");
        }
    }

    #[test]
    fn baixados_que_vieram_das_abas() {
        let abas = vec![Aba { url: "https://mylivewallpapers.com/anime/nami-one-piece-live-wallpaper/".into(), titulo: "Nami One Piece Live Wallpaper".into() },
            Aba { url: "https://outro.site/x".into(), titulo: "Roronoa Zoro Black and White Live Wallpaper".into() }];
        let dl = |n: &str| PathBuf::from("/home/ana/Downloads").join(n);
        let arquivos = vec![dl("mylivewallpapers-com-Ai-Hoshino-4K.zip"), dl("mylivewallpapers.com-Portgas.mp4"), dl("roronoa-zoro-black-white.mp4"), dl("Ficha Jogador.pdf"), dl("anime-live-wallpaper.png")];
        assert_eq!(baixados_das_abas(&abas, &arquivos), vec![dl("mylivewallpapers-com-Ai-Hoshino-4K.zip"), dl("mylivewallpapers.com-Portgas.mp4"), dl("roronoa-zoro-black-white.mp4")]);
    }

    #[test]
    fn reconhece_a_protecao_contra_robos() {
        assert!(teste_de_navegador(307, "<html><title>You are being redirected...</title><script>var sucuri_cloudproxy_js=''</script>"));
        assert!(teste_de_navegador(503, "<title>Just a moment...</title>"));
        assert!(!teste_de_navegador(404, "Not found"));
        assert!(!teste_de_navegador(307, ""));
    }

    #[test]
    fn videos_da_pagina_acha_o_arquivo_completo() {
        let html = r#"<video controls><source src="https://media.desktophut.com/previews/x-player.mp4" type="video/mp4"></video>
            <a data-wallpaper-url="https://www.desktophut.com/files/123.mp4" data-t="x"></a> <img src="/a.png">
            <source src="/rel/clip.webm?t=1&amp;u=2"> <a href="http://127.0.0.1/ruim.mp4">"#;
        let v = videos_da_pagina(html, "https://www.desktophut.com/pagina");
        assert_eq!(v, ["https://media.desktophut.com/previews/x-player.mp4", "https://www.desktophut.com/files/123.mp4", "https://www.desktophut.com/rel/clip.webm?t=1&u=2"]);
        assert_eq!(nome_do_arquivo("https://www.desktophut.com/lucy-sunlit?x=1", "https://m.com/files/1.mp4"), "lucy-sunlit.mp4");
        assert_eq!(nome_do_arquivo("https://a.com/", "https://m.com/a.webm?x=1"), "video.webm");
    }

    #[tokio::test]
    async fn resolvedor_barra_nome_que_aponta_para_este_computador() {
        use reqwest::dns::Resolve;
        let erro = SoPublico.resolve("localhost".parse().unwrap()).await.err().map(|e| e.to_string());
        assert_eq!(erro.as_deref(), Some("endereço fora da internet pública"));
        // Cliente com o resolvedor: nem chega a conectar num servidor local.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let client = reqwest::Client::builder().no_proxy().dns_resolver(SoPublico).build().unwrap();
        assert!(client.get(format!("http://localhost:{port}/")).send().await.is_err());
    }
}
