//! Busca de música pelo trecho da letra (exato, parecido, lembrado errado ou ouvido errado) e
//! escolha do trecho que a pessoa está lembrando. Aqui ficam o texto, a comparação fonética e as
//! fontes na rede; a gravação, o Shazam e as transcrições ficam em `services::musica`.
//!
//! Fontes: Genius (busca dentro das letras, sem chave), LRCLIB (letras completas, aberto),
//! YouTube (vídeo para ouvir e títulos como pista), Deezer (prévia de 30 s e capa) e, com a chave
//! do cofre, a Brave Search.
use super::bases::fold;
use super::odin::{encode, NAVEGADOR, PROGRAMA};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------
// Texto

/// Palavras minúsculas, sem acento nem pontuação.
pub fn palavras(texto: &str) -> Vec<String> {
    fold(&texto.replace(['\'', '’', '`'], "")).split_whitespace().map(str::to_string).collect()
}

/// O que a pessoa escreveu sem as frases de pedido ("a música que diz…", "what's the song that
/// goes…"), aspas e reticências: só o trecho e a descrição.
pub fn limpar_pedido(texto: &str) -> String {
    let mut t = texto.trim().to_string();
    let f = fold(&t.replace(['\'', '’'], ""));
    const INICIOS: &[&str] = &[
        "qual e a musica que fala", "qual e a musica que diz", "qual a musica que fala", "qual a musica que diz", "qual musica fala", "qual musica diz",
        "qual e o nome da musica que fala", "qual e o nome da musica que diz", "qual o nome da musica que fala", "qual o nome da musica que diz", "nome da musica que fala", "nome da musica que diz",
        "musica que fala", "musica que diz", "musica que canta", "musica que tem", "uma musica que fala", "uma musica que diz", "aquela musica que fala", "aquela musica que diz",
        "aquela musica que tem", "a musica que fala", "a musica que diz", "procuro a musica", "estou procurando a musica", "to procurando a musica", "tô procurando a musica",
        "what is the song that goes", "whats the song that goes", "what song goes", "song that goes", "the song that goes", "song that says", "the song that says", "what song says", "song with the lyrics", "song lyrics",
    ];
    for inicio in INICIOS {
        if f.trim_start().starts_with(inicio) {
            // Corta pelo número de palavras do começo (o texto original tem acentos).
            let n = inicio.split_whitespace().count();
            t = t.split_whitespace().skip(n).collect::<Vec<_>>().join(" ");
            break;
        }
    }
    let t = t.trim_matches(|c: char| c == '"' || c == '“' || c == '”' || c == '\'' || c == ':' || c == '?' || c == '…' || c.is_whitespace());
    t.replace("...", " ").replace('…', " ").split_whitespace().map(abreviacao).collect::<Vec<_>>().join(" ")
}

/// Abreviações de mensagem por extenso ("q" → "que", "vc" → "você").
fn abreviacao(palavra: &str) -> &str {
    let nucleo = palavra.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    match nucleo.as_str() {
        "q" | "qe" => "que", "vc" | "vcs" => "você", "pq" | "pq?" => "porque", "tb" | "tbm" => "também", "td" => "tudo", "tds" => "todos",
        "msm" => "mesmo", "n" | "ñ" | "nao" => "não", "eh" => "é", "oq" => "o que", "cmg" => "comigo", "ctg" => "contigo", "mt" | "mto" => "muito",
        "hj" => "hoje", "pra" | "p/" => "pra", "dps" => "depois", "agr" => "agora", "blz" => "beleza", "kd" => "cadê", "fds" => "fim de semana",
        "u" => "you", "ur" => "your", "r" => "are", "luv" => "love", "cuz" | "coz" | "bc" => "because", "gonna" => "gonna", "tho" => "though", "thru" => "through", "ya" => "you", "pls" | "plz" => "please",
        _ => palavra,
    }
}

/// Título sem as marcas de versão (ao vivo, remaster, participação), para juntar versões.
pub fn titulo_base(titulo: &str) -> String {
    let mut t = titulo.to_string();
    for (abre, fecha) in [('(', ')'), ('[', ']')] {
        while let (Some(i), Some(j)) = (t.find(abre), t.find(fecha)) { if j > i { t.replace_range(i..=j, " "); } else { break; } }
    }
    let t = t.split(" - ").next().unwrap_or(&t).to_string();
    let f = fold(&t);
    let f = f.split(" feat ").next().unwrap_or(&f).split(" ft ").next().unwrap_or(&f);
    f.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// O título como está escrito, sem parênteses, colchetes e o que vem depois de " - " ou "|".
pub fn sem_marcas(titulo: &str) -> String {
    let mut t = titulo.to_string();
    for (abre, fecha) in [('(', ')'), ('[', ']')] {
        while let (Some(i), Some(j)) = (t.find(abre), t.find(fecha)) { if j > i { t.replace_range(i..=j, " "); } else { break; } }
    }
    let t = t.split(" - ").next().unwrap_or(&t).split('|').next().unwrap_or(&t).to_string();
    let t = t.split(" ft.").next().unwrap_or(&t).split(" feat.").next().unwrap_or(&t).to_string();
    t.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c: char| c == '"' || c == '\'' || c == '“' || c == '”').to_string()
}

/// O título para mostrar: sem as marcas de vídeo ("(Official Music Video)", "[4K UPGRADE]",
/// "(Lyrics)"), mas com os parênteses que fazem parte do nome ("(I Can't Get No) Satisfaction").
pub fn titulo_limpo(titulo: &str) -> String {
    // Palavras inteiras, ou começos de palavra para as que mudam de forma (legendado, tradução).
    const PALAVRAS: &[&str] = &["official", "oficial", "video", "videoclipe", "clipe", "clip", "lyric", "lyrics", "letra", "audio", "visualizer", "4k", "hd", "hq", "upgrade", "live", "vivo", "mv", "explicit", "version"];
    const COMECOS: &[&str] = &["legendad", "tradu", "karaok", "remaster"];
    let marca = |dentro: &str| fold(dentro).split_whitespace().any(|w| PALAVRAS.contains(&w) || COMECOS.iter().any(|c| w.starts_with(c)));
    let mut t = titulo.to_string();
    for (abre, fecha) in [('(', ')'), ('[', ']')] {
        let mut de = 0;
        while let Some(i) = t[de..].find(abre).map(|i| i + de) {
            let Some(j) = t[i..].find(fecha).map(|j| j + i) else { break };
            if marca(&t[i + 1..j]) { t.replace_range(i..=j, " "); de = i; } else { de = j + 1; }
        }
    }
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim_end_matches([' ', '-', '|']).to_string();
    if t.is_empty() { titulo.trim().to_string() } else { t }
}

pub fn artista_base(artista: &str) -> String {
    let f = fold(artista);
    let f = f.split(" feat ").next().unwrap_or(&f).split(" ft ").next().unwrap_or(&f).split(" & ").next().unwrap_or(&f).split(" e ").next().unwrap_or(&f);
    f.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------------------------
// Fonética: o som aproximado das palavras, igual para português e inglês escritos de qualquer
// jeito ("ai uil ól ueis lóv iú" ≈ "I will always love you"; "kiss this guy" ≈ "kiss the sky").

/// Letras de som (consoantes em classes e todas as vogais como `a`), sem fronteira entre
/// palavras. Cada letra de som guarda o índice da palavra de onde veio.
pub fn fonetica(palavras: &[String]) -> (Vec<u8>, Vec<usize>) {
    let mut sons = Vec::new();
    let mut origem = Vec::new();
    for (i, p) in palavras.iter().enumerate() {
        for c in som_da_palavra(p) {
            if sons.last() == Some(&c) { continue; }
            sons.push(c);
            origem.push(i);
        }
    }
    (sons, origem)
}

fn som_da_palavra(p: &str) -> Vec<u8> {
    let c: Vec<char> = p.chars().filter(|c| c.is_alphanumeric()).collect();
    let mut s = Vec::new();
    let vogal = |x: char| matches!(x, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    let mut i = 0;
    while i < c.len() {
        let x = c[i];
        let prox = c.get(i + 1).copied().unwrap_or(' ');
        let prox2 = c.get(i + 2).copied().unwrap_or(' ');
        let (som, anda): (Option<u8>, usize) = match x {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' => (Some(b'a'), 1),
            'w' => (Some(b'a'), 1),
            'h' => (None, 1),
            'b' => (Some(b'p'), 1),
            'p' if prox == 'h' => (Some(b'f'), 2),
            'p' => (Some(b'p'), 1),
            'v' => (Some(b'f'), 1),
            'f' => (Some(b'f'), 1),
            't' if prox == 'h' => (Some(b't'), 2),
            't' | 'd' => (Some(b't'), 1),
            'c' if prox == 'h' => (Some(b'x'), 2),
            'c' if prox == 'k' => (Some(b'k'), 2),
            'c' if matches!(prox, 'e' | 'i' | 'y') => (Some(b's'), 1),
            'c' | 'k' => (Some(b'k'), 1),
            'q' if prox == 'u' => (Some(b'k'), 2),
            'q' => (Some(b'k'), 1),
            'g' if prox == 'h' => (None, 2),
            'g' if prox == 'u' && matches!(prox2, 'e' | 'i') => (Some(b'k'), 2),
            'g' if matches!(prox, 'e' | 'i') => (Some(b'x'), 1),
            'g' => (Some(b'k'), 1),
            'j' => (Some(b'x'), 1),
            's' if prox == 'h' => (Some(b'x'), 2),
            's' | 'z' => (Some(b's'), 1),
            'x' => (Some(b'x'), 1),
            'l' if prox == 'h' => (Some(b'l'), 2),
            'l' | 'r' => (Some(b'l'), 1),
            'n' if prox == 'h' => (Some(b'n'), 2),
            'm' | 'n' => (Some(b'n'), 1),
            '0'..='9' => (Some(b'a'), 1),
            _ => (None, 1),
        };
        if let Some(som) = som {
            // Vogal inicial não conta muito ("I", "a", "o" quase somem ao cantar), mas fica.
            if !(som == b'a' && s.last() == Some(&b'a')) { s.push(som); }
        }
        let _ = vogal;
        i += anda;
    }
    s
}

/// Parecença entre dois sons: igual 2; parecidos (vogal com semivogal, l/r já juntos) 0; senão -1.
fn par(a: u8, b: u8) -> i32 {
    if a == b { return 2; }
    let grupo = |x: u8| match x { b'p' | b'f' => 1, b't' | b's' => 2, b'k' | b'x' => 3, b'l' | b'n' => 4, _ => 0 };
    // Palatalização do português ("di" → "dji", "ti" → "tchi"): t/x e s/x quase iguais.
    let palatal = matches!((a, b), (b't', b'x') | (b'x', b't') | (b's', b'x') | (b'x', b's'));
    if (grupo(a) != 0 && grupo(a) == grupo(b)) || palatal { 0 } else { -1 }
}

/// Melhor encaixe da consulta inteira num trecho da letra (alinhamento "fitting": a consulta toda,
/// um pedaço qualquer da letra). Devolve de 0 a 1 e o intervalo [início, fim) na letra.
pub fn encaixe(consulta: &[u8], letra: &[u8]) -> (f64, usize, usize) {
    let (m, n) = (consulta.len(), letra.len());
    if m == 0 || n == 0 { return (0.0, 0, 0); }
    const LACUNA: i32 = -2;
    let mut ant = vec![0i32; n + 1];
    let mut ini_ant: Vec<usize> = (0..=n).collect();
    let mut atual = vec![0i32; n + 1];
    let mut ini_atual = vec![0usize; n + 1];
    for i in 1..=m {
        atual[0] = ant[0] + LACUNA;
        ini_atual[0] = 0;
        for j in 1..=n {
            let diag = ant[j - 1] + par(consulta[i - 1], letra[j - 1]);
            let cima = ant[j] + LACUNA;
            let esq = atual[j - 1] + LACUNA;
            let (v, ini) = if diag >= cima && diag >= esq { (diag, ini_ant[j - 1]) } else if cima >= esq { (cima, ini_ant[j]) } else { (esq, ini_atual[j - 1]) };
            atual[j] = v;
            ini_atual[j] = ini;
        }
        std::mem::swap(&mut ant, &mut atual);
        std::mem::swap(&mut ini_ant, &mut ini_atual);
    }
    let (fim, melhor) = (1..=n).map(|j| (j, ant[j])).max_by_key(|&(_, v)| v).unwrap_or((0, 0));
    ((f64::from(melhor) / (2.0 * m as f64)).clamp(0.0, 1.0), ini_ant[fim], fim)
}

// ---------------------------------------------------------------------------------------------
// Letra e trecho lembrado

/// Letra preparada para comparar: linhas, palavras e sons de cada linha.
pub struct Letra { pub linhas: Vec<String>, palavras: Vec<String>, linha_da_palavra: Vec<usize>, sons: Vec<u8>, palavra_do_som: Vec<usize> }

impl Letra {
    pub fn nova(texto: &str) -> Self {
        let linhas: Vec<String> = texto.lines().map(str::trim).filter(|l| !l.is_empty() && !(l.starts_with('[') && l.ends_with(']'))).map(str::to_string).collect();
        let mut palavras_ = Vec::new();
        let mut linha_da_palavra = Vec::new();
        for (i, l) in linhas.iter().enumerate() { for p in palavras(l) { palavras_.push(p); linha_da_palavra.push(i); } }
        let (sons, palavra_do_som) = fonetica(&palavras_);
        Self { linhas, palavras: palavras_, linha_da_palavra, sons, palavra_do_som }
    }
    pub fn vazia(&self) -> bool { self.sons.is_empty() }
}

/// Um trecho da letra que encaixa numa frase lembrada.
#[derive(Clone, Debug, Serialize)]
pub struct Lembrado { pub linhas: Vec<String>, pub frase: String, pub pontos: f64 }

/// Quanto uma frase lembrada encaixa na letra (0 a 1) e onde. Frases longas (uma gravação
/// inteira) vão em janelas de 8 palavras: valem as melhores, em lugares diferentes da letra.
pub fn lembrar(frase: &str, letra: &Letra) -> Option<(f64, Vec<Lembrado>)> {
    let ps: Vec<String> = palavras(frase);
    if ps.is_empty() || letra.vazia() { return None; }
    let janelas: Vec<Vec<String>> = if ps.len() <= 12 { vec![ps.clone()] } else { ps.windows(8).step_by(4).map(<[String]>::to_vec).collect() };
    let mut achados: Vec<(f64, usize, usize, String)> = janelas.iter().filter_map(|j| {
        let (sons, _) = fonetica(j);
        if sons.len() < 4 { return None; }
        let (p, ini, fim) = encaixe(&sons, &letra.sons);
        if fim <= ini { return None; }
        let (pi, pf) = (letra.palavra_do_som[ini.min(letra.palavra_do_som.len() - 1)], letra.palavra_do_som[(fim - 1).min(letra.palavra_do_som.len() - 1)]);
        // Palavras iguais (ou quase) no mesmo lugar valem um pouco mais que só o som.
        let alvo: HashSet<&str> = letra.palavras[pi..=pf].iter().map(String::as_str).collect();
        let iguais = j.iter().filter(|w| w.chars().count() >= 3).filter(|w| alvo.contains(w.as_str()) || alvo.iter().any(|a| quase(a, w))).count();
        let longas = j.iter().filter(|w| w.chars().count() >= 3).count().max(1);
        let pontos = 0.85 * p + 0.15 * (iguais as f64 / longas as f64);
        Some((pontos, pi, pf, j.join(" ")))
    }).collect();
    if achados.is_empty() { return None; }
    achados.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Melhores janelas em linhas diferentes.
    let mut usadas: Vec<(usize, usize)> = Vec::new();
    let mut lembrados = Vec::new();
    for (p, pi, pf, j) in &achados {
        let (li, lf) = (letra.linha_da_palavra[*pi], letra.linha_da_palavra[*pf]);
        if usadas.iter().any(|&(a, b)| li <= b && lf >= a) { continue; }
        usadas.push((li, lf));
        lembrados.push(Lembrado { linhas: letra.linhas[li..=lf.min(li + 5)].to_vec(), frase: j.clone(), pontos: (p * 100.0).round() / 100.0 });
        if lembrados.len() >= 3 { break; }
    }
    // Frase curta: a melhor janela. Longa: a média das três melhores (cantou mais de uma parte).
    let k = if janelas.len() == 1 { 1 } else { 3.min(achados.len()) };
    let nota = achados.iter().take(k).map(|a| a.0).sum::<f64>() / k as f64;
    Some((nota, lembrados))
}

fn quase(a: &str, b: &str) -> bool {
    let n = a.chars().count().max(b.chars().count());
    n >= 5 && a.chars().count().abs_diff(b.chars().count()) <= 1 && super::odin::distancia(a, b) <= 1
}

// ---------------------------------------------------------------------------------------------
// Descrição: nome da música ou do artista no pedido

const VAZIAS: &[&str] = &["a", "o", "as", "os", "um", "uma", "de", "da", "do", "das", "dos", "e", "que", "em", "no", "na", "nos", "nas", "por", "pra", "para", "com", "se", "eu", "me", "the", "an", "of", "and", "to", "in", "on", "is", "it", "for", "with", "that", "by",
    "musica", "musicas", "cancao", "song", "songs", "track", "about", "sobre", "fala", "falando", "diz", "dizendo", "canta", "cantando", "chamada", "chamado", "named", "called", "girl", "boy", "guy", "garota", "garoto", "menina", "menino", "cara",
    "qual", "what", "which", "aquela", "aquele", "essa", "esse", "this", "nome", "name", "tem", "has", "where", "onde", "sobre", "banda", "band", "cantor", "cantora", "singer", "letra", "lyrics", "video", "clipe"];

/// Palavras que podem ser do título ou do artista (sem as de pedido e as muito comuns).
pub fn palavras_chave(texto: &str) -> Vec<String> {
    let mut lista: Vec<String> = Vec::new();
    for p in palavras(texto) { if p.chars().count() >= 3 && !VAZIAS.contains(&p.as_str()) && !lista.contains(&p) { lista.push(p); } }
    lista
}

/// Quanto o título e o artista cobrem as palavras-chave do pedido ("song about a girl named
/// jolene" → "Jolene"; "música do tim maia descobridor dos sete mares"). De 0 a 1; só conta com
/// metade das palavras ou mais, e o título tem de ter pelo menos uma.
pub fn nota_titulo(chave: &[String], titulo: &str, artista: &str) -> f64 {
    if chave.is_empty() { return 0.0; }
    let (t, a): (HashSet<String>, HashSet<String>) = (palavras(titulo).into_iter().collect(), palavras(artista).into_iter().collect());
    let tem = |c: &HashSet<String>, w: &str| c.contains(w) || c.iter().any(|x| quase(x, w));
    let no_titulo = chave.iter().filter(|w| tem(&t, w)).count();
    let cobre = chave.iter().filter(|w| tem(&t, w) || tem(&a, w)).count();
    // Todas as palavras do título têm de estar no pedido (senão "Hello" cobriria qualquer "hello …").
    let titulo_inteiro = t.iter().filter(|w| w.chars().count() >= 3 && !VAZIAS.contains(&w.as_str())).all(|w| chave.iter().any(|c| c == w || quase(c, w)));
    let c = cobre as f64 / chave.len() as f64;
    if no_titulo == 0 || !titulo_inteiro || c < 0.5 { 0.0 } else { 0.5 + 0.45 * c }
}

/// Palavras de ligação (português, inglês, espanhol) que mudam numa paráfrase.
const LIGACAO: &[&str] = &["o", "a", "os", "as", "um", "uma", "e", "de", "do", "da", "dos", "das", "que", "em", "no", "na", "pra", "para", "por", "com", "se", "eu", "me", "te", "voce", "ele", "ela", "nos", "meu", "minha", "seu", "sua", "nao", "mas", "ou", "isso", "esse", "essa", "e", "ta", "to", "tava",
    "the", "a", "an", "is", "it", "its", "or", "and", "of", "to", "in", "on", "at", "i", "im", "you", "your", "me", "my", "we", "our", "he", "she", "they", "be", "are", "was", "were", "this", "that", "for", "with", "so", "but", "do", "dont", "just", "all", "oh", "yeah",
    "el", "la", "los", "las", "y", "en", "lo", "mi", "tu", "yo", "con", "por", "un", "una", "es"];

/// Só as palavras de conteúdo, na ordem ("is it real life or is it just fantasy" → "real life
/// fantasy"): numa frase lembrada com outras palavras de ligação, elas costumam estar certas.
pub fn palavras_de_conteudo(frase: &str) -> Option<String> {
    let ws = palavras(frase);
    let conteudo: Vec<&String> = ws.iter().filter(|w| !LIGACAO.contains(&w.as_str()) && w.chars().count() >= 3).collect();
    (conteudo.len() >= 2 && conteudo.len() < ws.len() && conteudo.len() <= 8).then(|| conteudo.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" "))
}

// ---------------------------------------------------------------------------------------------
// Variações da consulta

/// Consultas para as buscas de letra a partir de uma frase: ela inteira (até 14 palavras) e, se
/// for longa, pedaços de 7 palavras; sem repetir.
pub fn consultas_da_frase(frase: &str) -> Vec<String> {
    let ws: Vec<&str> = frase.split_whitespace().collect();
    let mut lista: Vec<String> = Vec::new();
    if ws.len() <= 14 { lista.push(ws.join(" ")); }
    // Frase média: começo e fim de 5 palavras (a pessoa costuma lembrar bem uma das pontas).
    if (6..=14).contains(&ws.len()) { lista.push(ws[..5].join(" ")); lista.push(ws[ws.len() - 5..].join(" ")); }
    if ws.len() > 9 { for j in ws.windows(7).step_by(5) { lista.push(j.join(" ")); } }
    if ws.len() > 14 { lista.push(ws[ws.len() - 7..].join(" ")); }
    let mut vistas = HashSet::new();
    lista.retain(|c| c.split_whitespace().count() >= 2 && vistas.insert(fold(c)));
    lista
}

// ---------------------------------------------------------------------------------------------
// Candidatas

/// Uma música candidata, de qualquer fonte.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Candidata {
    pub titulo: String, pub artista: String,
    /// Trecho que a fonte destacou (Genius) ou a letra que veio junto (Shazam).
    pub trecho: String,
    pub genius: Option<String>, pub capa: Option<String>, pub ano: Option<String>,
    pub visitas: u64,
    /// Visualizações do vídeo no YouTube de onde veio (popularidade).
    pub visualizacoes: u64,
    /// De onde veio, em que posição e quantas buscas a trouxeram (para desempate).
    pub fontes: Vec<String>, pub posicao: usize, pub vezes: usize,
}

impl Candidata {
    pub fn chave(&self) -> String { format!("{}|{}", titulo_base(&self.titulo), artista_base(&self.artista)) }
}

/// Junta as candidatas da mesma música (mesmo título e artista, versões juntas).
pub fn juntar(lista: Vec<Candidata>) -> Vec<Candidata> {
    let mut por: HashMap<String, Candidata> = HashMap::new();
    let mut ordem = Vec::new();
    for c in lista {
        let k = c.chave();
        if k.starts_with('|') { continue; }
        match por.get_mut(&k) {
            None => { ordem.push(k.clone()); por.insert(k, c); }
            Some(j) => {
                for f in c.fontes { if !j.fontes.contains(&f) { j.fontes.push(f); } }
                j.posicao = j.posicao.min(c.posicao);
                j.vezes = j.vezes.max(1) + c.vezes.max(1);
                if j.trecho.len() < c.trecho.len() { j.trecho = c.trecho; }
                if j.genius.is_none() || (c.visitas > j.visitas && c.genius.is_some()) { j.genius = c.genius.or(j.genius.take()); }
                j.visitas = j.visitas.max(c.visitas);
                j.visualizacoes = j.visualizacoes.max(c.visualizacoes);
                if j.capa.is_none() { j.capa = c.capa; }
                if j.ano.is_none() { j.ano = c.ano; }
            }
        }
    }
    ordem.into_iter().filter_map(|k| por.remove(&k)).collect()
}

/// Resposta da busca nas letras do Genius.
pub fn genius_letras(corpo: &str, fonte: &str) -> Vec<Candidata> {
    let Ok(v) = serde_json::from_str::<Value>(corpo) else { return Vec::new() };
    let mut lista = Vec::new();
    for s in v.pointer("/response/sections").and_then(Value::as_array).into_iter().flatten() {
        for h in s["hits"].as_array().into_iter().flatten() {
            if h["type"] != "song" { continue; }
            let r = &h["result"];
            let (Some(titulo), Some(artista)) = (r["title"].as_str(), r["primary_artist"]["name"].as_str().or(r["artist_names"].as_str())) else { continue };
            // Traduções e listas do próprio Genius não são a música.
            if artista.starts_with("Genius") || fold(titulo).contains("traducao") || fold(titulo).contains("translation") { continue; }
            let trecho = h["highlights"].as_array().and_then(|l| l.first()).and_then(|x| x["value"].as_str()).unwrap_or_default().to_string();
            lista.push(Candidata {
                titulo: titulo.to_string(), artista: artista.to_string(), trecho,
                genius: r["url"].as_str().map(str::to_string), capa: r["song_art_image_thumbnail_url"].as_str().map(str::to_string),
                ano: r["release_date_components"]["year"].as_u64().map(|a| a.to_string()), visitas: r["stats"]["pageviews"].as_u64().unwrap_or(0),
                fontes: vec![fonte.to_string()], posicao: lista.len(), vezes: 1, visualizacoes: 0,
            });
        }
    }
    lista
}

/// Letra de uma página do Genius (os blocos `data-lyrics-container`, sem os cabeçalhos).
pub fn genius_pagina(html: &str) -> String {
    let doc = scraper::Html::parse_document(html);
    let sel = scraper::Selector::parse("[data-lyrics-container]").unwrap();
    let mut texto = String::new();
    for bloco in doc.select(&sel) { andar(bloco, &mut texto); texto.push('\n'); }
    texto.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Texto da letra; para em 256 níveis (HTML muito aninhado estouraria a pilha).
fn andar(el: scraper::ElementRef<'_>, texto: &mut String) { andar_ate(el, texto, 0) }

fn andar_ate(el: scraper::ElementRef<'_>, texto: &mut String, nivel: usize) {
    if nivel > 256 { return; }
    for filho in el.children() {
        if let Some(t) = filho.value().as_text() { texto.push_str(t); continue; }
        if let Some(e) = scraper::ElementRef::wrap(filho) {
            if e.value().attr("data-exclude-from-selection").is_some() { continue; }
            if e.value().name() == "br" { texto.push('\n'); continue; }
            andar_ate(e, texto, nivel + 1);
        }
    }
}

/// Letra do LRCLIB: a primeira versão com letra, preferindo título e artista iguais.

/// Letra do LRCLIB com o título e o artista como o LRCLIB escreve.
pub fn lrclib_achada(corpo: &str, titulo: &str, artista: &str) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(corpo).ok()?;
    let (t, a) = (titulo_base(titulo), artista_base(artista));
    let lista = v.as_array()?;
    let tem = |x: &&Value| x["plainLyrics"].as_str().is_some_and(|l| l.len() > 40);
    // Mesmo título e o mesmo artista (ou um nome contido no outro: "Queen" e "Queen & David Bowie").
    let artista_parecido = |x: &&Value| { let b = artista_base(x["artistName"].as_str().unwrap_or_default()); !a.is_empty() && !b.is_empty() && (b.contains(&a) || a.contains(&b)) };
    lista.iter().filter(tem).find(|x| titulo_base(x["trackName"].as_str().unwrap_or_default()) == t && artista_base(x["artistName"].as_str().unwrap_or_default()) == a)
        .or_else(|| lista.iter().filter(tem).find(|x| titulo_base(x["trackName"].as_str().unwrap_or_default()) == t && artista_parecido(x)))
        .and_then(|x| Some((x["plainLyrics"].as_str()?.to_string(), x["trackName"].as_str()?.to_string(), x["artistName"].as_str()?.to_string())))
}

/// Vídeos de uma página de resultados do YouTube (os dados que a página traz em JSON).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Video { pub id: String, pub titulo: String, pub canal: String, pub duracao: String, pub visualizacoes: u64 }

pub fn youtube_videos(html: &str) -> Vec<Video> {
    let Some(i) = html.find("var ytInitialData = ") else { return Vec::new() };
    let resto = &html[i + 20..];
    let Some(fim) = resto.find(";</script>") else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<Value>(&resto[..fim]) else { return Vec::new() };
    let mut lista = Vec::new();
    fn achar(v: &Value, lista: &mut Vec<Video>) {
        match v {
            Value::Object(o) => {
                if let Some(r) = o.get("videoRenderer") {
                    if let Some(id) = r["videoId"].as_str() {
                        let titulo = r["title"]["runs"].as_array().map(|l| l.iter().filter_map(|x| x["text"].as_str()).collect::<String>()).unwrap_or_default();
                        let visualizacoes = r["viewCountText"]["simpleText"].as_str().map(|t| t.chars().filter(char::is_ascii_digit).collect::<String>()).and_then(|d| d.parse().ok()).unwrap_or(0);
                        lista.push(Video { id: id.to_string(), titulo, canal: r["ownerText"]["runs"][0]["text"].as_str().unwrap_or_default().to_string(), duracao: r["lengthText"]["simpleText"].as_str().unwrap_or_default().to_string(), visualizacoes });
                    }
                    return;
                }
                for x in o.values() { achar(x, lista); }
            }
            Value::Array(a) => for x in a { achar(x, lista); },
            _ => {}
        }
    }
    achar(&v, &mut lista);
    lista
}

/// Música provável no título de um vídeo ("Artista - Música (Official Video)").
pub fn musica_do_video(v: &Video) -> Option<(String, String)> {
    let t: String = v.titulo.replace(['–', '—'], "-").chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || "'’&.,!?()[]-:\"".contains(*c)).collect();
    let (a, m) = t.split_once(" - ")?;
    let m = sem_marcas(m);
    let a = a.trim();
    (!m.is_empty() && !a.is_empty() && a.chars().count() < 60).then(|| (m, a.to_string()))
}

/// Prévia e capa no Deezer.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Deezer { pub previa: Option<String>, pub capa: Option<String>, pub link: Option<String>, pub popularidade: u64, pub artista: String }

pub fn deezer(corpo: &str, titulo: &str, artista: &str) -> Option<Deezer> {
    let v: Value = serde_json::from_str(corpo).ok()?;
    let (t, a) = (titulo_base(titulo), artista_base(artista));
    let lista = v["data"].as_array()?;
    let d = lista.iter().find(|x| titulo_base(x["title"].as_str().unwrap_or_default()) == t && artista_base(x["artist"]["name"].as_str().unwrap_or_default()) == a)
        .or_else(|| lista.iter().find(|x| titulo_base(x["title"].as_str().unwrap_or_default()) == t))?;
    Some(Deezer { previa: d["preview"].as_str().filter(|s| !s.is_empty()).map(str::to_string), capa: d["album"]["cover_medium"].as_str().map(str::to_string), link: d["link"].as_str().map(str::to_string), popularidade: d["rank"].as_u64().unwrap_or(0), artista: d["artist"]["name"].as_str().unwrap_or_default().to_string() })
}

// ---------------------------------------------------------------------------------------------
// Rede

pub fn cliente() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(NAVEGADOR).connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(15))
        .default_headers({ let mut h = reqwest::header::HeaderMap::new(); h.insert(reqwest::header::ACCEPT_LANGUAGE, "pt-BR,pt;q=0.9,en;q=0.8".parse().unwrap()); h })
        .build().map_err(|_| "Não consegui preparar a conexão".to_string())
}

async fn texto(client: &reqwest::Client, url: &str, programa: bool) -> Result<String, String> {
    let mut p = client.get(url);
    if programa { p = p.header(reqwest::header::USER_AGENT, PROGRAMA); }
    let r = p.send().await.map_err(|_| "não respondeu".to_string())?;
    let codigo = r.status().as_u16();
    if codigo == 429 || codigo == 403 { return Err("bloqueou buscas automáticas".into()); }
    if !(200..300).contains(&codigo) { return Err(format!("respondeu {codigo}")); }
    r.text().await.map_err(|_| "parou de responder".to_string())
}

pub async fn genius_busca(client: &reqwest::Client, consulta: &str) -> Result<Vec<Candidata>, String> {
    // A Genius recusa quem se passa por navegador sem ser um; como programa, responde.
    let corpo = texto(client, &format!("https://genius.com/api/search/lyric?q={}&per_page=10", encode(consulta)), true).await?;
    Ok(genius_letras(&corpo, "Genius"))
}

/// Busca por título/artista no Genius (descrições com o nome da música ou do artista).
pub async fn genius_musicas(client: &reqwest::Client, consulta: &str) -> Result<Vec<Candidata>, String> {
    let corpo = texto(client, &format!("https://genius.com/api/search/song?q={}&per_page=10", encode(consulta)), true).await?;
    Ok(genius_letras(&corpo, "Genius (títulos)"))
}

/// Letra completa: LRCLIB (com título e artista; se não achar e a música veio de um título de
/// vídeo, que às vezes é "Música - Artista", tenta invertido) e, senão, a página da Genius.
/// Devolve também o título e o artista certos quando o LRCLIB os corrigiu.
pub async fn letra(client: &reqwest::Client, c: &Candidata) -> Option<(String, Option<(String, String)>)> {
    let pares: Vec<(&str, &str)> = if c.genius.is_none() { vec![(&c.titulo, &c.artista), (&c.artista, &c.titulo)] } else { vec![(&c.titulo, &c.artista)] };
    // Do jeito escrito; invertido só se não achar (o LRCLIB tem muitos registros invertidos, então
    // a orientação certa vem antes, pelo Deezer).
    for (i, (t, a)) in pares.into_iter().enumerate() {
        let url = format!("https://lrclib.net/api/search?track_name={}&artist_name={}", encode(&titulo_base(t)), encode(&artista_base(a)));
        if let Ok(corpo) = texto(client, &url, true).await {
            if let Some((l, tn, an)) = lrclib_achada(&corpo, t, a) { return Some((l, (i > 0).then(|| (sem_marcas(&tn), an)))); }
        }
    }
    let g = c.genius.as_deref()?;
    if !g.starts_with("https://genius.com/") { return None; }
    let html = texto(client, g, true).await.ok()?;
    Some((genius_pagina(&html), None)).filter(|(l, _)| l.len() > 40)
}

/// Palavras do inglês escritas como se fala em português (quem digita como ouviu, ou o whisper
/// transcrevendo em português alguém cantando em inglês).
const PRONUNCIA: &[(&str, &str)] = &[
    ("ól ueis", "always"), ("ol ueis", "always"), ("ól uêis", "always"), ("ai uil", "I will"), ("ai uont", "I want"), ("ai nou", "I know"), ("ai lóv iú", "I love you"), ("bili djin", "Billie Jean"),
    ("bili", "Billie"), ("djin", "jean"), ("lóver", "lover"), ("lover", "lover"), ("lâver", "lover"), ("ai", "I"), ("mai", "my"), ("uait", "white"), ("blu", "blue"), ("rédi", "ready"), ("ret", "red"),
    ("ai", "I"), ("ai'm", "I'm"), ("aim", "I'm"), ("mai", "my"), ("mi", "me"), ("iú", "you"), ("iu", "you"), ("ju", "you"), ("iór", "your"), ("ior", "your"), ("iur", "your"),
    ("uí", "we"), ("ui", "we"), ("uil", "will"), ("uiu", "will"), ("uis", "with"), ("uit", "with"), ("uid", "with"), ("uen", "when"), ("uér", "where"), ("uer", "where"), ("uat", "what"), ("uót", "what"), ("uot", "what"),
    ("uont", "want"), ("uonna", "wanna"), ("uana", "wanna"), ("uona", "wanna"), ("uei", "way"), ("uêi", "way"), ("uórld", "world"), ("uorld", "world"), ("uord", "word"), ("uait", "white"),
    ("de", "the"), ("dâ", "the"), ("dis", "this"), ("dét", "that"), ("det", "that"), ("dat", "that"), ("dei", "they"), ("dér", "there"), ("der", "there"), ("dem", "them"), ("dan", "than"), ("dén", "then"),
    ("is", "is"), ("its", "it's"), ("it", "it"), ("ól", "all"), ("ol", "all"), ("ólueis", "always"), ("ueis", "ways"), ("ólreds", "already"), ("évri", "every"), ("evri", "every"), ("néver", "never"), ("never", "never"), ("nevar", "never"),
    ("lóv", "love"), ("lov", "love"), ("lâv", "love"), ("lav", "love"), ("rárt", "heart"), ("rart", "heart"), ("rárti", "heart"), ("rélou", "hello"), ("relou", "hello"), ("rélo", "hello"), ("rou", "how"), ("rau", "how"),
    ("gona", "gonna"), ("gâna", "gonna"), ("guiv", "give"), ("guev", "give"), ("guét", "get"), ("guet", "get"), ("gou", "go"), ("góu", "go"), ("gud", "good"), ("gâl", "girl"), ("gârl", "girl"), ("guerl", "girl"),
    ("ap", "up"), ("áp", "up"), ("daun", "down"), ("dáun", "down"), ("aut", "out"), ("áut", "out"), ("ón", "on"), ("ofi", "off"), ("óf", "off"), ("tu", "to"), ("tchu", "to"), ("fór", "for"), ("for", "for"), ("from", "from"), ("fróm", "from"),
    ("nót", "not"), ("not", "not"), ("nóu", "no"), ("nou", "know"), ("dont", "don't"), ("dônt", "don't"), ("dount", "don't"), ("cant", "can't"), ("kent", "can't"), ("ken", "can"), ("kén", "can"),
    ("said", "side"), ("saide", "side"), ("óder", "other"), ("oder", "other"), ("ader", "other"), ("ruél", "real"), ("ril", "real"), ("riu", "real"), ("laif", "life"), ("laife", "life"), ("naiti", "night"), ("nait", "night"), ("taim", "time"), ("taime", "time"),
    ("béibi", "baby"), ("beibi", "baby"), ("bêibi", "baby"), ("rók", "rock"), ("róc", "rock"), ("roc", "rock"), ("rok", "rock"), ("breic", "break"), ("breik", "break"), ("fri", "free"), ("frí", "free"), ("fil", "feel"), ("filin", "feeling"),
    ("sei", "say"), ("sêi", "say"), ("si", "see"), ("sí", "see"), ("sou", "so"), ("sóu", "so"), ("mór", "more"), ("mor", "more"), ("uan", "one"), ("uân", "one"), ("tchu", "to"), ("bi", "be"), ("bí", "be"), ("ãnd", "and"), ("end", "and"), ("énd", "and"),
    ("djast", "just"), ("jast", "just"), ("djâst", "just"), ("fentasi", "fantasy"), ("fantasi", "fantasy"), ("pípol", "people"), ("pipol", "people"), ("pípou", "people"), ("tudei", "today"), ("tudêi", "today"), ("livin", "living"), ("imédjin", "imagine"), ("imajin", "imagine"),
    ("lét", "let"), ("let", "let"), ("méik", "make"), ("meik", "make"), ("téic", "take"), ("teik", "take"), ("cam", "come"), ("câm", "come"), ("kam", "come"), ("uarn", "warn"), ("ou", "oh"), ("óu", "oh"), ("iéi", "yeah"), ("iea", "yeah"), ("iê", "yeah"),
];

/// O pedido com as palavras do inglês escritas como se fala trocadas pela grafia inglesa, se
/// pelo menos metade das palavras for desse jeito.
pub fn ingles_pela_pronuncia(frase: &str) -> Option<String> {
    let ws: Vec<String> = frase.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase()).collect();
    if ws.len() < 2 { return None; }
    let achar = |l: &str| PRONUNCIA.iter().find(|(pt, _)| *pt == l).or_else(|| PRONUNCIA.iter().find(|(pt, _)| fold(pt).trim() == fold(l).trim()));
    let (mut reconhecidas, mut trocadas) = (0, 0);
    let mut saida: Vec<String> = Vec::new();
    let mut i = 0;
    while i < ws.len() {
        // Pares primeiro ("ól ueis" → "always").
        if let Some((pt, en)) = ws.get(i + 1).and_then(|b| achar(&format!("{} {b}", ws[i]))) {
            reconhecidas += 2; trocadas += usize::from(fold(pt).trim() != fold(en).trim()) * 2; saida.push(en.to_string()); i += 2; continue;
        }
        match achar(&ws[i]) {
            Some((pt, en)) => { reconhecidas += 1; if fold(pt).trim() != fold(en).trim() { trocadas += 1; } saida.push(en.to_string()); }
            None => saida.push(fold(&ws[i]).trim().replace("dj", "j")),
        }
        i += 1;
    }
    (reconhecidas * 2 >= ws.len() && trocadas >= 1).then(|| saida.join(" "))
}

/// O pedido sem acentos e com grafias de som do português trocadas pelas do inglês ("dj" → "j",
/// "tch" → "ch"): buscadores tolerantes (YouTube) acham "imejin ol de pipol" mas não "imédjin ól".
pub fn simplificar(frase: &str) -> String {
    fold(frase).replace("tch", "ch").replace("dj", "j").split_whitespace().collect::<Vec<_>>().join(" ")
}

static DEEZER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
static DEEZER_PEDIDOS: std::sync::Mutex<std::collections::VecDeque<std::time::Instant>> = std::sync::Mutex::new(std::collections::VecDeque::new());

/// O Deezer aceita 50 pedidos a cada 5 s: espera até haver menos de 40 nos últimos 5 s.
async fn ritmo_deezer() {
    loop {
        let espera = {
            let Ok(mut p) = DEEZER_PEDIDOS.lock() else { return };
            while p.front().is_some_and(|t| t.elapsed() > Duration::from_secs(5)) { p.pop_front(); }
            if p.len() < 40 { p.push_back(std::time::Instant::now()); return; }
            Duration::from_secs(5).saturating_sub(p.front().map_or(Duration::ZERO, |t| t.elapsed())) + Duration::from_millis(50)
        };
        tokio::time::sleep(espera).await;
    }
}
static DEEZER_GUARDADO: std::sync::Mutex<Option<HashMap<String, (std::time::Instant, Value)>>> = std::sync::Mutex::new(None);

/// Pedido à API do Deezer (no máximo 3 ao mesmo tempo; quando a cota de 50 pedidos em 5 s acaba,
/// espera e tenta de novo). Respostas ficam guardadas por uma hora nesta sessão.
pub async fn deezer_json(client: &reqwest::Client, url: &str) -> Option<Value> {
    let guardado = DEEZER_GUARDADO.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(url)).filter(|(t, _)| t.elapsed() < Duration::from_secs(3600)).map(|(_, v)| v.clone()));
    if guardado.is_some() { return guardado; }
    let _vez = DEEZER.acquire().await.ok()?;
    for tentativa in 0..4 {
        ritmo_deezer().await;
        let r = client.get(url).send().await;
        let v: Value = match r { Ok(r) => match r.json().await { Ok(v) => v, Err(_) => { tokio::time::sleep(Duration::from_millis(800)).await; continue; } }, Err(_) => { tokio::time::sleep(Duration::from_millis(800)).await; continue; } };
        if std::env::var("AYLA_MUSICA_DEPURAR").is_ok() && !v["error"].is_null() { eprintln!("DEEZER erro {} em {url}", v["error"]); }
        if !v["error"].is_null() { tokio::time::sleep(Duration::from_millis(1500 * (tentativa + 1))).await; continue; }
        if let Ok(mut g) = DEEZER_GUARDADO.lock() {
            let m = g.get_or_insert_with(HashMap::new);
            if m.len() > 500 { m.clear(); }
            m.insert(url.to_string(), (std::time::Instant::now(), v.clone()));
        }
        return Some(v);
    }
    None
}

/// Vídeos do YouTube para uma busca. Página sem os dados (consentimento, verificação) conta como
/// falha e tenta mais uma vez.
pub async fn youtube(client: &reqwest::Client, consulta: &str) -> Result<Vec<Video>, String> {
    let url = format!("https://www.youtube.com/results?search_query={}", encode(consulta));
    for tentativa in 0..2 {
        let html = texto(client, &url, false).await?;
        if html.contains("var ytInitialData = ") { return Ok(youtube_videos(&html)); }
        if tentativa == 0 { tokio::time::sleep(Duration::from_millis(700)).await; }
    }
    Err("mandou uma página sem resultados".into())
}

pub async fn deezer_busca(client: &reqwest::Client, titulo: &str, artista: &str) -> Option<Deezer> {
    let v = deezer_json(client, &format!("https://api.deezer.com/search?q={}&limit=10", encode(&format!("{} {}", titulo_base(titulo), artista_base(artista))))).await?;
    deezer(&v.to_string(), titulo, artista)
}

/// Músicas no Deezer por palavras (título, artista).
pub async fn deezer_musicas(client: &reqwest::Client, consulta: &str) -> Result<Vec<Candidata>, String> {
    let v = deezer_json(client, &format!("https://api.deezer.com/search?q={}&limit=15", encode(consulta))).await.ok_or("não respondeu")?;
    Ok(v["data"].as_array().into_iter().flatten().enumerate().filter_map(|(i, x)| Some(Candidata {
        titulo: x["title"].as_str()?.to_string(), artista: x["artist"]["name"].as_str()?.to_string(), capa: x["album"]["cover_medium"].as_str().map(str::to_string),
        fontes: vec!["Deezer".into()], posicao: i, vezes: 1, ..Default::default() })).collect())
}

/// Título e artista certos de "X - Y" (título de vídeo) pelo Deezer: `Some(true)` se estão
/// invertidos, `Some(false)` se estão certos, `None` se o Deezer não sabe.
pub async fn invertida(client: &reqwest::Client, titulo: &str, artista: &str) -> Option<bool> {
    let v = deezer_json(client, &format!("https://api.deezer.com/search?q={}&limit=25", encode(&format!("{} {}", titulo_base(titulo), titulo_base(artista))))).await?;
    let (t, a) = (titulo_base(titulo), artista_base(artista));
    let (t2, a2) = (titulo_base(artista), artista_base(titulo));
    let parecido = |x: &str, y: &str| !x.is_empty() && !y.is_empty() && (x.contains(y) || y.contains(x));
    let mut certa = 0;
    let mut trocada = 0;
    for x in v["data"].as_array().into_iter().flatten() {
        let (xt, xa) = (titulo_base(x["title"].as_str().unwrap_or_default()), artista_base(x["artist"]["name"].as_str().unwrap_or_default()));
        if xt == t && parecido(&xa, &a) { certa += 1; }
        if xt == t2 && parecido(&xa, &a2) { trocada += 1; }
    }
    if certa == 0 && trocada == 0 { None } else { Some(trocada > certa) }
}

/// Pela Brave Search (com a chave): páginas de letras cujo título traz a música.
pub async fn brave_letras(client: &reqwest::Client, chave: &str, consulta: &str) -> Result<Vec<Candidata>, String> {
    let url = format!("https://api.search.brave.com/res/v1/web/search?q={}&count=20&safesearch=off", encode(&format!("\"{consulta}\" lyrics letra")));
    let r = client.get(url).header("X-Subscription-Token", chave).header(reqwest::header::ACCEPT, "application/json").send().await.map_err(|_| "não respondeu".to_string())?;
    match r.status().as_u16() {
        402 => return Err("o crédito do mês da chave da Brave acabou".into()),
        429 => return Err("limite de buscas por segundo da Brave".into()),
        c if !(200..300).contains(&c) => return Err(format!("respondeu {c}")),
        _ => {}
    }
    let v: Value = r.json().await.map_err(|_| "resposta inválida".to_string())?;
    Ok(v.pointer("/web/results").and_then(Value::as_array).into_iter().flatten().enumerate()
        .filter_map(|(i, x)| musica_de_pagina_de_letra(x["title"].as_str()?, x["url"].as_str()?).map(|(t, a)| Candidata { titulo: t, artista: a, fontes: vec!["Brave".into()], posicao: i, ..Default::default() }))
        .collect())
}

/// Título de uma página de letras ("Song - Artist - LETRAS.MUS.BR", "Artist – Song Lyrics | Genius
/// Lyrics", "SONG LYRICS by ARTIST: …") como (música, artista).
pub fn musica_de_pagina_de_letra(titulo: &str, url: &str) -> Option<(String, String)> {
    let t = titulo.replace(['–', '—'], "-").replace('|', "-");
    let h = super::odin::dominio(url);
    let partes: Vec<&str> = t.split(" - ").map(str::trim).filter(|p| !p.is_empty()).collect();
    let limpa = |s: &str| { let f = s.replace(" Lyrics", "").replace(" lyrics", "").replace(" Letra", "").replace(" letra", ""); f.trim().to_string() };
    if h.ends_with("letras.mus.br") || h.ends_with("letras.com") || h.ends_with("cifraclub.com.br") || h.ends_with("vagalume.com.br") {
        // "Música - Artista - LETRAS.MUS.BR"
        if partes.len() >= 2 { return Some((limpa(partes[0]), limpa(partes[1]))); }
    }
    if h.ends_with("genius.com") || h.ends_with("azlyrics.com") || h.ends_with("lyrics.com") || h.ends_with("musixmatch.com") {
        // "Artista - Música Lyrics"
        if partes.len() >= 2 { return Some((limpa(partes[1]), limpa(partes[0]))); }
        if let Some((m, a)) = t.split_once(" by ") { return Some((limpa(m), limpa(a.split(':').next().unwrap_or(a)))); }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn titulo_limpo_tira_marcas_de_video_e_guarda_o_nome() {
        use super::titulo_limpo;
        assert_eq!(titulo_limpo("From The Inside (Official Music Video) [4K UPGRADE]"), "From The Inside");
        assert_eq!(titulo_limpo("(I Can't Get No) Satisfaction"), "(I Can't Get No) Satisfaction");
        assert_eq!(titulo_limpo("Stayin' Alive (Remastered 2007)"), "Stayin' Alive");
        assert_eq!(titulo_limpo("Garota de Ipanema (Ao Vivo)"), "Garota de Ipanema");
        assert_eq!(titulo_limpo("Pais e Filhos (Legendado)"), "Pais e Filhos");
        assert_eq!(titulo_limpo("Hello (feat. Someone)"), "Hello (feat. Someone)");
        assert_eq!(titulo_limpo("(Official Video)"), "(Official Video)");
    }

    use super::*;

    fn som(t: &str) -> String { String::from_utf8(fonetica(&palavras(t)).0).unwrap() }

    #[test]
    fn pedido_sem_as_frases_de_pedido() {
        assert_eq!(limpar_pedido("qual é a música que diz \"is this the real life\"?"), "is this the real life");
        assert_eq!(limpar_pedido("aquela música que fala eu sei que vou te amar..."), "eu sei que vou te amar");
        assert_eq!(limpar_pedido("what's the song that goes hold me closer tony danza"), "hold me closer tony danza");
        assert_eq!(limpar_pedido("tempo perdido"), "tempo perdido");
        assert_eq!(limpar_pedido("eu sei q vou te amar, vc sabe"), "eu sei que vou te amar, você sabe");
    }

    #[test]
    fn fonetica_junta_grafias_diferentes() {
        assert_eq!(som("kiss this guy"), som("kiss the sky"));
        assert_eq!(som("fone"), som("phone"));
        let (a, b) = (fonetica(&palavras("ai uil ól ueis lóv iú")).0, fonetica(&palavras("and I will always love you")).0);
        assert!(encaixe(&a, &b).0 > 0.75, "{}", encaixe(&a, &b).0);
    }

    #[test]
    fn encaixe_acha_o_lugar_na_letra() {
        let letra = Letra::new_teste("Is this the real life?\nIs this just fantasy?\nCaught in a landslide\nNo escape from reality\nOpen your eyes\nLook up to the skies and see");
        let (nota, l) = lembrar("caught in a land slide no escape", &letra).unwrap();
        assert!(nota > 0.85, "{nota}");
        assert_eq!(l[0].linhas, vec!["Caught in a landslide", "No escape from reality"]);
        let (nota, _) = lembrar("cozinha de panela de pressão", &letra).unwrap();
        assert!(nota < 0.5, "{nota}");
    }

    #[test]
    fn frase_longa_em_janelas() {
        let letra = Letra::new_teste("Eu sei que vou te amar\nPor toda a minha vida eu vou te amar\nEm cada despedida eu vou te amar\nDesesperadamente\nEu sei que vou te amar");
        let gravacao = "hum hum eu sei que vou te amar por toda minha vida eu vou te amar em cada despedida eu vou te amar desesperadamente";
        let (nota, l) = lembrar(gravacao, &letra).unwrap();
        assert!(nota > 0.8, "{nota}");
        assert!(!l.is_empty());
    }

    #[test]
    fn ingles_escrito_como_se_fala() {
        assert_eq!(ingles_pela_pronuncia("uí uil uí uil róc iú").as_deref(), Some("we will we will rock you"));
        assert_eq!(ingles_pela_pronuncia("ai uil ól ueis lóv iú").as_deref(), Some("I will always love you"));
        assert_eq!(ingles_pela_pronuncia("bili djin is nót mai lóver").as_deref(), Some("Billie Jean is not my lover"));
        assert_eq!(ingles_pela_pronuncia("eu sei que vou te amar"), None);
    }

    #[test]
    fn conteudo_da_frase() {
        assert_eq!(palavras_de_conteudo("is it real life or is it just fantasy").as_deref(), Some("real life fantasy"));
        assert_eq!(palavras_de_conteudo("hello"), None);
    }

    #[test]
    fn descricao_pelo_titulo() {
        let c = palavras_chave("song about a girl named jolene");
        assert_eq!(c, vec!["jolene"]);
        assert!(nota_titulo(&c, "Jolene", "Dolly Parton") > 0.9);
        let c = palavras_chave("música do tim maia descobridor dos sete mares");
        assert!(nota_titulo(&c, "O Descobridor dos Sete Mares", "Tim Maia") > 0.9);
        assert_eq!(nota_titulo(&palavras_chave("hello from the other side"), "Hello", "Adele"), 0.0);
        assert_eq!(nota_titulo(&palavras_chave("imagine all the people"), "Imagine", "John Lennon"), 0.0);
    }

    #[test]
    fn consultas_de_frases_longas() {
        assert_eq!(consultas_da_frase("is this the real life"), vec!["is this the real life"]);
        let c = consultas_da_frase("um dois tres quatro cinco seis sete oito nove dez onze doze treze quatorze quinze dezesseis");
        assert!(c.len() >= 3 && c.iter().all(|x| x.split_whitespace().count() <= 7));
    }

    #[test]
    fn genius_e_versoes_juntas() {
        let corpo = r#"{"response":{"sections":[{"hits":[
            {"type":"song","highlights":[{"value":"Is this the real life?"}],"result":{"title":"Bohemian Rhapsody","primary_artist":{"name":"Queen"},"url":"https://genius.com/q","stats":{"pageviews":100}}},
            {"type":"song","highlights":[],"result":{"title":"Bohemian Rhapsody (2011 Remaster)","primary_artist":{"name":"Queen"},"url":"https://genius.com/q2","stats":{"pageviews":5}}},
            {"type":"song","result":{"title":"Queen - Bohemian Rhapsody (Tradução em Português)","primary_artist":{"name":"Genius Brasil Traduções"}}},
            {"type":"artist","result":{"name":"Queen"}}]}]}}"#;
        let l = juntar(genius_letras(corpo, "Genius"));
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].genius.as_deref(), l[0].visitas, l[0].trecho.as_str()), (Some("https://genius.com/q"), 100, "Is this the real life?"));
    }

    #[test]
    fn pagina_do_genius() {
        let html = r#"<div data-lyrics-container="true"><div data-exclude-from-selection="true">23 Contributors</div>[Intro]<br/>Is this the real life?<br/><a>Is this just <i>fantasy</i>?</a><br/></div>"#;
        assert_eq!(genius_pagina(html), "[Intro]\nIs this the real life?\nIs this just fantasy?");
    }

    #[test]
    fn lrclib_prefere_titulo_e_artista_iguais() {
        let corpo = r#"[{"trackName":"Bohemian Rhapsody","artistName":"Panic! at the Disco","plainLyrics":"cover cover cover cover cover cover cover cover cover"},
            {"trackName":"Bohemian Rhapsody - Remastered 2011","artistName":"Queen","plainLyrics":"Is this the real life? Is this just fantasy? Caught in a landslide"}]"#;
        assert!(lrclib_achada(corpo, "Bohemian Rhapsody", "Queen").unwrap().0.starts_with("Is this"));
    }

    #[test]
    fn youtube_e_titulos() {
        let html = r#"<script>var ytInitialData = {"contents":{"a":[{"videoRenderer":{"videoId":"abc","title":{"runs":[{"text":"Queen – Bohemian Rhapsody (Official Video)"}]},"ownerText":{"runs":[{"text":"Queen Official"}]},"lengthText":{"simpleText":"6:00"},"viewCountText":{"simpleText":"2.345.678 visualizações"}}}]}};</script>"#;
        let v = youtube_videos(html);
        assert_eq!((v[0].id.as_str(), v[0].duracao.as_str(), v[0].visualizacoes), ("abc", "6:00", 2_345_678));
        assert_eq!(musica_do_video(&v[0]), Some(("Bohemian Rhapsody".into(), "Queen".into())));
        assert_eq!(musica_de_pagina_de_letra("Tempo Perdido - Legião Urbana - LETRAS.MUS.BR", "https://www.letras.mus.br/x/"), Some(("Tempo Perdido".into(), "Legião Urbana".into())));
        assert_eq!(musica_de_pagina_de_letra("Queen – Bohemian Rhapsody Lyrics | Genius Lyrics", "https://genius.com/x"), Some(("Bohemian Rhapsody".into(), "Queen".into())));
    }

    impl Letra { fn new_teste(t: &str) -> Self { Letra::nova(t) } }
}
