//! Odin › busca reversa de imagens: a mesma imagem enviada a vários sites ao mesmo tempo, pelos
//! endereços de envio que o navegador usa. Só depois do cartão de confirmação (exceção à regra de
//! fotos da Iris, decisão do usuário de 06/12/2026). A imagem sai sempre recodificada em JPEG, sem
//! os metadados (local da foto, aparelho). Site que bloqueia ou que monta o resultado em
//! JavaScript devolve o endereço para abrir no navegador; nada é contornado.
use super::hand_abas::endereco_publico;
use super::odin::entidades;
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site { Yandex, Lens, Bing, SauceNao, Iqdb, TraceMoe }

impl Site {
    pub const TODOS: [Site; 6] = [Site::Yandex, Site::Lens, Site::Bing, Site::SauceNao, Site::Iqdb, Site::TraceMoe];
    pub fn id(self) -> &'static str {
        match self { Self::Yandex => "yandex", Self::Lens => "lens", Self::Bing => "bing", Self::SauceNao => "saucenao", Self::Iqdb => "iqdb", Self::TraceMoe => "tracemoe" }
    }
    pub fn nome(self) -> &'static str {
        match self { Self::Yandex => "Yandex Imagens", Self::Lens => "Google Lens", Self::Bing => "Bing Visual Search", Self::SauceNao => "SauceNAO", Self::Iqdb => "IQDB", Self::TraceMoe => "trace.moe" }
    }
    pub fn de(id: &str) -> Option<Self> { Self::TODOS.into_iter().find(|s| s.id() == id) }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Item { pub titulo: String, pub url: String, pub miniatura: Option<String>, pub semelhanca: Option<f64>, pub detalhe: String,
    /// A cópia da imagem nessa página e o tamanho dela (Yandex), quando o site informa.
    #[serde(skip_serializing_if = "Option::is_none")] pub imagem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub largura: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub altura: Option<u32> }

/// Outra cópia da mesma imagem, com o tamanho (Yandex › Outros tamanhos).
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Tamanho { pub url: String, pub largura: u32, pub altura: u32 }

/// Resposta de um site. `estado`: ok, vazio, abrir (resultado só no navegador), bloqueado ou erro.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Resultado { pub site: String, pub nome: String, pub estado: String, pub mensagem: String, pub abrir: Option<String>, pub itens: Vec<Item>, pub ms: u64,
    /// O que o site diz que a imagem mostra (etiquetas do Yandex).
    #[serde(skip_serializing_if = "Vec::is_empty")] pub etiquetas: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")] pub tamanhos: Vec<Tamanho>,
    /// Quem o site reconheceu na imagem (o Bing troca o resultado por uma busca com o nome).
    #[serde(skip_serializing_if = "Option::is_none")] pub reconhecido: Option<String>,
    /// O site pediu verificação na janela oculta: a pessoa pode resolvê-la numa janela da Ayla.
    #[serde(skip_serializing_if = "std::ops::Not::not")] pub verificar: bool }

/// Imagem pronta para enviar: JPEG sem metadados, no máximo 2000 px no lado maior (os sites
/// recusam arquivos grandes), e uma miniatura para o histórico.
pub struct Preparada { pub jpeg: Vec<u8>, pub largura: i32, pub altura: i32, pub miniatura: Vec<u8>,
    /// Cópia menor (1280 px) para quem recusa arquivos de 1 MB ou mais (Bing responde 400).
    pub medio: Vec<u8> }

pub fn preparar(caminho: &std::path::Path) -> Result<Preparada, String> {
    use gdk_pixbuf::Pixbuf;
    let imagem = Pixbuf::from_file(caminho).map_err(|_| "Não foi possível ler a imagem")?;
    let imagem = imagem.apply_embedded_orientation().unwrap_or(imagem);
    let (w, h) = (imagem.width(), imagem.height());
    let reduzir = |img: &Pixbuf, lado: i32| -> Result<Pixbuf, String> {
        let escala = (lado as f64 / w.max(h) as f64).min(1.0);
        let (nw, nh) = (((w as f64 * escala).round() as i32).max(1), ((h as f64 * escala).round() as i32).max(1));
        let img = if escala < 1.0 { img.scale_simple(nw, nh, gdk_pixbuf::InterpType::Hyper).ok_or("Sem memória para a imagem")? } else { img.clone() };
        // JPEG não tem transparência: o fundo vira branco.
        if !img.has_alpha() { return Ok(img); }
        let chapada = Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, img.width(), img.height()).ok_or("Sem memória para a imagem")?;
        chapada.fill(0xffffffff);
        img.composite(&chapada, 0, 0, img.width(), img.height(), 0.0, 0.0, 1.0, 1.0, gdk_pixbuf::InterpType::Nearest, 255);
        Ok(chapada)
    };
    let grande = reduzir(&imagem, 2000)?;
    let jpeg = grande.save_to_bufferv("jpeg", &[("quality", "90")]).map_err(|_| "Não foi possível converter a imagem")?;
    let miniatura = reduzir(&imagem, 320)?.save_to_bufferv("jpeg", &[("quality", "80")]).map_err(|_| "Não foi possível converter a imagem")?;
    let medio = reduzir(&imagem, 1280)?.save_to_bufferv("jpeg", &[("quality", "85")]).map_err(|_| "Não foi possível converter a imagem")?;
    Ok(Preparada { largura: grande.width(), altura: grande.height(), jpeg, miniatura, medio })
}

fn parte(jpeg: &[u8]) -> reqwest::multipart::Part {
    reqwest::multipart::Part::bytes(jpeg.to_vec()).file_name("imagem.jpg").mime_str("image/jpeg").expect("tipo fixo")
}

/// Envia a imagem a um site e lê o que der da resposta.
pub async fn buscar(client: &reqwest::Client, site: Site, img: &Preparada) -> Resultado {
    let inicio = Instant::now();
    let mut r = match site {
        Site::Yandex => yandex(client, &img.jpeg).await,
        Site::Lens => lens(),
        Site::Bing => bing(client, &img.medio).await,
        Site::SauceNao => saucenao(client, &img.jpeg).await,
        Site::Iqdb => iqdb(client, &img.jpeg).await,
        Site::TraceMoe => tracemoe(client, &img.jpeg).await,
    }.unwrap_or_else(|mensagem| Resultado { estado: "erro".into(), mensagem, ..Default::default() });
    r.site = site.id().into();
    r.nome = site.nome().into();
    r.ms = inicio.elapsed().as_millis() as u64;
    r.itens.retain(|i| endereco_publico(&i.url));
    // Miniaturas também só da internet pública (a página as carrega direto).
    for i in &mut r.itens { if i.miniatura.as_deref().is_some_and(|m| !endereco_publico(m)) { i.miniatura = None; } }
    for i in &mut r.itens { i.url = super::odin::sem_rastreio(&i.url); }
    // Sem resultados: Yandex, Lens e Bing ainda mostram o resultado no navegador; nos
    // especialistas (SauceNAO, IQDB, trace.moe), é porque não há nada parecido.
    if r.estado == "ok" && r.itens.is_empty() {
        if matches!(site, Site::Yandex | Site::Lens | Site::Bing) && r.abrir.is_some() { r.estado = "abrir".into(); } else { r.estado = "vazio".into(); r.abrir = None; }
    }
    r
}

/// Resultado do Lens ou do Bing lido na janela oculta: os links achados viram itens (só endereços
/// públicos, sem rastreio); bloqueado, a pessoa continua podendo abrir no navegador.
pub fn com_lidos(r: &mut Resultado, pacote: Result<super::leitor::Pacote, String>) {
    match pacote {
        Ok(p) if p.bloqueado => {
            let onde = reqwest::Url::parse(&p.endereco).ok().map(|u| format!(" ({}{})", u.host_str().unwrap_or_default(), u.path())).unwrap_or_default();
            r.mensagem = format!("{} pediu uma verificação{onde}. Resolva-a uma vez numa janela da Ayla e busque de novo, ou abra no navegador", r.nome);
            r.verificar = true;
        }
        Ok(p) => {
            r.itens = p.itens.into_iter().filter(|i| endereco_publico(&i.url)).map(|i| Item {
                titulo: i.titulo, url: super::odin::sem_rastreio(&i.url), miniatura: i.miniatura.filter(|m| endereco_publico(m)), ..Default::default()
            }).collect();
            if !r.itens.is_empty() { r.estado = "ok".into(); r.mensagem = String::new(); }
        }
        Err(_) => {}
    }
}

/// Corpo da resposta, até 8 MB (o resto é descartado sem ir para a memória).
async fn texto(resposta: reqwest::Response) -> Result<String, String> {
    let bytes = super::http_body::prefix(resposta, 8 << 20).await.map_err(falha)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn falha(e: reqwest::Error) -> String { if e.is_timeout() { "demorou demais".into() } else { "não respondeu".into() } }

fn bloqueado(codigo: u16, corpo: &str, url: &str) -> bool {
    codigo == 429 || codigo == 403 || url.contains("showcaptcha") || url.contains("/sorry/") || super::hand_abas::teste_de_navegador(codigo, corpo)
        || corpo.contains("g-recaptcha") || corpo.contains("SmartCaptcha")
}

async fn yandex(client: &reqwest::Client, jpeg: &[u8]) -> Result<Resultado, String> {
    // O Yandex às vezes recusa um envio e aceita o seguinte (413, resposta sem o resultado).
    match yandex_uma_vez(client, jpeg).await {
        Err(_) => { tokio::time::sleep(Duration::from_millis(1500)).await; yandex_uma_vez(client, jpeg).await }
        ok => ok,
    }
}

async fn yandex_uma_vez(client: &reqwest::Client, jpeg: &[u8]) -> Result<Resultado, String> {
    let pedido = r#"{"blocks":[{"block":"b-page_type_search-by-image__link"}]}"#;
    let envio = format!("https://yandex.com/images/search?rpt=imageview&format=json&request={}", super::odin::encode(pedido));
    let resposta = client.post(envio).multipart(reqwest::multipart::Form::new().part("upfile", parte(jpeg))).timeout(Duration::from_secs(25)).send().await.map_err(falha)?;
    let (codigo, url) = (resposta.status().as_u16(), resposta.url().to_string());
    let corpo = texto(resposta).await?;
    if bloqueado(codigo, &corpo, &url) { return Ok(Resultado { estado: "bloqueado".into(), mensagem: "O Yandex pediu um teste de navegador".into(), ..Default::default() }); }
    let json: Value = serde_json::from_str(&corpo).map_err(|_| format!("o Yandex respondeu de um jeito inesperado ({codigo})"))?;
    let abrir = yandex_endereco(&json["blocks"][0]["params"]).ok_or(format!("o Yandex não aceitou a imagem ({codigo})"))?;
    let sites = client.get(format!("{abrir}&cbir_page=sites")).timeout(Duration::from_secs(20)).send().await.map_err(falha)?;
    let (codigo, url) = (sites.status().as_u16(), sites.url().to_string());
    let html = texto(sites).await?;
    if bloqueado(codigo, &html, &url) { return Ok(Resultado { estado: "abrir".into(), mensagem: "O Yandex pediu um teste de navegador; o resultado abre no navegador".into(), abrir: Some(abrir), ..Default::default() }); }
    let (etiquetas, tamanhos) = yandex_extras(&html);
    Ok(Resultado { estado: "ok".into(), itens: yandex_itens(&html), abrir: Some(abrir), etiquetas, tamanhos, ..Default::default() })
}

/// Endereço da página de resultados: o formato antigo traz `url` pronto; o atual, `cbirId` e o
/// endereço da imagem guardada.
pub fn yandex_endereco(params: &Value) -> Option<String> {
    if let Some(u) = params["url"].as_str() { return Some(format!("https://yandex.com/images/search?{u}")); }
    let id = params["cbirId"].as_str()?;
    let original = params["originalImageUrl"].as_str().unwrap_or_default();
    Some(format!("https://yandex.com/images/search?cbir_id={}&rpt=imageview&url={}", super::odin::encode(id), super::odin::encode(original)))
}

/// Páginas com a imagem, nos dados (`data-state`) da página de resultados do Yandex.
pub fn yandex_itens(html: &str) -> Vec<Item> {
    let mut itens: Vec<Item> = Vec::new();
    for (i, _) in html.match_indices("data-state=\"") {
        let resto = &html[i + 12..];
        let Some(fim) = resto.find('"') else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&entidades(&resto[..fim])) else { continue };
        coletar(&v, &mut itens);
    }
    let mut vistos = std::collections::HashSet::new();
    itens.retain(|i| !super::hand_abas::host(&i.url).contains("yandex") && vistos.insert(super::odin::chave(&i.url)));
    itens.truncate(30);
    // Maior resolução primeiro (a provável original); as sem tamanho ficam na ordem do Yandex.
    itens.sort_by_key(|i| std::cmp::Reverse(i.largura.zip(i.altura).map(|(w, h)| w as u64 * h as u64).unwrap_or(0)));
    itens
}

/// Etiquetas ("o que é") e outros tamanhos da mesma imagem, no estado da página do Yandex.
pub fn yandex_extras(html: &str) -> (Vec<String>, Vec<Tamanho>) {
    for (i, _) in html.match_indices("data-state=\"") {
        let resto = &html[i + 12..];
        let Some(fim) = resto.find('"') else { continue };
        let trecho = &resto[..fim];
        if !trecho.contains("cbirTags") && !trecho.contains("cbirOtherSizes") { continue; }
        let Ok(v) = serde_json::from_str::<Value>(&entidades(trecho)) else { continue };
        let estado = &v["initialState"];
        let mut etiquetas: Vec<String> = Vec::new();
        for t in estado["cbirTags"]["tags"].as_array().into_iter().flatten() {
            if let Some(t) = t["text"].as_str().map(str::trim).filter(|t| !t.is_empty()) { if !etiquetas.iter().any(|e| e.eq_ignore_ascii_case(t)) { etiquetas.push(t.to_string()); } }
        }
        let mut tamanhos: Vec<Tamanho> = Vec::new();
        for grupo in estado["cbirOtherSizes"]["items"].as_object().into_iter().flat_map(|o| o.values()) {
            for t in grupo.as_array().into_iter().flatten() {
                let (Some(url), Some((w, h))) = (t["url"].as_str().filter(|u| u.starts_with("http")), t["text"].as_str().and_then(dimensoes)) else { continue };
                if !tamanhos.iter().any(|x| x.url == url) { tamanhos.push(Tamanho { url: url.into(), largura: w, altura: h }); }
            }
        }
        tamanhos.sort_by_key(|t| std::cmp::Reverse(t.largura as u64 * t.altura as u64));
        tamanhos.truncate(12);
        return (etiquetas, tamanhos);
    }
    (Vec::new(), Vec::new())
}

/// "2316×3088" (ou com x) em largura e altura.
fn dimensoes(texto: &str) -> Option<(u32, u32)> {
    let (w, h) = texto.split_once(['×', 'x', 'X'])?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn coletar(v: &Value, itens: &mut Vec<Item>) {
    match v {
        Value::Object(o) => {
            let url = o.get("url").and_then(Value::as_str).filter(|u| u.starts_with("http"));
            let titulo = o.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty());
            if let (Some(url), Some(titulo)) = (url, titulo) {
                let miniatura = o.get("thumb").and_then(|t| t.get("url").or(Some(t))).and_then(Value::as_str)
                    .map(|m| if m.starts_with("//") { format!("https:{m}") } else { m.to_string() });
                let detalhe = o.get("description").and_then(Value::as_str).or_else(|| o.get("domain").and_then(Value::as_str)).unwrap_or_default();
                let original = o.get("originalImage");
                let imagem = original.and_then(|x| x["url"].as_str()).filter(|u| u.starts_with("http")).map(str::to_string);
                let (largura, altura) = (original.and_then(|x| x["width"].as_u64()).map(|n| n as u32), original.and_then(|x| x["height"].as_u64()).map(|n| n as u32));
                itens.push(Item { titulo: entidades(titulo), url: url.into(), miniatura, semelhanca: None, detalhe: entidades(detalhe), imagem, largura, altura });
            }
            for filho in o.values() { coletar(filho, itens); }
        }
        Value::Array(l) => for filho in l { coletar(filho, itens) },
        _ => {}
    }
}

/// O Lens só mostra o resultado na sessão que enviou a imagem: o endereço que a Ayla recebia
/// expirava no navegador ("pesquisa visual expirou"). Agora o próprio navegador envia a imagem
/// (`pagina_lens`), quando a pessoa clica em abrir; a Ayla não a envia ao Google.
fn lens() -> Result<Resultado, String> {
    Ok(Resultado { estado: "abrir".into(), mensagem: "O Google Lens abre no navegador, que envia a imagem".into(), ..Default::default() })
}

/// Página local que envia a imagem ao Google Lens pelo navegador (com a sessão dele) e abre o resultado.
pub fn pagina_lens(jpeg: &[u8], largura: i32, altura: i32) -> String {
    use base64::Engine;
    let dados = base64::engine::general_purpose::STANDARD.encode(jpeg);
    format!(r#"<!DOCTYPE html><html lang="pt-BR"><meta charset="utf-8"><title>Enviando ao Google Lens…</title>
<body style="font-family:sans-serif;padding:2em"><p>Enviando a imagem ao Google Lens…</p>
<form id="f" method="POST" enctype="multipart/form-data" action="https://lens.google.com/v3/upload?hl=pt-BR&amp;re=df&amp;ep=subb">
<input type="file" name="encoded_image" id="i" hidden><input type="hidden" name="processed_image_dimensions" value="{largura},{altura}"></form>
<script>
const b=atob("{dados}"),u=new Uint8Array(b.length);for(let k=0;k<b.length;k++)u[k]=b.charCodeAt(k);
const d=new DataTransfer();d.items.add(new File([u],"imagem.jpg",{{type:"image/jpeg"}}));
const f=document.getElementById("f");document.getElementById("i").files=d.files;f.action+="&stcs="+Date.now();f.submit();
</script></body></html>"#)
}

async fn bing(client: &reqwest::Client, jpeg: &[u8]) -> Result<Resultado, String> {
    use base64::Engine;
    let form = reqwest::multipart::Form::new().text("imgurl", "").text("cbir", "sbi").text("imageBin", base64::engine::general_purpose::STANDARD.encode(jpeg));
    let resposta = client.post("https://www.bing.com/images/search?view=detailv2&iss=sbiupload&FORM=SBIIDP&sbisrc=ImgDropper&idpbck=1")
        .multipart(form).timeout(Duration::from_secs(25)).send().await.map_err(falha)?;
    let (codigo, url) = (resposta.status().as_u16(), resposta.url().to_string());
    let corpo = texto(resposta).await?;
    if bloqueado(codigo, &corpo, &url) { return Ok(Resultado { estado: "bloqueado".into(), mensagem: "O Bing pediu um teste de navegador".into(), ..Default::default() }); }
    // Pessoa reconhecida: o Bing troca o resultado por uma busca na web com o nome dela.
    if let Some(nome) = bing_reconhecido(&url) {
        return Ok(Resultado { estado: "abrir".into(), mensagem: format!("O Bing reconheceu: {nome}"), abrir: Some(url), reconhecido: Some(nome), ..Default::default() });
    }
    let limpar = |u: &str| u.replace("\\u0026", "&").replace("\\/", "/").replace("&amp;", "&");
    let abrir = if url.contains("insightsToken") { Some(url) } else {
        corpo.find("insightsToken=").and_then(|i| corpo[..i].rfind("/images/search").map(|a| format!("https://www.bing.com{}", limpar(corpo[a..].split(['"', '\'', '<', ' ']).next().unwrap_or_default()))))
    };
    match abrir {
        Some(abrir) => Ok(Resultado { estado: "abrir".into(), mensagem: "O Bing mostra o resultado só no navegador".into(), abrir: Some(abrir), ..Default::default() }),
        None => Err(format!("o Bing não aceitou a imagem ({codigo})")),
    }
}

/// Nome que o Bing reconheceu: o envio termina em `bing.com/search?q=<nome>`.
pub fn bing_reconhecido(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    if !u.host_str()?.ends_with("bing.com") || u.path() != "/search" { return None; }
    let nome = u.query_pairs().find(|(k, _)| k == "q")?.1.trim().to_string();
    (!nome.is_empty() && nome.chars().count() <= 80).then_some(nome)
}

async fn saucenao(client: &reqwest::Client, jpeg: &[u8]) -> Result<Resultado, String> {
    // A API pede conta; a página de busca do site (a mesma do navegador) não.
    let resposta = client.post("https://saucenao.com/search.php")
        .multipart(reqwest::multipart::Form::new().part("file", parte(jpeg))).timeout(Duration::from_secs(25)).send().await.map_err(falha)?;
    let (codigo, url) = (resposta.status().as_u16(), resposta.url().to_string());
    let html = texto(resposta).await?;
    if codigo == 429 || html.contains("Daily Search Limit Exceeded") || html.contains("Search Rate Too High") {
        return Ok(Resultado { estado: "bloqueado".into(), mensagem: "O SauceNAO limita as buscas sem conta; tente mais tarde".into(), abrir: Some("https://saucenao.com/".into()), ..Default::default() });
    }
    if bloqueado(codigo, &html, &url) { return Ok(Resultado { estado: "bloqueado".into(), mensagem: "O SauceNAO recusou a busca".into(), ..Default::default() }); }
    if !(200..300).contains(&codigo) { return Err(format!("o SauceNAO respondeu {codigo}")); }
    Ok(Resultado { estado: "ok".into(), itens: saucenao_html(&html), ..Default::default() })
}

/// Resultados da página do SauceNAO (`div.result`), com a semelhança em %.
pub fn saucenao_html(html: &str) -> Vec<Item> {
    let doc = scraper::Html::parse_document(html);
    let sel = |s: &str| scraper::Selector::parse(s).unwrap();
    let (resultado, sim, titulo, coluna, link, img) = (sel("div.result"), sel(".resultsimilarityinfo"), sel(".resulttitle"), sel(".resultcontentcolumn"), sel("a[href^='http']"), sel(".resultimage img"));
    doc.select(&resultado).filter_map(|r| {
        let texto = |e: scraper::ElementRef<'_>| e.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        let semelhanca = r.select(&sim).next().map(texto).and_then(|t| t.trim_end_matches('%').trim().parse::<f64>().ok())?;
        if semelhanca < 55.0 { return None; }
        let col = r.select(&coluna).next();
        let url = col.and_then(|c| c.select(&link).next()).or_else(|| r.select(&link).next())?.value().attr("href")?.to_string();
        let miniatura = r.select(&img).next().and_then(|i| i.value().attr("data-src").or(i.value().attr("src"))).filter(|s| s.starts_with("http")).map(str::to_string);
        let detalhe = col.map(texto).unwrap_or_default().chars().take(140).collect();
        Some(Item { titulo: r.select(&titulo).next().map(texto).filter(|t| !t.is_empty()).unwrap_or_else(|| super::hand_abas::host(&url)), url, miniatura, semelhanca: Some(semelhanca), detalhe, ..Default::default() })
    }).collect()
}

async fn iqdb(client: &reqwest::Client, jpeg: &[u8]) -> Result<Resultado, String> {
    let form = reqwest::multipart::Form::new().text("MAX_FILE_SIZE", "8388608").part("file", parte(jpeg));
    let resposta = client.post("https://iqdb.org/").multipart(form).timeout(Duration::from_secs(20)).send().await.map_err(falha)?;
    let (codigo, url) = (resposta.status().as_u16(), resposta.url().to_string());
    let html = texto(resposta).await?;
    if bloqueado(codigo, &html, &url) { return Ok(Resultado { estado: "bloqueado".into(), mensagem: "O IQDB recusou a busca".into(), abrir: Some("https://iqdb.org/".into()), ..Default::default() }); }
    if !(200..300).contains(&codigo) { return Err(format!("o IQDB respondeu {codigo}")); }
    Ok(Resultado { estado: "ok".into(), itens: iqdb_itens(&html), abrir: Some("https://iqdb.org/".into()), ..Default::default() })
}

/// Tabelas de resultado do IQDB: "Best match", "Additional match", "Possible match".
pub fn iqdb_itens(html: &str) -> Vec<Item> {
    let doc = scraper::Html::parse_document(html);
    let sel = |s: &str| scraper::Selector::parse(s).unwrap();
    let (tabela, th, link, img, td) = (sel("#pages table"), sel("th"), sel("a[href]"), sel("img"), sel("td"));
    doc.select(&tabela).filter_map(|t| {
        let cabeca = t.select(&th).next().map(|h| h.text().collect::<String>()).unwrap_or_default();
        if !cabeca.contains("match") || cabeca.contains("No relevant") { return None; }
        let href = t.select(&link).next()?.value().attr("href")?;
        let url = if href.starts_with("//") { format!("https:{href}") } else { href.to_string() };
        let miniatura = t.select(&img).next().and_then(|i| i.value().attr("src")).map(|s| if s.starts_with('/') && !s.starts_with("//") { format!("https://iqdb.org{s}") } else if s.starts_with("//") { format!("https:{s}") } else { s.to_string() });
        let textos: Vec<String> = t.select(&td).map(|c| c.text().collect::<String>().trim().to_string()).filter(|s| !s.is_empty()).collect();
        let semelhanca = textos.iter().find_map(|s| s.strip_suffix("% similarity").and_then(|n| n.trim().parse::<f64>().ok()));
        if semelhanca.is_some_and(|s| s < 60.0) { return None; }
        Some(Item { titulo: format!("{} ({})", super::hand_abas::host(&url), cabeca.trim()), url, miniatura, semelhanca,
            detalhe: textos.iter().filter(|s| !s.contains("similarity")).cloned().collect::<Vec<_>>().join(" · "), ..Default::default() })
    }).collect()
}

async fn tracemoe(client: &reqwest::Client, jpeg: &[u8]) -> Result<Resultado, String> {
    let resposta = client.post("https://api.trace.moe/search?anilistInfo&cutBorders")
        .multipart(reqwest::multipart::Form::new().part("image", parte(jpeg))).timeout(Duration::from_secs(25)).send().await.map_err(falha)?;
    let codigo = resposta.status().as_u16();
    let corpo = texto(resposta).await?;
    if codigo == 429 || codigo == 402 { return Ok(Resultado { estado: "bloqueado".into(), mensagem: "O trace.moe limita as buscas sem conta; tente mais tarde".into(), abrir: Some("https://trace.moe/".into()), ..Default::default() }); }
    let json: Value = serde_json::from_str(&corpo).map_err(|_| format!("resposta inesperada ({codigo})"))?;
    if let Some(erro) = json["error"].as_str().filter(|e| !e.is_empty()) { return Err(erro.chars().take(160).collect()); }
    Ok(Resultado { estado: "ok".into(), itens: tracemoe_itens(&json), abrir: Some("https://trace.moe/".into()), ..Default::default() })
}

/// Cenas de anime parecidas (o trace.moe só serve para capturas de anime: abaixo de 87% de
/// semelhança, quase sempre é engano).
pub fn tracemoe_itens(json: &Value) -> Vec<Item> {
    json["result"].as_array().into_iter().flatten().filter_map(|r| {
        let semelhanca = r["similarity"].as_f64()? * 100.0;
        if semelhanca < 87.0 { return None; }
        let a = &r["anilist"];
        let titulo = a["title"]["english"].as_str().or(a["title"]["romaji"].as_str()).or(a["title"]["native"].as_str()).or(r["filename"].as_str())?.to_string();
        let segundos = r["from"].as_f64().unwrap_or(0.0) as u64;
        let episodio = r["episode"].as_i64().map(|e| format!("episódio {e}, ")).unwrap_or_default();
        Some(Item { titulo, url: format!("https://anilist.co/anime/{}", a["id"].as_i64()?), miniatura: r["image"].as_str().map(str::to_string),
            semelhanca: Some((semelhanca * 10.0).round() / 10.0), detalhe: format!("{episodio}{}:{:02}", segundos / 60, segundos % 60), ..Default::default() })
    }).take(5).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn yandex_le_os_dados_da_pagina() {
        let estado = json!({"sites":[{"title":"Wallpaper &amp; arte","url":"https://arte.com/p/1","thumb":{"url":"//avatars.mds.yandex.net/i?id=1"},"description":"Uma arte"},
            {"title":"Interno","url":"https://yandex.com/x"}]}).to_string().replace('"', "&quot;");
        let html = format!(r#"<div class="CbirSites" data-state="{estado}"></div>"#);
        let itens = yandex_itens(&html);
        assert_eq!(itens.len(), 1);
        assert_eq!(itens[0].titulo, "Wallpaper & arte");
        assert_eq!(itens[0].miniatura.as_deref(), Some("https://avatars.mds.yandex.net/i?id=1"));
    }

    #[test]
    fn saucenao_pagina_filtra_semelhanca_baixa() {
        let html = r#"<div class="result"><table class="resulttable"><tr><td class="resulttableimage"><div class="resultimage"><a href="x"><img src="https://img3.saucenao.com/1.jpg"></a></div></td>
            <td class="resulttablecontent"><div class="resultmatchinfo"><div class="resultsimilarityinfo">93.12%</div></div>
            <div class="resultcontent"><div class="resulttitle"><strong>Garota</strong></div><div class="resultcontentcolumn"><strong>Pixiv ID: </strong><a href="https://www.pixiv.net/artworks/1">1</a><br><strong>Member: </strong><a href="https://www.pixiv.net/users/2">Artista</a></div></div></td></tr></table></div>
            <div class="result hidden"><div class="resultsimilarityinfo">40.0%</div><div class="resultcontentcolumn"><a href="https://y.com">y</a></div></div>"#;
        let i = saucenao_html(html);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].titulo, "Garota");
        assert_eq!(i[0].url, "https://www.pixiv.net/artworks/1");
        assert_eq!(i[0].semelhanca, Some(93.12));
        assert_eq!(i[0].miniatura.as_deref(), Some("https://img3.saucenao.com/1.jpg"));
        assert!(i[0].detalhe.contains("Member: Artista"));
    }

    #[test]
    fn yandex_endereco_nos_dois_formatos() {
        assert_eq!(yandex_endereco(&json!({"url":"cbir_id=1&rpt=imageview"})).unwrap(), "https://yandex.com/images/search?cbir_id=1&rpt=imageview");
        assert_eq!(yandex_endereco(&json!({"cbirId":"76/aB","originalImageUrl":"https://avatars.mds.yandex.net/x/orig"})).unwrap(),
            "https://yandex.com/images/search?cbir_id=76%2FaB&rpt=imageview&url=https%3A%2F%2Favatars.mds.yandex.net%2Fx%2Forig");
        assert!(yandex_endereco(&json!({})).is_none());
    }

    #[test]
    fn iqdb_le_as_tabelas() {
        let html = r#"<div id="pages"><div><table><tr><th>Your image</th></tr></table></div>
            <div><table><tr><th>Best match</th></tr><tr><td class="image"><a href="//danbooru.donmai.us/posts/1"><img src="/danbooru/a.jpg" alt="x"></a></td></tr>
            <tr><td>1920×1080 [Safe]</td></tr><tr><td>94% similarity</td></tr></table></div>
            <div><table><tr><th>Possible match</th></tr><tr><td><a href="https://z.com/2"><img src="//iqdb.org/b.jpg"></a></td></tr><tr><td>40% similarity</td></tr></table></div></div>"#;
        let i = iqdb_itens(html);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].url, "https://danbooru.donmai.us/posts/1");
        assert_eq!(i[0].miniatura.as_deref(), Some("https://iqdb.org/danbooru/a.jpg"));
        assert_eq!(i[0].semelhanca, Some(94.0));
    }

    #[test]
    fn tracemoe_so_cenas_bem_parecidas() {
        let j = json!({"error":"","result":[{"anilist":{"id":21,"title":{"romaji":"One Piece","english":null}},"episode":5,"from":125.4,"similarity":0.95,"image":"https://t/1"},
            {"anilist":{"id":2,"title":{"romaji":"X"}},"similarity":0.6}]});
        let i = tracemoe_itens(&j);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].titulo, "One Piece");
        assert_eq!(i[0].url, "https://anilist.co/anime/21");
        assert_eq!(i[0].detalhe, "episódio 5, 2:05");
    }

    #[test]
    fn bing_le_o_nome_reconhecido() {
        assert_eq!(super::bing_reconhecido("https://www.bing.com/search?q=Barack%20Obama&bcid=x&FORM=SBIIDP").as_deref(), Some("Barack Obama"));
        assert_eq!(super::bing_reconhecido("https://www.bing.com/images/search?view=detailV2&insightsToken=bcid_x"), None);
        assert_eq!(super::bing_reconhecido("https://example.com/search?q=Fulana"), None);
    }

    #[test]
    fn pagina_do_lens_envia_a_imagem_pelo_navegador() {
        let html = super::pagina_lens(&[0xff, 0xd8, 0xff, 0xd9], 640, 480);
        assert!(html.contains(r#"action="https://lens.google.com/v3/upload?"#) && html.contains(r#"name="encoded_image""#));
        assert!(html.contains(r#"value="640,480""#) && html.contains("atob(\"/9j/2Q==\")") && html.contains("f.submit()"));
    }

    #[test]
    fn preparar_tira_transparencia_e_reduz() {
        let dir = std::env::temp_dir().join(format!("odin-reversa-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let caminho = dir.join("grande.png");
        let p = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, 3000, 1500).unwrap();
        p.fill(0x11223300);
        p.savev(&caminho, "png", &[]).unwrap();
        let pronta = preparar(&caminho).unwrap();
        assert_eq!((pronta.largura, pronta.altura), (2000, 1000));
        assert_eq!(&pronta.jpeg[..3], &[0xFF, 0xD8, 0xFF]);
        assert!(pronta.miniatura.len() < pronta.jpeg.len());
        let _ = std::fs::remove_dir_all(dir);
    }
}
