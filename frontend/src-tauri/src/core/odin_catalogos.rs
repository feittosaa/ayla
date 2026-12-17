//! Domínios que a pessoa cadastra em Configurações › Odin: cada um entra na primeira rodada da
//! pesquisa de texto público, como busca `site:` nos buscadores da web. A lista é da pessoa (fica
//! nas preferências); o código não traz sites prontos.
use super::hand_abas::endereco_publico;
use super::odin::{self, Achado, Fonte, Motor};
use reqwest::{Client, Url};
use std::collections::HashSet;
use futures_util::StreamExt;
use tokio_util::sync::CancellationToken;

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
}

fn por_dominio(catalogo: &Catalogo, listas: impl IntoIterator<Item = Vec<Achado>>) -> Vec<Fonte> {
    let lista = listas.into_iter().flatten().map(|mut item| {
        item.url = odin::sem_rastreio(&item.url);
        item
    }).filter(|item| {
        Url::parse(&item.url).is_ok_and(|url| catalogo.aceita(&url))
    }).collect();
    odin::juntar(lista).into_iter().take(20).collect()
}

/// Busca o termo restrita ao domínio cadastrado (`site:`) nos buscadores da web.
async fn buscar(catalogo: Catalogo, client: &Client, termo: &str) -> Vec<Achado> {
    let consulta = format!("site:{} {termo}", catalogo.dominio);
    let respostas = futures_util::future::join_all(Motor::WEB.map(|motor| {
        odin::buscar(client, motor, &consulta, None)
    })).await;
    let listas = respostas.into_iter().filter_map(Result::ok).map(|(itens, _)| itens);
    por_dominio(&catalogo, listas).into_iter().enumerate().flat_map(|(posicao, fonte)| {
        fonte.motores.into_iter().map(move |motor| Achado {
            url: fonte.url.clone(), titulo: fonte.titulo.clone(), trecho: fonte.trecho.clone(), motor, posicao,
        })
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
) -> Vec<Achado> {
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
                Some(mut achados) => itens.append(&mut achados),
                None => break,
            },
        }
    }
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
        assert_eq!(por_dominio(&catalogo, [itens.into()]).len(), 1);
        for invalido in ["127.0.0.1", "localhost", "https://exemplo.org", "exemplo.org/x", "exemplo.org site:outro.net"] {
            assert!(Catalogo::novo(invalido).is_err());
        }
    }
}
