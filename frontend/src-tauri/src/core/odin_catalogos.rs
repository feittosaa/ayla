//! Domínios que a pessoa cadastra em Configurações › Odin: cada um entra na primeira rodada da
//! pesquisa de texto público, como busca `site:` nos buscadores da web. Alguns domínios
//! cadastrados também têm busca interna, usada quando o índice não devolve resultados.
use super::hand_abas::{endereco_publico, teste_de_navegador};
use super::odin::{self, Achado, Fonte, Motor};
use reqwest::{Client, Url};
use serde::Serialize;
use std::collections::HashSet;
use futures_util::StreamExt;
use tokio_util::sync::CancellationToken;

const BUSCA_INTERNA: &str = "Busca interna";

pub struct Catalogo {
    dominio: String,
}

impl Catalogo {
    pub fn novo(dominio: &str) -> Result<Self, String> {
        let dominio = dominio.trim().to_ascii_lowercase();
        let rotulos_validos = dominio.split('.').all(|rotulo| {
            (1..=63).contains(&rotulo.len()) && !rotulo.starts_with('-') && !rotulo.ends_with('-')
                && rotulo.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
        let ultimo = dominio.rsplit('.').next().unwrap_or_default();
        if dominio.len() > 253 || !dominio.contains('.') || !rotulos_validos
            || !ultimo.bytes().any(|b| b.is_ascii_alphabetic())
            || !endereco_publico(&format!("https://{dominio}/"))
        {
            return Err("Informe um domínio público, como exemplo.org".into());
        }
        Ok(Self { dominio })
    }

    fn aceita(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or_default();
        if !endereco_publico(url.as_str())
            || !(host == self.dominio || host.strip_suffix(&self.dominio).is_some_and(|p| p.ends_with('.')))
            || !url.username().is_empty() || url.password().is_some() || url.port().is_some()
        {
            return false;
        }
        true
    }

    /// Endereço de busca do próprio site e o seletor dos links de resultado. Os leitores de sites
    /// específicos ficam só nas extensões locais; sem elas, nenhum domínio tem busca interna.
    fn busca_interna(&self, termo: &str) -> Option<(Url, &'static str)> {
        let termo = odin::sem_operadores(termo);
        if termo.is_empty() { return None; }
        let (url, seletor) = super::services::extensoes::busca_interna(self.dominio.trim_start_matches("www."), &termo)?;
        let url = Url::parse(&url).ok().filter(|url| self.aceita(url))?;
        scraper::Selector::parse(seletor).is_ok().then_some((url, seletor))
    }
}

#[derive(Serialize)]
pub struct ConsultaFonte {
    pub dominio: String,
    consulta: String,
    motores: Vec<RespostaMotor>,
    abrir_interna: Option<String>,
    pub itens: Vec<Fonte>,
}

#[derive(Serialize)]
struct RespostaMotor {
    nome: &'static str,
    itens: usize,
    erro: Option<String>,
}

fn reunir(
    catalogo: Catalogo,
    consulta: String,
    respostas: impl IntoIterator<Item = (&'static str, Result<Vec<Achado>, String>)>,
) -> ConsultaFonte {
    let mut achados = Vec::new();
    let motores = respostas.into_iter().map(|(motor, resposta)| {
        let (itens, erro) = match resposta {
            Ok(mut lista) => {
                lista.retain(|item| Url::parse(&item.url).is_ok_and(|url| catalogo.aceita(&url)));
                let mut vistos = HashSet::new();
                for item in &mut lista { item.url = odin::sem_rastreio(&item.url); }
                lista.retain(|item| vistos.insert(odin::chave(&item.url)));
                let itens = lista.len();
                achados.extend(lista);
                (itens, None)
            }
            Err(erro) => (0, Some(erro)),
        };
        RespostaMotor { nome: motor, itens, erro }
    }).collect();
    ConsultaFonte {
        dominio: catalogo.dominio, consulta, motores, abrir_interna: None,
        itens: odin::juntar(achados).into_iter().take(20).collect(),
    }
}

/// Busca o termo restrita ao domínio cadastrado (`site:`) nos buscadores da web.
async fn buscar(catalogo: Catalogo, client: &Client, termo: &str) -> ConsultaFonte {
    let consulta = format!("site:{} {termo}", catalogo.dominio);
    let mut respostas = futures_util::future::join_all(Motor::WEB.into_iter().map(|motor| {
        let consulta = &consulta;
        async move { (motor.nome(), odin::buscar(client, motor, consulta, None).await.map(|(itens, _)| itens)) }
    })).await;
    let tem_link = respostas.iter().filter_map(|(_, r)| r.as_ref().ok()).flatten()
        .any(|item| Url::parse(&item.url).is_ok_and(|url| catalogo.aceita(&url)));
    let mut abrir_interna = None;
    if let Some((url, seletor)) = catalogo.busca_interna(termo).filter(|_| !tem_link) {
        abrir_interna = Some(url.to_string());
        respostas.push((BUSCA_INTERNA, buscar_interna(client, &catalogo, url, seletor).await));
    }
    let mut resultado = reunir(catalogo, consulta, respostas);
    resultado.abrir_interna = abrir_interna;
    resultado
}

async fn buscar_interna(client: &Client, catalogo: &Catalogo, url: Url, seletor: &str) -> Result<Vec<Achado>, String> {
    let mut resposta = client.get(url).timeout(std::time::Duration::from_secs(8))
        .send().await.map_err(|_| "o site não respondeu".to_string())?;
    let endereco = resposta.url().clone();
    if !catalogo.aceita(&endereco) { return Err("o site redirecionou para outro domínio".into()); }
    let codigo = resposta.status().as_u16();
    let mut bytes = Vec::new();
    while let Some(parte) = resposta.chunk().await.map_err(|_| "o site parou de responder".to_string())? {
        let limite = (2 * 1024 * 1024usize).saturating_sub(bytes.len());
        bytes.extend_from_slice(&parte[..parte.len().min(limite)]);
        if parte.len() >= limite { break; }
    }
    let html = String::from_utf8_lossy(&bytes);
    if matches!(codigo, 403 | 429) || teste_de_navegador(codigo, &html) || odin::captcha(&html) {
        return Err("o site bloqueou buscas automáticas".into());
    }
    if !(200..300).contains(&codigo) { return Err(format!("o site respondeu HTTP {codigo}")); }
    Ok(links_internos(catalogo, &endereco, seletor, &html))
}

fn links_internos(catalogo: &Catalogo, base: &Url, seletor: &str, html: &str) -> Vec<Achado> {
    let doc = scraper::Html::parse_document(odin::cortar_aninhamento(html));
    let seletor = scraper::Selector::parse(seletor).expect("seletor de busca interna");
    let mut vistos = HashSet::new();
    doc.select(&seletor).filter_map(|link| {
        let url = base.join(link.attr("href")?).ok()?;
        let titulo = link.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
        if titulo.is_empty() || !catalogo.aceita(&url) || !vistos.insert(odin::chave(url.as_str())) { return None; }
        Some((url, titulo))
    }).take(20).enumerate().map(|(posicao, (url, titulo))| Achado {
        url: url.into(), titulo, motor: BUSCA_INTERNA.into(), posicao, ..Achado::default()
    }).collect()
}

fn catalogos(dominios: &[String]) -> Vec<Catalogo> {
    let mut unicos = HashSet::new();
    dominios.iter().filter_map(|d| Catalogo::novo(d).ok())
        .filter(|c| unicos.insert(c.dominio.clone())).collect()
}

/// Consulta o termo público da primeira rodada. Cada catálogo tem um prazo HTTP próprio.
pub async fn buscar_configuradas(
    dominios: &[String], client: &Client, termo: &str, token: &CancellationToken, prazo: std::time::Instant,
) -> Vec<ConsultaFonte> {
    let catalogos = catalogos(dominios);
    if catalogos.is_empty() || token.is_cancelled() { return Vec::new(); }
    let mut fila = futures_util::stream::iter(catalogos).map(|catalogo| {
        buscar(catalogo, client, termo)
    }).buffer_unordered(4);
    let limite = tokio::time::sleep_until(prazo.into());
    tokio::pin!(limite);
    let mut itens = Vec::new();
    loop {
        tokio::select! {
            biased;
            _ = token.cancelled() => break,
            _ = &mut limite => break,
            proximo = fila.next() => match proximo {
                Some(consulta) => itens.push(consulta),
                None => break,
            },
        }
    }
    itens.sort_by(|a, b| a.dominio.cmp(&b.dominio));
    itens
}

/// Lista de fontes para exportar: `{"versao": 1, "fontes": [...]}`.
pub fn exportar(dominios: &[String]) -> String {
    serde_json::to_string_pretty(&serde_json::json!({"versao": 1, "fontes": dominios})).unwrap_or_default()
}

/// Fontes de um JSON importado (o formato exportado ou só a lista), já validadas, sem repetir as
/// que existem. Devolve as novas e quantas foram ignoradas (inválidas ou repetidas).
pub fn importar(json: &str, existentes: &[String]) -> Result<(Vec<String>, usize), String> {
    let valor: serde_json::Value = serde_json::from_str(json).map_err(|_| "O arquivo não é um JSON de fontes do Odin".to_string())?;
    let lista = valor.as_array().or_else(|| valor["fontes"].as_array()).ok_or("O arquivo não tem uma lista de fontes")?;
    let mut vistos: HashSet<String> = existentes.iter().map(|d| d.trim().to_ascii_lowercase()).collect();
    let (mut novas, mut ignoradas) = (Vec::new(), 0);
    for item in lista.iter().take(1000) {
        match item.as_str().map(|d| d.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/')).and_then(|d| Catalogo::novo(d).ok()) {
            Some(c) if vistos.insert(c.dominio.clone()) => novas.push(c.dominio),
            _ => ignoradas += 1,
        }
    }
    Ok((novas, ignoradas))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_cadastrada_consulta_cada_dominio_uma_vez() {
        let dominios = ["outro.net", "EXEMPLO.ORG", "exemplo.org", "terceiro.com.br"].map(str::to_string);
        let ativos: Vec<_> = catalogos(&dominios).into_iter().map(|c| c.dominio).collect();
        assert_eq!(ativos, ["outro.net", "exemplo.org", "terceiro.com.br"]);
    }

    #[test]
    fn importa_e_exporta_a_lista_de_fontes() {
        let atuais = vec!["exemplo.org".to_string()];
        let json = exportar(&atuais);
        assert_eq!(importar(&json, &[]).unwrap(), (atuais.clone(), 0), "o exportado volta igual");
        let (novas, ignoradas) = importar(r#"["https://Outro.net/", "exemplo.org", "localhost", 5, "outro.net"]"#, &atuais).unwrap();
        assert_eq!((novas, ignoradas), (vec!["outro.net".to_string()], 4), "só lista também vale; repetidas e inválidas ficam de fora");
        assert!(importar("{}", &[]).is_err() && importar("não é json", &[]).is_err());
    }

    #[test]
    fn indice_respeita_dominio_e_tira_duplicatas() {
        let catalogo = Catalogo::novo("exemplo.org").unwrap();
        let itens = ["https://exemplo.org/item", "https://exemplo.org/item#top", "https://falsoexemplo.org/item",
            "https://exemplo.org.outro.net/item", "https://exemplo.org@outro.net/item"]
            .map(|url| Achado { url: url.into(), ..Achado::default() });
        let consulta = reunir(catalogo, "site:exemplo.org item".into(), [
            (Motor::DuckDuckGo.nome(), Ok(itens.into())),
            (Motor::Bing.nome(), Ok(vec![Achado { url: "https://outro.net/item".into(), ..Achado::default() }])),
            (Motor::Brave.nome(), Err("bloqueou buscas automáticas".into())),
        ]);
        assert_eq!(consulta.itens.len(), 1);
        assert_eq!(consulta.motores[0].itens, 1);
        assert_eq!(consulta.motores[1].itens, 0);
        assert!(consulta.motores[1].erro.is_none());
        assert_eq!(consulta.motores[2].erro.as_deref(), Some("bloqueou buscas automáticas"));
        for invalido in ["127.0.0.1", "localhost", "https://exemplo.org", "exemplo.org/x", "exemplo.org site:outro.net"] {
            assert!(Catalogo::novo(invalido).is_err());
        }
    }

    #[test]
    fn busca_interna_le_so_links_do_dominio() {
        let catalogo = Catalogo::novo("exemplo.org").unwrap();
        assert!(catalogo.busca_interna("item").is_none(), "domínio sem leitor nas extensões");
        let base = Url::parse("https://exemplo.org/busca?q=item").unwrap();
        let link = "<h2 class='titulo'><a href='/item/'>Item</a></h2>";
        let html = format!("{link}{link}<h2 class='titulo'><a href='https://outro.net/item'>Outro</a></h2><h2 class='titulo'><a href='/vazio/'> </a></h2>");
        let itens = links_internos(&catalogo, &base, ".titulo a[href]", &html);
        assert_eq!(itens.iter().map(|i| i.url.as_str()).collect::<Vec<_>>(), ["https://exemplo.org/item/"]);
        assert_eq!(itens[0].motor, BUSCA_INTERNA);
    }
}
