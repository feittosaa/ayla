//! Busca de música no Odin: por um trecho da letra (exato, parecido ou lembrado errado) ou pelo
//! áudio (gravação inteira pelo microfone ou um arquivo). Com áudio, o Shazam tenta reconhecer a
//! gravação original (só a assinatura sai do computador) e o whisper.cpp faz várias transcrições
//! (idiomas e modelos diferentes), para quem canta errado, cantarola ou pronuncia outra língua do
//! seu jeito; cada leitura vira busca nas letras. O resultado traz as músicas que mais encaixam e
//! os trechos que a pessoa deve estar lembrando.
use super::*;
use super::odin::{guardar, novo_id, titulo_de};
use crate::core::musica::{self as m, Candidata, Lembrado, Letra};
use crate::core::odin::{self as o, Motor};
use crate::core::shazam::{self as sz, Reconhecida};
use futures_util::StreamExt;
use crate::core::bases::fold;
use std::collections::BTreeMap as Mapa;

/// Uma leitura do áudio pelo whisper.cpp.
#[derive(Clone, Debug, Serialize)]
pub struct Transcricao { pub leitura: String, pub texto: String, pub ms: u64 }

/// Leituras diferentes do mesmo áudio: idioma detectado, forçado em inglês e em português (quem
/// canta em inglês com sotaque sai melhor forçando o inglês), com outra temperatura e no modelo
/// pequeno (erra de outro jeito).
struct Leitura { nome: &'static str, lingua: &'static str, extra: &'static [&'static str], rapido: bool }
const LEITURAS: &[Leitura] = &[
    Leitura { nome: "idioma detectado", lingua: "auto", extra: &[], rapido: false },
    Leitura { nome: "em inglês", lingua: "en", extra: &[], rapido: false },
    Leitura { nome: "em português", lingua: "pt", extra: &[], rapido: false },
    Leitura { nome: "em inglês, como letra de música", lingua: "en", extra: &["--prompt", "Song lyrics:"], rapido: false },
    Leitura { nome: "em inglês, outra leitura", lingua: "en", extra: &["-tp", "0.6", "-nf"], rapido: false },
    Leitura { nome: "modelo rápido", lingua: "auto", extra: &[], rapido: true },
    Leitura { nome: "em espanhol", lingua: "es", extra: &[], rapido: false },
];

/// Frases que o whisper inventa em trechos sem fala (legendas, agradecimentos) e marcações de
/// música; saem da transcrição.
pub fn limpar_transcricao(texto: &str) -> String {
    let mut t = String::new();
    // Fora de colchetes, parênteses e asteriscos ("[Música]", "(risos)", "*aplausos*").
    let (mut fundo, mut asterisco) = (0i32, false);
    for c in texto.chars() {
        match c {
            '[' | '(' => fundo += 1,
            ']' | ')' => fundo = (fundo - 1).max(0),
            '*' => asterisco = !asterisco,
            '♪' | '♫' | '🎵' | '🎶' => t.push(' '),
            c if fundo == 0 && !asterisco => t.push(c),
            _ => {}
        }
    }
    const INVENTADAS: &[&str] = &["legendas pela comunidade amara org", "obrigado por assistir", "thanks for watching", "thank you for watching", "subtitles by", "legenda adriana zanotto",
        "inscreva se no canal", "please subscribe", "transcription by", "sous titrage", "subtitulos por", "amara org"];
    let mut f = t.split_whitespace().collect::<Vec<_>>().join(" ");
    for inv in INVENTADAS {
        let ff = fold(&f);
        if let Some(i) = ff.find(inv) {
            // Corta pelo número de palavras antes da frase inventada.
            let antes = ff[..i].split_whitespace().count();
            let depois = antes + inv.split_whitespace().count();
            let ws: Vec<&str> = f.split_whitespace().collect();
            f = ws[..antes.min(ws.len())].iter().chain(ws[depois.min(ws.len())..].iter()).copied().collect::<Vec<_>>().join(" ");
        }
    }
    // Marcações ("música", "humming") e sílabas de cantarolar ("la la la", "boom boom", "tum
    // tum") não são letra: se quase tudo for isso, a gravação não tem palavras para buscar.
    let ff = fold(&f);
    let silaba = |w: &str| matches!(w, "musica" | "music" | "humming" | "cantarolando" | "risos" | "applause" | "aplausos" | "la" | "lala" | "lalala" | "laia" | "na" | "nana" | "nanana" | "hum" | "hmm" | "hm" | "mm" | "mmm"
        | "uh" | "oh" | "ah" | "eh" | "ooh" | "uuh" | "boom" | "bum" | "tum" | "pa" | "pam" | "para" | "dum" | "du" | "da" | "di" | "ta" | "ti" | "tu" | "ra" | "ri" | "tururu" | "lalai" | "ba" | "be" | "bi" | "do" | "doo" | "dee");
    let ws: Vec<&str> = ff.split_whitespace().collect();
    let silabas = ws.iter().filter(|w| silaba(w)).count();
    if ws.is_empty() || silabas * 10 >= ws.len() * 7 { String::new() } else { f }
}

/// Uma música no resultado.
#[derive(Clone, Debug, Serialize)]
pub struct Achada {
    pub titulo: String, pub artista: String, pub pontos: u32, pub fontes: Vec<String>, pub lembrados: Vec<Lembrado>,
    pub genius: Option<String>, pub capa: Option<String>, pub ano: Option<String>, pub shazam: Option<String>,
    pub youtube: Option<m::Video>, pub deezer: Option<m::Deezer>, pub letra: bool,
    /// Outras gravações da mesma música (regravações, ao vivo), pelo artista.
    pub versoes: Vec<String>,
    #[serde(skip)] visitas: u64, #[serde(skip)] visualizacoes: u64, #[serde(skip)] ordem: f64,
}

/// Encaixe a partir do qual o Odin dá a música por achada (o mesmo das que "encaixaram bem").
const ACERTO: u32 = 70;

/// "Música – Artista" quando a primeira achada é certa (Shazam ou encaixe alto); senão, nada.
fn nome_da_musica(a: &Achada) -> Option<String> {
    nome_achado(&a.titulo, &a.artista, a.pontos, a.shazam.is_some())
}

/// O mesmo, pelo resultado guardado no histórico (itens de antes desta regra).
pub(super) fn nome_guardado(item: &Value) -> Option<String> {
    let a = item["resultados"].get(0)?;
    nome_achado(a["titulo"].as_str()?, a["artista"].as_str().unwrap_or_default(), a["pontos"].as_u64().unwrap_or(0) as u32, a["shazam"].is_string())
}

fn nome_achado(titulo: &str, artista: &str, pontos: u32, shazam: bool) -> Option<String> {
    let (titulo, artista) = (titulo.trim(), artista.trim());
    if titulo.is_empty() || (!shazam && pontos < ACERTO) { return None; }
    Some(titulo_de(&if artista.is_empty() { titulo.to_string() } else { format!("{titulo} – {artista}") }))
}

/// Do texto (ou das transcrições) às músicas: buscas nas letras, letras completas das mais
/// prováveis, nota de cada uma pelo melhor encaixe das frases e o trecho lembrado.
pub async fn por_frases(client: &reqwest::Client, chave: Option<&str>, frases: &[String], titulos: bool, mut extras: Vec<Candidata>, letras_extras: Mapa<String, String>,
    events: &Channel<Value>, token: &CancellationToken) -> (Vec<Achada>, Vec<String>, Vec<Value>) {
    let mut consultas: Vec<String> = Vec::new();
    for f in frases { for c in m::consultas_da_frase(f) { if !consultas.iter().any(|x| fold(x) == fold(&c)) { consultas.push(c); } } }
    consultas.truncate(18);
    let _ = events.send(json!({"type":"consultas","lista":consultas}));
    let _ = events.send(json!({"type":"fase","texto":format!("Procurando em letras de música ({} buscas)…", consultas.len())}));

    // Buscas: Genius nas letras (todas), Genius nos títulos e YouTube (as primeiras), Brave (com a chave).
    let mut buscas: Vec<Busca> = consultas.iter().cloned().map(Busca::Letras).collect();
    if titulos {
        if let Some(f) = frases.first() {
            buscas.push(Busca::Titulos(f.clone()));
            // Descrição: as palavras que podem ser do título ou do artista, na Genius e no Deezer.
            let chave = m::palavras_chave(f).join(" ");
            if !chave.is_empty() && fold(&chave) != fold(f) { buscas.push(Busca::Titulos(chave.clone())); }
            if !chave.is_empty() { buscas.push(Busca::Deezer(chave)); }
        }
    }
    for c in consultas.iter().take(2) { buscas.push(Busca::YouTube(c.clone())); }
    // Gravação: cada leitura do whisper também no YouTube (erra de outro jeito; o YouTube tolera muito).
    for f in frases.iter().skip(1).take(5) { if let Some(c) = m::consultas_da_frase(f).into_iter().next() { if !consultas.iter().take(2).any(|x| *x == c) { buscas.push(Busca::YouTube(c)); } } }
    // Paráfrase: só as palavras de conteúdo, nas letras e no YouTube.
    if let Some(c) = frases.first().and_then(|f| m::palavras_de_conteudo(f)) { buscas.push(Busca::Letras(c.clone())); buscas.push(Busca::YouTube(c)); }
    // Com "lyrics", o YouTube traz vídeos com a letra (o título deles diz a música).
    if let Some(c) = consultas.first() { buscas.push(Busca::YouTube(format!("{c} lyrics"))); }
    // Inglês escrito como se fala em português: a grafia inglesa entra como mais uma frase.
    let mut frases: Vec<String> = frases.to_vec();
    let inglesas: Vec<String> = frases.iter().filter_map(|f| m::ingles_pela_pronuncia(f)).collect();
    for f in inglesas { for c in m::consultas_da_frase(&f) { buscas.push(Busca::Letras(c.clone())); if !consultas.contains(&c) { consultas.push(c); } } buscas.push(Busca::YouTube(f.clone())); frases.push(f); }
    let frases = &frases[..];
    // Grafia simplificada (sem acentos, "dj" → "j") no YouTube e nas letras.
    if let Some(f) = frases.first() {
        let simples = m::simplificar(f);
        if simples != fold(f).split_whitespace().collect::<Vec<_>>().join(" ") { buscas.push(Busca::YouTube(simples.clone())); buscas.push(Busca::Letras(simples)); }
    }
    // A Brave gasta o crédito da chave da pessoa: uma busca só, a da frase inteira.
    if chave.is_some() { if let Some(c) = consultas.first() { buscas.push(Busca::Brave(c.clone())); } }
    let mut motores: Mapa<&'static str, (usize, usize, usize, Option<String>)> = Mapa::new();
    let futuros: Vec<_> = buscas.into_iter().map(|b| fazer_busca(client, chave, b, token)).collect();
    let resultados: Vec<(&'static str, Result<Vec<Candidata>, String>)> = futures_util::stream::iter(futuros).buffer_unordered(4).collect().await;
    let mut todas = Vec::new();
    for (nome, r) in resultados {
        if nome.is_empty() { continue; }
        let e = motores.entry(nome).or_default();
        match r { Ok(l) => { e.0 += 1; e.2 += l.len(); todas.extend(l); } Err(erro) => { e.1 += 1; e.3 = Some(erro); } }
    }
    let motores: Vec<Value> = motores.into_iter().map(|(n, (ok, falhas, itens, erro))| json!({"motor":n,"ok":ok,"falhas":falhas,"itens":itens,"erro":if ok == 0 { erro } else { None }})).collect();
    let _ = events.send(json!({"type":"motores","lista":motores}));
    todas.append(&mut extras);
    let candidatas = m::juntar(todas);

    // Pré-seleção: o trecho que a fonte destacou e quantas buscas trouxeram a música.
    let mut pre: Vec<(f64, Candidata)> = candidatas.into_iter().map(|c| {
        let trecho = Letra::nova(&c.trecho.replace(" / ", "\n"));
        let rapido = frases.iter().filter_map(|f| m::lembrar(f, &trecho)).map(|(n, _)| n).fold(0.0, f64::max);
        let shazam = c.fontes.iter().any(|f| f == "Shazam");
        (if shazam { 10.0 } else { rapido + 0.08 * c.vezes.max(1).min(5) as f64 + 0.02 * ((c.visitas as f64) + 1.0).log10() }, c)
    }).collect();
    pre.sort_by(|a, b| b.0.total_cmp(&a.0));
    // As 16 melhores e, de cada fonte sem trecho destacado (YouTube, Brave), as 3 primeiras.
    let mut escolhidas: Vec<(f64, Candidata)> = Vec::new();
    let mut por_fonte: Mapa<String, usize> = Mapa::new();
    for (i, (n, c)) in pre.into_iter().enumerate() {
        let fonte = c.fontes.first().cloned().unwrap_or_default();
        let vez = por_fonte.entry(fonte.clone()).or_default();
        *vez += 1;
        if i < 16 || (fonte != "Genius" && *vez <= 3) { escolhidas.push((n, c)); }
        if escolhidas.len() >= 24 { break; }
    }
    let pre = escolhidas;

    let _ = events.send(json!({"type":"fase","texto":format!("Lendo a letra de {} músicas…", pre.len())}));
    let futuros: Vec<_> = pre.into_iter().map(|(_, c)| { let pronta = letras_extras.get(&c.chave()).cloned(); ler_letra(client, c, pronta, token) }).collect();
    let com_letra: Vec<(Candidata, Option<String>)> = futures_util::stream::iter(futuros).buffer_unordered(6).collect().await;

    let mut achadas: Vec<(f64, Achada)> = com_letra.into_iter().filter_map(|(c, letra)| {
        let tem_letra = letra.is_some();
        let l = Letra::nova(&letra.unwrap_or_else(|| c.trecho.clone()));
        let mut melhor: Option<(f64, Vec<Lembrado>)> = None;
        for f in frases {
            if let Some((n, lem)) = m::lembrar(f, &l) { if melhor.as_ref().is_none_or(|x| n > x.0) { melhor = Some((n, lem)); } }
        }
        let shazam = c.fontes.iter().any(|f| f == "Shazam");
        let (nota, lembrados) = melhor.unwrap_or((0.0, Vec::new()));
        // Sem a letra completa, o trecho destacado vale um pouco menos.
        let nota = if tem_letra { nota } else { nota * 0.9 };
        // O trecho lembrado é o título (refrão) ou o pedido descreve a música pelo nome dela ou do
        // artista: vale como nota e, entre músicas que encaixam igual, desempata.
        let pelo_titulo = frases.iter().map(|f| m::nota_titulo(&m::palavras_chave(f), &c.titulo, &c.artista)).fold(0.0, f64::max);
        // Achada só pelo título: a letra não tem o trecho, então não há trecho lembrado para mostrar.
        let lembrados = if nota < 0.5 && pelo_titulo > nota { Vec::new() } else { lembrados };
        let nota = if titulos { nota.max(pelo_titulo) } else { nota };
        let final_ = if shazam { 10.0 } else { nota + 0.01 * c.vezes.max(1).min(5) as f64 + 0.1 * pelo_titulo };
        if !shazam && nota < 0.3 { return None; }
        Some((final_, Achada {
            titulo: c.titulo, artista: c.artista, pontos: if shazam { 100 } else { (nota * 100.0).round().min(99.0) as u32 }, fontes: c.fontes, lembrados,
            genius: c.genius, capa: c.capa, ano: c.ano, shazam: None, youtube: None, deezer: None, letra: tem_letra,
            versoes: Vec::new(), visitas: c.visitas, visualizacoes: c.visualizacoes, ordem: final_,
        }))
    }).collect();
    achadas.sort_by(|a, b| b.0.total_cmp(&a.0));
    if std::env::var("AYLA_MUSICA_DEPURAR").is_ok() {
        for (n, a) in &achadas { eprintln!("CANDIDATA {n:.3} {} – {} {:?} visitas={}", a.titulo, a.artista, a.fontes, a.visitas); }
    }
    let achadas: Vec<Achada> = achadas.into_iter().map(|(_, a)| a).collect();
    // Versões da mesma música ficam juntas: na frente a reconhecida pelo Shazam ou a mais ouvida
    // (popularidade no Deezer, visitas na Genius, quantas buscas a trouxeram).
    let mut achadas = juntar_versoes(client, achadas, frases, token).await;
    // Abaixo de 50% nunca; fracas (< 55%) só quando não há três boas; nada bom: as 3 mais próximas.
    achadas.retain(|a| a.pontos >= 50 || a.fontes.iter().any(|f| f == "Shazam"));
    let boas = achadas.iter().filter(|a| a.pontos >= 55).count();
    achadas.retain(|a| boas < 3 || a.pontos >= 55);
    if achadas.iter().all(|a| a.pontos < 60) { achadas.truncate(3); }
    achadas.truncate(8);
    for a in &mut achadas { a.titulo = m::titulo_limpo(&a.titulo); }

    // Para ouvir: vídeo no YouTube e prévia no Deezer das primeiras.
    let _ = events.send(json!({"type":"fase","texto":"Procurando onde ouvir…"}));
    let futuros: Vec<_> = achadas.iter().take(6).map(|a| onde_ouvir(client, a.titulo.clone(), a.artista.clone(), a.deezer.is_none(), token)).collect();
    let extras: Vec<(Option<m::Video>, Option<m::Deezer>)> = futures_util::stream::iter(futuros).buffered(4).collect().await;
    for (a, (v, d)) in achadas.iter_mut().zip(extras) {
        a.youtube = v;
        if a.deezer.is_none() { a.deezer = d; }
        if a.capa.is_none() { a.capa = a.deezer.as_ref().and_then(|d| d.capa.clone()); }
    }
    (achadas, consultas, motores)
}

/// Popularidade de 0 a 1 (visitas na Genius: mil → 0, dez milhões → 1; ranking do Deezer: cem
/// mil, o piso das faixas novas → 0, um milhão → 1; visualizações no YouTube: cem mil → 0, cem
/// milhões → 1; vale o maior).
fn popular(visitas: u64, deezer: u64, visualizacoes: u64) -> f64 {
    let g = ((visitas as f64 + 1.0).log10() - 3.0) / 4.0;
    let d = (deezer as f64 + 1.0).log10() - 5.0;
    let y = ((visualizacoes as f64 + 1.0).log10() - 5.0) / 3.0;
    g.max(d).max(y).clamp(0.0, 1.0)
}

/// Peso da popularidade na ordem: entre músicas que encaixam quase igual, a conhecida primeiro.
const PESO_POPULAR: f64 = 0.3;

/// Junta as versões de cada música (mesmo título) numa só. A popularidade desempata: a original
/// conhecida vem antes de paródias e listas de "letras ouvidas errado" que repetem a frase, e a
/// versão mais ouvida representa a música (com as outras em `versoes`).
async fn juntar_versoes(client: &reqwest::Client, achadas: Vec<Achada>, frases: &[String], token: &CancellationToken) -> Vec<Achada> {
    let mut grupos: Vec<Vec<Achada>> = Vec::new();
    for a in achadas {
        let (t, ar) = (m::titulo_base(&a.titulo), m::artista_base(&a.artista));
        // Mesma música: mesmo título, ou título e artista trocados (títulos de vídeo "Música - Artista").
        let mesma = |g: &Vec<Achada>| { let (gt, ga) = (m::titulo_base(&g[0].titulo), m::artista_base(&g[0].artista)); gt == t || (gt == ar && ga == t) };
        match grupos.iter_mut().find(|g| mesma(g)) { Some(g) => g.push(a), None => grupos.push(vec![a]) }
    }
    // Versões em orientações opostas ("Queen – Bohemian Rhapsody" e "Bohemian Rhapsody – Queen"):
    // vale a da maioria (Genius e Deezer escrevem certo); as outras são desviradas.
    for g in &mut grupos {
        let chave = |a: &Achada| (m::titulo_base(&a.titulo), m::artista_base(&a.artista));
        let orientacoes: Vec<(String, String)> = g.iter().map(chave).collect();
        let votos = |t: &str, a: &str| orientacoes.iter().filter(|(x, y)| x == t && y == a).count();
        for a in g.iter_mut() {
            let (t, ar) = chave(a);
            if votos(&ar, &t) > votos(&t, &ar) { let (nt, na) = (a.artista.clone(), a.titulo.clone()); a.titulo = nt; a.artista = na; }
        }
        // O título do grupo (usado no Deezer) é o da maioria.
        g.sort_by_key(|a| std::cmp::Reverse(votos(&m::titulo_base(&a.titulo), &m::artista_base(&a.artista))));
    }
    grupos.truncate(20);
    // Popularidade no Deezer só de quem tem chance (nota de 0,5 ou mais).
    let futuros: Vec<_> = grupos.iter().map(|g| no_deezer(client, (!token.is_cancelled() && g.iter().any(|a| a.ordem >= 0.5)).then(|| g[0].titulo.clone()))).collect();
    let deezers: Vec<Mapa<String, m::Deezer>> = futures_util::stream::iter(futuros).buffered(5).collect().await;
    // Só regravações pouco ouvidas entre as candidatas e uma gravação bem mais ouvida no Deezer com
    // o mesmo título: se a letra dela também encaixa (é a mesma música, não outra de mesmo nome),
    // ela representa a música.
    let topos: Vec<Option<(m::Deezer, f64)>> = grupos.iter().zip(&deezers).map(|(g, dz)| {
        let topo = dz.values().max_by_key(|d| d.popularidade)?;
        let pop_grupo = g.iter().map(|x| popular(x.visitas, dz.get(&m::artista_base(&x.artista)).map_or(0, |d| d.popularidade), x.visualizacoes)).fold(0.0, f64::max);
        let ja = g.iter().any(|o| m::artista_base(&o.artista) == m::artista_base(&topo.artista));
        (!ja && pop_grupo < 0.3 && popular(0, topo.popularidade, 0) >= 0.7 && g.iter().any(|a| a.pontos >= 60)).then(|| (topo.clone(), 0.0))
    }).collect();
    let futuros: Vec<_> = grupos.iter().zip(topos).map(|(g, t)| conferir_topo(client, g[0].titulo.clone(), t, frases, token)).collect();
    let topos: Vec<Option<(m::Deezer, f64)>> = futures_util::stream::iter(futuros).buffered(4).collect().await;
    let mut saida: Vec<Achada> = grupos.into_iter().zip(deezers).zip(topos).map(|((mut g, dz), topo)| {
        let pop = |x: &Achada| popular(x.visitas, dz.get(&m::artista_base(&x.artista)).map_or(0, |d| d.popularidade), x.visualizacoes);
        let melhor_nota = g.iter().map(|a| a.pontos).max().unwrap_or(0);
        // Música regravada várias vezes é conhecida: um pouco a mais por versão (até três).
        let regravada = 0.04 * (g.len().saturating_sub(1).min(3)) as f64;
        let ordem = g.iter().map(|a| a.ordem + PESO_POPULAR * pop(a)).fold(f64::MIN, f64::max) + regravada;
        if std::env::var("AYLA_MUSICA_DEPURAR").is_ok() { for a in &g { eprintln!("GRUPO {:.3} {} – {} pop={:.2} ordem={:.3}", ordem, a.titulo, a.artista, pop(a), a.ordem); } }
        // Versões com nota bem menor (letra diferente) não disputam a frente.
        g.sort_by(|a, b| {
            let chave = |x: &Achada| (x.fontes.iter().any(|f| f == "Shazam"), x.pontos + 15 >= melhor_nota, (pop(x) * 1000.0) as u64, x.pontos);
            chave(b).cmp(&chave(a))
        });
        let mut primeira = g.remove(0);
        let mut ordem = ordem;
        if let Some((topo, nota)) = topo {
            if nota * 100.0 + 20.0 >= f64::from(primeira.pontos) {
                g.push(primeira.clone());
                primeira.artista = topo.artista.clone();
                primeira.genius = None;
                primeira.fontes.push("Deezer".into());
                ordem = ordem.max(nota + PESO_POPULAR * popular(0, topo.popularidade, 0) + regravada);
            }
        }
        primeira.ordem = ordem;
        primeira.deezer = dz.get(&m::artista_base(&primeira.artista)).cloned();
        for o in g {
            for f in o.fontes { if !primeira.fontes.contains(&f) { primeira.fontes.push(f); } }
            let invertida = m::titulo_base(&o.titulo) == m::artista_base(&primeira.artista);
            if !invertida && !primeira.versoes.contains(&o.artista) && m::artista_base(&o.artista) != m::artista_base(&primeira.artista) { primeira.versoes.push(o.artista); }
            if primeira.genius.is_none() { primeira.genius = o.genius; }
            if primeira.lembrados.is_empty() { primeira.lembrados = o.lembrados; }
        }
        primeira
    }).collect();
    saida.sort_by(|a, b| b.ordem.total_cmp(&a.ordem));
    saida
}

/// A gravação mais ouvida no Deezer é a mesma música? Nota da letra dela para as frases.
async fn conferir_topo(client: &reqwest::Client, titulo: String, topo: Option<(m::Deezer, f64)>, frases: &[String], token: &CancellationToken) -> Option<(m::Deezer, f64)> {
    let (topo, _) = topo?;
    if token.is_cancelled() { return None; }
    let c = Candidata { titulo, artista: topo.artista.clone(), genius: Some(String::new()), ..Default::default() };
    let (letra, _) = m::letra(client, &c).await?;
    let l = Letra::nova(&letra);
    let nota = frases.iter().filter_map(|f| m::lembrar(f, &l)).map(|(n, _)| n).fold(0.0, f64::max);
    (nota >= 0.5).then_some((topo, nota))
}

/// Gravações de uma música no Deezer, por artista (popularidade, prévia, capa).
async fn no_deezer(client: &reqwest::Client, titulo: Option<String>) -> Mapa<String, m::Deezer> {
    let mut mapa: Mapa<String, m::Deezer> = Mapa::new();
    let Some(t) = titulo else { return mapa };
    // Busca simples (a avançada, `track:"…"`, devolve poucas e perde a original).
    let url = format!("https://api.deezer.com/search?q={}&limit=50", o::encode(&m::titulo_base(&t)));
    let Some(v) = m::deezer_json(client, &url).await else { return mapa };
    for x in v["data"].as_array().into_iter().flatten() {
        if m::titulo_base(x["title"].as_str().unwrap_or_default()) != m::titulo_base(&t) { continue; }
        let d = m::Deezer { previa: x["preview"].as_str().filter(|s| !s.is_empty()).map(str::to_string), capa: x["album"]["cover_medium"].as_str().map(str::to_string),
            link: x["link"].as_str().map(str::to_string), popularidade: x["rank"].as_u64().unwrap_or(0), artista: x["artist"]["name"].as_str().unwrap_or_default().to_string() };
        let k = m::artista_base(x["artist"]["name"].as_str().unwrap_or_default());
        if mapa.get(&k).is_none_or(|e| e.popularidade < d.popularidade) { mapa.insert(k, d); }
    }
    mapa
}

enum Busca { Letras(String), Titulos(String), YouTube(String), Brave(String), Deezer(String) }

async fn fazer_busca(client: &reqwest::Client, chave: Option<&str>, b: Busca, token: &CancellationToken) -> (&'static str, Result<Vec<Candidata>, String>) {
    if token.is_cancelled() { return ("", Err("interrompida".to_string())); }
    match b {
        Busca::Letras(c) => ("Genius (letras)", m::genius_busca(client, &c).await),
        Busca::Titulos(c) => ("Genius (títulos)", m::genius_musicas(client, &c).await),
        Busca::YouTube(c) => ("YouTube", m::youtube(client, &c).await.map(|v| v.iter().take(8).enumerate().filter_map(|(i, v)| m::musica_do_video(v).map(|(t, a)| Candidata { titulo: t, artista: a, fontes: vec!["YouTube".into()], posicao: i, vezes: 1, visualizacoes: v.visualizacoes, ..Default::default() })).collect())),
        Busca::Brave(c) => ("Brave", m::brave_letras(client, chave.unwrap_or_default(), &c).await),
        Busca::Deezer(c) => ("Deezer", m::deezer_musicas(client, &c).await),
    }
}

async fn ler_letra(client: &reqwest::Client, mut c: Candidata, pronta: Option<String>, token: &CancellationToken) -> (Candidata, Option<String>) {
    if token.is_cancelled() { return (c, None); }
    if pronta.is_some() { return (c, pronta); }
    // Título de vídeo "Música - Artista": o Deezer diz qual lado é o título.
    if c.genius.is_none() && c.fontes.iter().all(|f| f == "YouTube") {
        let inv = m::invertida(client, &c.titulo, &c.artista).await;
        if std::env::var("AYLA_MUSICA_DEPURAR").is_ok() { eprintln!("INVERTIDA {:?} {} – {}", inv, c.titulo, c.artista); }
        if inv == Some(true) { std::mem::swap(&mut c.titulo, &mut c.artista); }
    }
    match m::letra(client, &c).await {
        Some((l, certo)) => { if let Some((t, a)) = certo { c.titulo = t; c.artista = a; } (c, Some(l)) }
        None => (c, None),
    }
}

async fn onde_ouvir(client: &reqwest::Client, t: String, a: String, deezer: bool, token: &CancellationToken) -> (Option<m::Video>, Option<m::Deezer>) {
    if token.is_cancelled() { return (None, None); }
    let consulta = format!("{a} {}", m::titulo_base(&t));
    let (v, d) = tokio::join!(m::youtube(client, &consulta), async { if deezer { m::deezer_busca(client, &t, &a).await } else { None } });
    (v.ok().and_then(|l| l.into_iter().next()), d)
}

async fn tentar_shazam(client: &reqwest::Client, inicio: usize, a: sz::Assinatura, token: &CancellationToken) -> (usize, Result<Option<Reconhecida>, String>) {
    if token.is_cancelled() { return (inicio, Err("interrompida".to_string())); }
    (inicio, sz::reconhecer(client, &a).await)
}

const PALPITE: &str = "Você reconhece músicas conhecidas. Recebe transcrições automáticas, cheias de erros, de alguém cantando (às vezes com sotaque, \
às vezes uma língua transcrita como outra) ou um trecho de letra lembrado errado. Diga as músicas conhecidas que isso parece, da mais provável para a menos, \
cada uma com a frase da letra ORIGINAL que soa parecida (copiada da letra de verdade, não da transcrição). Até 4. Responda só o JSON.";

#[derive(Deserialize)]
struct Palpite { titulo: String, artista: String, letra: String }

/// Palpites de um modelo local para transcrições que não acharam nada bom, conferidos na letra
/// real (LRCLIB): a frase citada tem de estar lá; a nota é a do encaixe com o que a pessoa cantou.
async fn palpites(state: &Core, prefs: &Preferences, client: &reqwest::Client, frases: &[String], events: &Channel<Value>, token: &CancellationToken) -> Vec<Achada> {
    let Some(modelo) = state.models().ok().and_then(|m| models::choose(&m, Capability::Text, state.budget(prefs), prefs.context_tokens, None).ok()) else { return Vec::new() };
    let _ = events.send(json!({"type":"fase","texto":"Pedindo palpites ao modelo deste computador…"}));
    let texto = frases.iter().take(6).enumerate().map(|(i, f)| format!("{}. {}", i + 1, f.chars().take(300).collect::<String>())).collect::<Vec<_>>().join("\n");
    let mensagens = vec![json!({"role":"system","content":PALPITE}), json!({"role":"user","content":format!("Transcrições ou trecho:\n{texto}")})];
    let esquema = json!({"type":"object","properties":{"palpites":{"type":"array","items":{"type":"object","properties":{"titulo":{"type":"string"},"artista":{"type":"string"},"letra":{"type":"string"}},"required":["titulo","artista","letra"]}}},"required":["palpites"]});
    let Ok(_gate) = state.take_gate(token, || {}).await else { return Vec::new() };
    let Ok(Ok(bruto)) = tokio::time::timeout(Duration::from_secs(90), state.runtime.complete_json_sized(&modelo, prefs, mensagens, esquema, 500, 0.2, token)).await else { return Vec::new() };
    drop(_gate);
    let lista: Vec<Palpite> = serde_json::from_str::<Value>(&bruto).ok().and_then(|v| serde_json::from_value(v["palpites"].clone()).ok()).unwrap_or_default();
    if std::env::var("AYLA_MUSICA_DEPURAR").is_ok() { eprintln!("PALPITES {bruto}"); }
    let futuros: Vec<_> = lista.into_iter().take(4).map(|p| conferir_palpite(client, p, frases, token)).collect();
    futures_util::stream::iter(futuros).buffered(4).collect::<Vec<_>>().await.into_iter().flatten().collect()
}

async fn conferir_palpite(client: &reqwest::Client, p: Palpite, frases: &[String], token: &CancellationToken) -> Option<Achada> {
    if token.is_cancelled() { return None; }
    let c = Candidata { titulo: p.titulo, artista: p.artista, genius: Some(String::new()), ..Default::default() };
    let (letra, _) = m::letra(client, &c).await?;
    let l = Letra::nova(&letra);
    // A frase que a IA citou está na letra de verdade?
    let (conf, lembrados) = m::lembrar(&p.letra, &l)?;
    if conf < 0.75 { return None; }
    let nota = frases.iter().filter_map(|f| m::lembrar(f, &l)).map(|(n, _)| n).fold(0.0, f64::max);
    Some(Achada { titulo: c.titulo, artista: c.artista, pontos: (nota * 100.0).round() as u32, fontes: vec!["Palpite da IA local".into()], lembrados, genius: None, capa: None, ano: None,
        shazam: None, youtube: None, deezer: None, letra: true, versoes: Vec::new(), visitas: 0, visualizacoes: 0, ordem: nota })
}

/// Áudio da tela (WAV em base64) ou de um arquivo: vira WAV mono 16 kHz na pasta de trabalho.
async fn preparar_audio(state: &Core, audio: Option<String>, arquivo: Option<String>, pasta: &std::path::Path, token: &CancellationToken) -> Result<std::path::PathBuf, String> {
    fs::create_dir_all(pasta).map_err(|_| "Não foi possível preparar o áudio")?;
    let saida = pasta.join("audio.wav");
    if let Some(a) = audio {
        let bruto = pasta.join("gravacao.wav");
        fs::write(&bruto, base64::engine::general_purpose::STANDARD.decode(a).map_err(|_| "Áudio inválido")?).map_err(|_| "Não foi possível preparar o áudio")?;
        let s = saida.clone();
        tauri::async_runtime::spawn_blocking(move || normalize_wav(&bruto, &s)).await.map_err(|_| "Falha ao preparar o áudio")??;
        return Ok(saida);
    }
    let origem = std::path::PathBuf::from(arquivo.ok_or("Grave ou escolha um áudio")?);
    if !origem.is_file() { return Err("Arquivo de áudio não encontrado".into()); }
    match state.runtime.tool("ffmpeg", "ffmpeg") {
        Some(ffmpeg) => {
            let mut c = std::process::Command::new(ffmpeg);
            // Só arquivos locais: uma playlist (.m3u8, concat) não faz o ffmpeg buscar endereços na rede.
            c.args(["-nostdin", "-y", "-loglevel", "error", "-protocol_whitelist", "file", "-t", "600", "-i"]).arg(&origem).args(["-vn", "-ac", "1", "-ar", "16000", "-sample_fmt", "s16"]).arg(&saida);
            let (ok, erro) = crate::core::runtime::run_tool(c, token, Duration::from_secs(120)).await?;
            if !ok || !saida.is_file() { return Err(format!("Não deu para ler este áudio{}", if erro.trim().is_empty() { String::new() } else { format!(": {}", erro.lines().last().unwrap_or_default()) })); }
        }
        None => {
            if !origem.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) { return Err("Para ler MP3, M4A e outros formatos, baixe o FFmpeg em Configurações › Opções avançadas; WAV funciona sem ele".into()); }
            let s = saida.clone();
            tauri::async_runtime::spawn_blocking(move || normalize_wav(&origem, &s)).await.map_err(|_| "Falha ao preparar o áudio")??;
        }
    }
    Ok(saida)
}

/// Tenta o Shazam em trechos de 10 s espalhados pela gravação inteira (dois por vez), até achar.
async fn shazam(client: &reqwest::Client, amostras: &[i16], events: &Channel<Value>, token: &CancellationToken) -> (Option<Reconhecida>, usize, Option<String>) {
    if amostras.len() < sz::TAXA as usize * 3 { return (None, 0, Some("gravação curta demais para o Shazam (menos de 3 s)".into())); }
    let trechos = sz::trechos(amostras, 10, 8);
    let total = trechos.len();
    let _ = events.send(json!({"type":"fase","texto":format!("Perguntando ao Shazam ({total} trechos da gravação)…")}));
    let mut tentados = 0;
    let mut erro = None;
    // Trecho quase em silêncio (poucos picos) não vale a pergunta.
    let futuros: Vec<_> = trechos.into_iter().map(|(inicio, t)| (inicio, sz::assinatura(t))).filter(|(_, a)| a.picos() >= 30).map(|(inicio, a)| tentar_shazam(client, inicio, a, token)).collect();
    let mut fila = futures_util::stream::iter(futuros).buffered(2);
    while let Some((inicio, r)) = fila.next().await {
        tentados += 1;
        match r {
            Ok(Some(mut rec)) => { rec.deslocamento_s = Some(inicio as f64 / f64::from(sz::TAXA)); return (Some(rec), tentados, None); }
            Ok(None) => {}
            Err(e) => { if e.contains("limitou") { return (None, tentados, Some(e)); } erro = Some(e); }
        }
    }
    (None, tentados, erro)
}

/// As leituras do whisper.cpp, uma de cada vez (cada uma usa todos os núcleos); para quando o
/// tempo acaba. Leituras iguais não se repetem.
async fn transcrever(state: &Core, prefs: &Preferences, wav: &std::path::Path, pasta: &std::path::Path, achou: &std::sync::atomic::AtomicBool, events: &Channel<Value>, token: &CancellationToken) -> (Vec<Transcricao>, Option<String>) {
    let principal = state.transcriber(prefs, false).ok();
    let rapido = state.transcriber(prefs, true).ok().filter(|r| principal.as_ref().is_none_or(|p| p.path != r.path));
    let Some(principal) = principal else { return (Vec::new(), Some("Sem transcrição neste computador: ative a voz em Configurações para buscar também pela letra cantada.".into())) };
    let _voz = state.voice_gate.lock().await;
    let mut lista: Vec<Transcricao> = Vec::new();
    let mut ditas: Vec<String> = Vec::new();
    let inicio = Instant::now();
    for (n, l) in LEITURAS.iter().enumerate() {
        if token.is_cancelled() || inicio.elapsed() > Duration::from_secs(150) { break; }
        // O Shazam já reconheceu: uma leitura basta (para mostrar o trecho que a pessoa cantou).
        if !lista.is_empty() && achou.load(std::sync::atomic::Ordering::Relaxed) { break; }
        let modelo = if l.rapido { match &rapido { Some(r) => r, None => continue } } else { &principal };
        // A leitura em espanhol só quando o idioma detectado foi espanhol.
        if l.lingua == "es" && !lista.first().is_some_and(|t| t.leitura.contains("espanhol")) { continue; }
        let _ = events.send(json!({"type":"fase","texto":format!("Transcrevendo neste computador ({} de {})…", n + 1, LEITURAS.len() - 1)}));
        let saida = pasta.join(format!("leitura-{n}"));
        let extra: Vec<String> = l.extra.iter().map(|s| s.to_string()).collect();
        let t0 = Instant::now();
        if state.runtime.transcribe_with(modelo, wav, &saida, l.lingua, &extra, token).await.is_err() { continue; }
        let texto = limpar_transcricao(&fs::read_to_string(saida.with_extension("txt")).unwrap_or_default());
        if texto.split_whitespace().count() < 2 || ditas.contains(&fold(&texto)) { continue; }
        ditas.push(fold(&texto));
        let mut leitura = l.nome.to_string();
        if l.lingua == "auto" && n == 0 { if let Some(lg) = lingua_provavel(&texto) { leitura = format!("idioma detectado ({lg})"); } }
        let t = Transcricao { leitura, texto, ms: t0.elapsed().as_millis() as u64 };
        let _ = events.send(json!({"type":"transcricao","transcricao":t}));
        lista.push(t);
    }
    let aviso = lista.is_empty().then(|| "Não deu para entender palavras na gravação: cante ou fale um trecho da letra (cantarolar sem letra só o Shazam reconhece, e só a gravação original).".to_string());
    (lista, aviso)
}

/// Idioma provável de um texto pelas palavras mais comuns (só para o rótulo e a leitura em espanhol).
pub fn lingua_provavel(texto: &str) -> Option<&'static str> {
    let ws = m::palavras(texto);
    let conta = |l: &[&str]| ws.iter().filter(|w| l.contains(&w.as_str())).count();
    let pt = conta(&["que", "nao", "eu", "voce", "meu", "minha", "pra", "com", "uma", "amor", "vou", "mais", "isso", "tudo", "ela", "ele", "seu", "sua"]);
    let en = conta(&["the", "and", "you", "i", "me", "my", "is", "it", "to", "your", "love", "of", "in", "that", "we", "don", "can"]);
    let es = conta(&["que", "el", "la", "yo", "tu", "mi", "con", "corazon", "quiero", "y", "los", "las", "una", "porque", "pero", "como", "si"]);
    let maior = pt.max(en).max(es);
    if maior == 0 { None } else if en == maior { Some("inglês") } else if pt == maior { Some("português") } else { Some("espanhol") }
}

/// Busca de música: `texto` (trecho da letra ou descrição) e/ou áudio (`audio`, WAV em base64
/// gravado na tela, ou `arquivo`, um áudio do computador).
#[tauri::command]
pub async fn odin_musica(state: tauri::State<'_, Core>, request_id: String, texto: Option<String>, audio: Option<String>, arquivo: Option<String>, events: Channel<Value>) -> Result<Value, String> {
    let texto = texto.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    if texto.is_none() && audio.is_none() && arquivo.is_none() { return Err("Escreva um trecho da letra ou grave a música".into()); }
    if texto.as_ref().is_some_and(|t| t.chars().count() > 2000) { return Err("Escreva até 2.000 caracteres".into()); }
    if audio.as_ref().is_some_and(|a| a.len() > 40 * 1024 * 1024) { return Err("Gravação grande demais (até 10 minutos)".into()); }
    let token = state.job(&request_id)?;
    let pasta = state.root.join("work").join(store::id());
    let r = buscar(&state, texto, audio, arquivo, &pasta, &events, &token).await;
    let _ = fs::remove_dir_all(&pasta);
    state.finish(&request_id);
    r
}

async fn buscar(state: &Core, texto: Option<String>, audio: Option<String>, arquivo: Option<String>, pasta: &std::path::Path, events: &Channel<Value>, token: &CancellationToken) -> Result<Value, String> {
    let relogio = o::Relogio::default();
    let prefs = state.prefs()?;
    let client = m::cliente()?;
    // Testes automáticos não gastam o crédito da chave da Brave da pessoa.
    let chave = state.vault_get(Motor::CHAVE_BRAVE).filter(|_| std::env::var("AYLA_SEM_BRAVE").is_err());
    let mut avisos: Vec<String> = Vec::new();
    let mut frases: Vec<String> = Vec::new();
    if let Some(t) = &texto { frases.push(m::limpar_pedido(t)); }
    let com_audio = audio.is_some() || arquivo.is_some();
    let nome_arquivo = arquivo.as_ref().and_then(|a| std::path::Path::new(a).file_name()).map(|n| n.to_string_lossy().into_owned());
    let (mut reconhecida, mut transcricoes, mut duracao_s, mut shazam_info) = (None, Vec::new(), 0.0, json!(null));
    let (mut preparo_ms, mut shazam_ms, mut transcricao_ms) = (0, 0, 0);
    if com_audio {
        let _ = events.send(json!({"type":"fase","texto":"Preparando o áudio…"}));
        let wav = preparar_audio(state, audio, arquivo, pasta, token).await?;
        let amostras = sz::ler_wav(&wav)?;
        duracao_s = amostras.len() as f64 / f64::from(sz::TAXA);
        preparo_ms = relogio.ms();
        // Shazam e transcrições ao mesmo tempo (um usa a rede, o outro a CPU).
        let t0 = Instant::now();
        let achou = std::sync::atomic::AtomicBool::new(false);
        let ((rec, tentados, erro), (lista, aviso)) = tokio::join!(
            async {
                // Testes da transcrição com música real desligam o Shazam.
                if std::env::var("AYLA_SEM_SHAZAM").is_ok() { return (None, 0, None); }
                let r = shazam(&client, &amostras, events, token).await; shazam_ms = t0.elapsed().as_millis() as u64;
                if r.0.is_some() { achou.store(true, std::sync::atomic::Ordering::Relaxed); }
                r
            },
            async { let r = transcrever(state, &prefs, &wav, pasta, &achou, events, token).await; transcricao_ms = t0.elapsed().as_millis() as u64; r });
        shazam_info = json!({"tentados":tentados,"erro":erro});
        if let Some(r) = &rec { let _ = events.send(json!({"type":"shazam","musica":r})); }
        avisos.extend(aviso);
        if let Some(e) = erro.filter(|_| rec.is_none()) { if !e.contains("curta") { avisos.push(format!("Shazam: {e}.")); } }
        reconhecida = rec;
        frases.extend(lista.iter().map(|t| t.texto.clone()));
        transcricoes = lista;
    }
    // Shazam reconheceu: ela entra em primeiro, com a letra que o Shazam mandou (se houver).
    let mut extras = Vec::new();
    let mut letras_extras = Mapa::new();
    if let Some(r) = &reconhecida {
        let c = Candidata { titulo: r.titulo.clone(), artista: r.artista.clone(), trecho: r.letra.join("\n"), capa: r.capa.clone(), ano: r.ano.clone(), fontes: vec!["Shazam".into()], vezes: 5, ..Default::default() };
        if !r.letra.is_empty() { letras_extras.insert(c.chave(), r.letra.join("\n")); }
        extras.push(c);
    }
    let busca_t0 = Instant::now();
    let frases: Vec<String> = frases.into_iter().filter(|f| f.split_whitespace().count() >= 2).collect();
    let (mut achadas, consultas, motores) = if !frases.is_empty() || !extras.is_empty() {
        por_frases(&client, chave.as_deref(), &frases, texto.is_some(), extras, letras_extras, events, token).await
    } else { (Vec::new(), Vec::new(), Vec::new()) };
    // Nada encaixou bem: um modelo local (se houver) dá palpites de músicas que soam parecido;
    // cada palpite só entra se a letra real da música tiver a frase citada.
    let mut palpites_ms = 0;
    if reconhecida.is_none() && !frases.is_empty() && !token.is_cancelled() && achadas.first().is_none_or(|a| a.pontos < ACERTO) {
        let t0 = Instant::now();
        let novas = palpites(state, &prefs, &client, &frases, events, token).await;
        palpites_ms = t0.elapsed().as_millis() as u64;
        if !novas.is_empty() {
            let ja: Vec<String> = achadas.iter().map(|a| m::titulo_base(&a.titulo)).collect();
            let mut novas: Vec<Achada> = novas.into_iter().filter(|n| !ja.contains(&m::titulo_base(&n.titulo))).collect();
            let futuros: Vec<_> = novas.iter().map(|a| onde_ouvir(&client, a.titulo.clone(), a.artista.clone(), true, token)).collect();
            let extras: Vec<(Option<m::Video>, Option<m::Deezer>)> = futures_util::stream::iter(futuros).buffered(3).collect().await;
            for (a, (v, d)) in novas.iter_mut().zip(extras) { a.youtube = v; if a.capa.is_none() { a.capa = d.as_ref().and_then(|d| d.capa.clone()); } a.deezer = d; }
            // Antes das fracas, depois das que encaixaram bem.
            let fortes = achadas.iter().take_while(|a| a.pontos >= ACERTO).count();
            for (i, n) in novas.into_iter().enumerate() { achadas.insert(fortes + i, n); }
            achadas.truncate(8);
        }
    }
    let busca_ms = busca_t0.elapsed().as_millis() as u64;
    if let (Some(r), Some(a)) = (&reconhecida, achadas.first_mut()) {
        if a.fontes.iter().any(|f| f == "Shazam") { a.shazam = Some(r.url.clone()); }
    }
    // Com o Shazam certo, as outras só se encaixarem quase perfeitamente (até duas).
    if reconhecida.is_some() {
        let mut outras = 0;
        achadas.retain(|a| a.shazam.is_some() || { let fica = a.pontos >= 95 && outras < 2; if fica { outras += 1; } fica });
    }
    if !achadas.is_empty() && achadas.iter().all(|a| a.pontos < 60) && reconhecida.is_none() {
        avisos.push("Nada encaixou bem; estas são as mais próximas. Tente outro trecho, mais palavras ou grave por mais tempo.".into());
    }
    if achadas.is_empty() && !token.is_cancelled() {
        avisos.push(if com_audio && transcricoes.is_empty() { "Nenhuma música encontrada.".into() } else { "Nenhuma música encaixou bem. Tente outro trecho da letra, mais palavras ou grave cantando por mais tempo.".into() });
    }
    // Acertou (Shazam ou encaixe de 70% ou mais): a busca leva o nome da música.
    let titulo = match (achadas.first().and_then(nome_da_musica), &texto, &nome_arquivo) {
        (Some(nome), _, _) => nome,
        (None, Some(t), _) => titulo_de(t),
        (None, None, Some(n)) => titulo_de(n),
        _ => format!("Gravação de {}:{:02}", duracao_s as u64 / 60, duracao_s as u64 % 60),
    };
    let interrompida = token.is_cancelled();
    let item = json!({"id":novo_id("musica"),"tipo":"musica","titulo":titulo,"criada":store::now(),
        "estado":if interrompida { "interrompida" } else if achadas.is_empty() { "sem_relatorio" } else { "pronta" },
        "pergunta":texto,"audio":com_audio,"arquivo":nome_arquivo,"duracao_s":(duracao_s * 10.0).round() / 10.0,"shazam":reconhecida,"transcricoes":transcricoes,
        "resultados":achadas,"consultas":consultas,"avisos":avisos,
        "medidas":{"total_ms":relogio.ms(),"palpites_ms":palpites_ms,"preparo_ms":preparo_ms,"shazam_ms":shazam_ms,"transcricao_ms":transcricao_ms,"busca_ms":busca_ms,"motores":motores,"shazam_trechos":shazam_info}});
    guardar(state, &item)?;
    let _ = events.send(json!({"type":"fase","texto":"Pronto"}));
    Ok(item)
}

/// Escolher um arquivo de áudio (ou vídeo) do computador.
#[tauri::command]
pub async fn odin_escolher_audio(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let p = crate::seletor::Pedido::arquivo().titulo("Escolher áudio").filtro("Áudio", &["mp3", "m4a", "aac", "ogg", "opus", "oga", "flac", "wav", "webm", "mp4", "mkv", "mov", "wma", "aiff", "aif"]);
    Ok(crate::seletor::um(&app, p).await?.map(|p| p.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcricao_sem_marcacoes_nem_frases_inventadas() {
        assert_eq!(limpar_transcricao("[Música] Is this the real life ♪ (aplausos) is this just fantasy"), "Is this the real life is this just fantasy");
        assert_eq!(limpar_transcricao("Eu sei que vou te amar Legendas pela comunidade Amara.org"), "Eu sei que vou te amar");
        assert_eq!(limpar_transcricao("[Music] (humming)"), "");
        assert_eq!(limpar_transcricao("Música"), "");
        assert_eq!(limpar_transcricao("*risos* tudo bem"), "tudo bem");
        assert_eq!(limpar_transcricao("BOOM BOOM BOOM LA LA LA LA LA BOOM BOOM"), "");
        assert_eq!(limpar_transcricao("na na na hey hey goodbye"), "na na na hey hey goodbye");
    }

    #[test]
    fn busca_leva_o_nome_da_musica_so_quando_acerta() {
        let item = |pontos: u64, shazam: Option<&str>| json!({"resultados":[{"titulo":"Lose Yourself","artista":"Eminem","pontos":pontos,"shazam":shazam}]});
        assert_eq!(nome_guardado(&item(82, None)).as_deref(), Some("Lose Yourself – Eminem"));
        assert_eq!(nome_guardado(&item(70, None)).as_deref(), Some("Lose Yourself – Eminem"));
        assert_eq!(nome_guardado(&item(69, None)), None);
        assert_eq!(nome_guardado(&item(0, Some("https://www.shazam.com/track/1"))).as_deref(), Some("Lose Yourself – Eminem"));
        assert_eq!(nome_guardado(&json!({"resultados":[]})), None);
        assert_eq!(nome_achado("Hino", "", 90, false).as_deref(), Some("Hino"));
    }

    #[test]
    fn idioma_pelas_palavras() {
        assert_eq!(lingua_provavel("I will always love you"), Some("inglês"));
        assert_eq!(lingua_provavel("eu sei que vou te amar"), Some("português"));
        assert_eq!(lingua_provavel("yo te quiero con mi corazon"), Some("espanhol"));
    }

    fn canal() -> (Channel<Value>, Arc<Mutex<Vec<Value>>>) {
        let eventos = Arc::new(Mutex::new(Vec::new()));
        let e = eventos.clone();
        (Channel::new(move |b| { if let tauri::ipc::InvokeResponseBody::Json(s) = b { if let Ok(v) = serde_json::from_str(&s) { e.lock().unwrap().push(v); } } Ok(()) }), eventos)
    }

    /// Perfil temporário; com `AYLA_RUNTIMES` (pasta dos componentes instalados) e
    /// `AYLA_WHISPER_SMALL`/`AYLA_WHISPER_TINY` (modelos), transcreve com eles (só leitura).
    fn perfil(nome: &str) -> (Core, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("{nome}-{}", store::id()));
        fs::create_dir_all(&dir).unwrap();
        if let Ok(r) = std::env::var("AYLA_RUNTIMES") { std::os::unix::fs::symlink(r, dir.join("runtimes")).unwrap(); }
        let core = Core::open(dir.clone()).unwrap();
        for (var, id, catalogo) in [("AYLA_WHISPER_SMALL", "teste-small", "whisper-small"), ("AYLA_WHISPER_TINY", "teste-tiny", PREVIEW_TRANSCRIBER)] {
            let Ok(caminho) = std::env::var(var) else { continue };
            let bytes = fs::metadata(&caminho).unwrap().len();
            let def = json!({"id":id,"name":catalogo,"capability":"transcription","capabilities":["transcription"],"path":caminho,"companion":null,"bytes":bytes,"sha256":"","catalog":catalogo,"memory_bytes":bytes * 2});
            core.store.lock().unwrap().save_model(id, &def.to_string()).unwrap();
        }
        if let Ok(caminho) = std::env::var("AYLA_TEXTO") {
            let bytes = fs::metadata(&caminho).unwrap().len();
            let def = json!({"id":"teste-texto","name":"Modelo de texto de teste","capability":"text","capabilities":["text"],"path":caminho,"companion":null,"bytes":bytes,"sha256":"","catalog":null,"memory_bytes":bytes});
            core.store.lock().unwrap().save_model("teste-texto", &def.to_string()).unwrap();
        }
        (core, dir)
    }

    /// Busca real por texto ou áudio (`AYLA_MUSICA_TEXTO` ou `AYLA_MUSICA_ARQUIVO`).
    #[tokio::test]
    #[ignore = "usa a internet (Genius, LRCLIB, YouTube, Deezer, Shazam)"]
    async fn musica_real() {
        let (core, dir) = perfil("musica-real");
        let (canal, _eventos) = canal();
        let texto = std::env::var("AYLA_MUSICA_TEXTO").ok();
        let arquivo = std::env::var("AYLA_MUSICA_ARQUIVO").ok();
        let pasta = dir.join("work");
        let item = buscar(&core, texto, None, arquivo, &pasta, &canal, &CancellationToken::new()).await.unwrap();
        println!("RESULTADO {}", serde_json::to_string(&item).unwrap());
        core.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    /// Bateria (`AYLA_MUSICA_BATERIA`: arquivo com uma linha por caso, separada por tabulação:
    /// categoria, `texto` ou `arquivo`, entrada e os títulos aceitos separados por `|`). Passa
    /// quando a música certa está entre as 3 primeiras. Imprime cada caso e o resumo.
    #[tokio::test]
    #[ignore = "usa a internet (Genius, LRCLIB, YouTube, Deezer, Shazam)"]
    async fn bateria() {
        let (core, dir) = perfil("musica-bateria");
        let casos = fs::read_to_string(std::env::var("AYLA_MUSICA_BATERIA").unwrap()).unwrap();
        let filtro = std::env::var("AYLA_MUSICA_FILTRO").ok();
        let mut resumo: Mapa<String, (usize, usize)> = Mapa::new();
        for linha in casos.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            let c: Vec<&str> = linha.split('\t').collect();
            if c.len() < 4 { continue; }
            if filtro.as_ref().is_some_and(|f| !c[0].contains(f.as_str()) && !c[2].contains(f.as_str())) { continue; }
            tokio::time::sleep(Duration::from_secs(1)).await;
            let (canal, _) = canal();
            let pasta = dir.join("work").join(store::id());
            let (texto, arquivo) = if c[1] == "texto" { (Some(c[2].to_string()), None) } else { (None, Some(c[2].to_string())) };
            let t0 = Instant::now();
            let item = buscar(&core, texto, None, arquivo, &pasta, &canal, &CancellationToken::new()).await.unwrap_or_else(|e| json!({"resultados":[],"avisos":[e]}));
            let _ = fs::remove_dir_all(&pasta);
            let aceitos: Vec<String> = c[3].split('|').map(|x| m::titulo_base(x)).collect();
            let titulos: Vec<String> = item["resultados"].as_array().into_iter().flatten().map(|r| format!("{} – {} ({})", r["titulo"].as_str().unwrap_or_default(), r["artista"].as_str().unwrap_or_default(), r["pontos"])).collect();
            let posicao = item["resultados"].as_array().into_iter().flatten().position(|r| { let t = m::titulo_base(r["titulo"].as_str().unwrap_or_default()); aceitos.iter().any(|a| t == *a || t.contains(a.as_str())) });
            // "-": nada deve ser achado (cantarolar sem letra).
            let ok = if c[3].trim() == "-" { item["resultados"].as_array().is_none_or(Vec::is_empty) } else { posicao.is_some_and(|p| p < 3) };
            let e = resumo.entry(c[0].to_string()).or_default();
            e.1 += 1;
            if ok { e.0 += 1; }
            let trecho = item["resultados"].as_array().and_then(|l| posicao.and_then(|p| l.get(p))).and_then(|r| r["lembrados"][0]["linhas"].as_array()).map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" / ")).unwrap_or_default();
            let transcricoes: Vec<&str> = item["transcricoes"].as_array().into_iter().flatten().filter_map(|t| t["texto"].as_str()).collect();
            let erros: Vec<String> = item["medidas"]["motores"].as_array().into_iter().flatten().filter(|m| m["falhas"].as_u64().unwrap_or(0) > 0).map(|m| format!("{}: {}", m["motor"].as_str().unwrap_or_default(), m["falhas"])).collect();
            println!("CASO {} [{}] {} → {:?} em {:.1}s | {} | trecho: {} | shazam: {} | transcrições: {:?} | avisos: {} | erros: {:?}", if ok { "OK   " } else { "FALHA" }, c[0], c[2].rsplit('/').next().unwrap_or(c[2]), posicao.map(|p| p + 1),
                t0.elapsed().as_secs_f64(), titulos.iter().take(4).cloned().collect::<Vec<_>>().join(" ; "), trecho, item["shazam"]["titulo"], transcricoes, item["avisos"], erros);
        }
        let (ok, total) = resumo.values().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        for (cat, (o, t)) in &resumo { println!("RESUMO {cat}: {o}/{t}"); }
        println!("RESUMO TOTAL: {ok}/{total}");
        core.shutdown();
        let _ = fs::remove_dir_all(dir);
    }
}
