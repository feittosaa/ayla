//! Metadados de vídeo publicados pela página. A pesquisa nunca precisa abrir o arquivo de vídeo.
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, Serialize)]
pub struct Video {
    pub titulo: String,
    pub duracao_s: Option<u32>,
    pub altura: Option<u32>,
}

fn numero(texto: &str) -> Option<u32> {
    texto.trim().parse::<u32>().ok().filter(|&n| n > 0)
}

fn duracao(texto: &str) -> Option<u32> {
    if !texto.starts_with("PT") { return numero(texto); }
    let mut valor = texto.strip_prefix("PT")?;
    let mut total = 0u32;
    for (unidade, fator) in [('H', 3600), ('M', 60), ('S', 1)] {
        if let Some((quantia, resto)) = valor.split_once(unidade) {
            // A parte decimal dos segundos não afeta a comparação.
            let quantia = if unidade == 'S' { quantia.split('.').next()? } else { quantia };
            total = total.checked_add(quantia.parse::<u32>().ok()?.checked_mul(fator)?)?;
            valor = resto;
        }
    }
    (valor.is_empty() && total > 0).then_some(total)
}

fn objetos_video<'a>(valor: &'a Value, itens: &mut Vec<&'a Value>) {
    if let Some(lista) = valor.as_array() {
        for v in lista { objetos_video(v, itens); }
    } else if valor["@type"].as_str() == Some("VideoObject")
        || valor["@type"].as_array().is_some_and(|tipos| tipos.iter().any(|t| t.as_str() == Some("VideoObject")))
    {
        itens.push(valor);
    } else if let Some(grafo) = valor.get("@graph") {
        objetos_video(grafo, itens);
    } else if let Some(principal) = valor.get("mainEntity").or_else(|| valor.get("video")) {
        objetos_video(principal, itens);
    }
}

fn valor_numero(valor: &Value) -> Option<u32> {
    let valor = valor.get("value").unwrap_or(valor);
    valor.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0)
        .or_else(|| valor.as_str().and_then(numero))
}

pub fn extrair(doc: &Html, titulo: &str) -> Option<Video> {
    let meta = |seletor: &str| {
        doc.select(&Selector::parse(seletor).expect("metadado válido"))
            .next().and_then(|m| m.value().attr("content"))
    };
    let ld = Selector::parse("script[type='application/ld+json']").expect("seletor de JSON-LD");
    let documentos: Vec<Value> = doc.select(&ld).take(16)
        .filter_map(|s| serde_json::from_str(&s.text().collect::<String>()).ok()).collect();
    let mut itens = Vec::new();
    for d in &documentos { objetos_video(d, &mut itens); }
    let ld = itens.iter().copied().find(|v| {
        v["name"].as_str().is_some_and(|nome| chave(nome) == chave(titulo))
    }).or_else(|| (itens.len() == 1).then(|| itens[0]));
    let duracao_s = ld.and_then(|v| v["duration"].as_str().and_then(duracao).or_else(|| valor_numero(&v["duration"])))
        .or_else(|| meta("meta[property='video:duration']").and_then(duracao));
    let altura = ld.and_then(|v| valor_numero(&v["height"]))
        .or_else(|| meta("meta[property='og:video:height']").and_then(numero));
    let titulo = ld.and_then(|v| v["name"].as_str()).filter(|nome| !nome.trim().is_empty()).unwrap_or(titulo);
    ((duracao_s.is_some() || altura.is_some()) && !titulo.trim().is_empty()).then(|| Video {
        titulo: titulo.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect(),
        duracao_s, altura,
    })
}

fn chave(titulo: &str) -> String {
    titulo.to_lowercase().split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && !matches!(*t, "480p" | "720p" | "1080p" | "1440p" | "2160p" | "4320p" | "hd" | "fhd" | "uhd" | "4k" | "8k"))
        .collect::<Vec<_>>().join(" ")
}

/// Preserva a relevância entre títulos. Dentro de cada título, separa faixas de 5% da maior
/// duração restante. Uma faixa fixa evita comparações inconsistentes entre três versões próximas.
pub fn ordenar<'a>(videos: impl IntoIterator<Item = (&'a str, &'a Video)>) -> Vec<(&'a str, &'a Video)> {
    let mut grupos: Vec<Vec<(&str, &Video)>> = Vec::new();
    let mut indices = HashMap::new();
    for (url, video) in videos {
        let titulo = chave(&video.titulo);
        let indice = *indices.entry(titulo).or_insert_with(|| {
            grupos.push(Vec::new());
            grupos.len() - 1
        });
        grupos[indice].push((url, video));
    }
    let mut ordenados = Vec::new();
    for mut grupo in grupos {
        grupo.sort_by_key(|(_, video)| std::cmp::Reverse(video.duracao_s));
        let mut restantes = grupo.as_mut_slice();
        while let Some((_, maior)) = restantes.first() {
            let faixa = match maior.duracao_s {
                Some(duracao) => restantes.iter().take_while(|(_, v)| {
                    v.duracao_s.is_some_and(|d| u64::from(d) * 100 >= u64::from(duracao) * 95)
                }).count(),
                None => restantes.len(),
            };
            let (proximos, seguintes) = restantes.split_at_mut(faixa);
            proximos.sort_by_key(|(_, v)| std::cmp::Reverse(v.altura));
            ordenados.extend_from_slice(proximos);
            restantes = seguintes;
        }
    }
    ordenados
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odin_le_duracao_e_resolucao_do_video_principal() {
        let doc = Html::parse_document(r#"<script type="application/ld+json">
          {"@graph":[{"@type":"VideoObject","name":"Trailer","duration":"PT2M17S","height":720},
                    {"@type":"VideoObject","name":"Filme","duration":"PT1H2M3.5S","height":{"value":1080}}]}
          </script>"#);
        let filme = extrair(&doc, "Filme").unwrap();
        assert_eq!(filme.duracao_s, Some(3723));
        assert_eq!(filme.altura, Some(1080));
        assert!(extrair(&doc, "outro").is_none());
        let og = Html::parse_document(r#"<meta property="video:duration" content="3590"><meta property="og:video:height" content="2160">"#);
        assert_eq!(extrair(&og, "Filme").unwrap().altura, Some(2160));
    }

    #[test]
    fn odin_ordena_versoes_por_duracao_com_resolucao_na_faixa_de_cinco_por_cento() {
        let v = |titulo: &str, duracao_s, altura| Video { titulo: titulo.into(), duracao_s, altura };
        let inteiro = v("Filme 720p", Some(3600), Some(720));
        let perto = v("Filme 1080p", Some(3420), Some(1080));
        let curto = v("Filme", Some(3419), Some(2160));
        let outro = v("Outro filme", Some(5000), Some(4320));
        let incerto = v("Filme", None, Some(4320));
        let urls: Vec<_> = ordenar([("inteiro", &inteiro), ("outro", &outro), ("perto", &perto), ("curto", &curto), ("incerto", &incerto)])
            .into_iter().map(|(url, _)| url).collect();
        assert_eq!(urls, ["perto", "inteiro", "curto", "incerto", "outro"]);
    }
}
