//! Odin › Trecho em PDF (pedido do usuário, 17/12/2026): acha na web os PDFs em que um trecho
//! aparece (por exemplo, uma frase de um livro de RPG) e diz em que página. Só a parte pura fica
//! aqui (consultas, texto normalizado, localização); a busca e o download ficam no serviço.

/// Trechos de até 2.000 caracteres; as consultas usam as primeiras palavras.
pub const MAX_TRECHO: usize = 2000;
/// PDFs baixados por busca e lidos em paralelo.
pub const MAX_PDFS: usize = 12;
pub const PARALELO: usize = 4;

/// Texto para comparar: minúsculo, sem acento, palavras partidas no fim da linha juntas
/// ("habili-\ndade"), pontuação e espaços viram um espaço.
pub fn normalizar(texto: &str) -> String {
    let juntas = texto.replace("-\r\n", "").replace("-\n", "").replace('\u{00ad}', "");
    let mut out = String::with_capacity(juntas.len());
    let mut espaco = true;
    for c in juntas.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a', 'é' | 'è' | 'ê' | 'ë' => 'e', 'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o', 'ú' | 'ù' | 'û' | 'ü' => 'u', 'ç' => 'c', 'ñ' => 'n', outro => outro,
        };
        if c.is_alphanumeric() { out.push(c); espaco = false; } else if !espaco { out.push(' '); espaco = true; }
    }
    out.trim_end().to_string()
}

/// Consultas: o começo do trecho entre aspas (frase exata) e solto, sempre restritas a PDF.
pub fn consultas(trecho: &str) -> Vec<String> {
    let palavras: Vec<&str> = trecho.split_whitespace().collect();
    let inicio = palavras.iter().take(12).copied().collect::<Vec<_>>().join(" ").replace('"', "");
    let mut out = vec![format!("\"{inicio}\" filetype:pdf"), format!("{inicio} filetype:pdf")];
    // Trecho longo: também o meio, onde a frase costuma ser mais característica.
    if palavras.len() > 24 {
        let meio = palavras[palavras.len() / 2 - 6..palavras.len() / 2 + 6].join(" ").replace('"', "");
        out.push(format!("\"{meio}\" filetype:pdf"));
    }
    out
}

/// O endereço parece um PDF (a confirmação é pelo conteúdo, ao baixar).
pub fn parece_pdf(url: &str) -> bool {
    let caminho = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    caminho.ends_with(".pdf") || caminho.contains("/pdf/") || caminho.contains(".pdf/")
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Encontro {
    /// Página do PDF (a partir de 1).
    pub pagina: usize,
    /// O trecho inteiro aparece (normalizado) ou só a maior parte das palavras, próximas.
    pub exato: bool,
    /// Fração das palavras do trecho achadas juntas (1.0 no exato).
    pub cobertura: f32,
    /// Texto da página em volta do achado.
    pub contexto: String,
}

/// Onde o trecho aparece nas páginas: a página com o trecho exato ou, sem ele, a de maior parte das
/// palavras (de 3 ou mais letras) juntas, numa janela do tamanho do trecho. Abaixo de 70%, nada.
pub fn localizar(paginas: &[String], trecho: &str) -> Option<Encontro> {
    let alvo = normalizar(trecho);
    let palavras: Vec<&str> = alvo.split(' ').filter(|p| p.chars().count() >= 3).collect();
    if palavras.is_empty() { return None; }
    let mut melhor: Option<(f32, usize, usize)> = None;
    for (i, pagina) in paginas.iter().enumerate() {
        let texto = normalizar(pagina);
        if let Some(pos) = texto.find(&alvo) {
            return Some(Encontro { pagina: i + 1, exato: true, cobertura: 1.0, contexto: contexto(pagina, &texto, pos, alvo.len()) });
        }
        // Janela deslizante sobre as palavras da página.
        let pag: Vec<&str> = texto.split(' ').collect();
        let largura = (palavras.len() * 3 / 2).max(palavras.len() + 2);
        let mut pos_palavra = 0usize;
        for inicio in (0..pag.len()).step_by((largura / 3).max(1)) {
            let janela = &pag[inicio..pag.len().min(inicio + largura)];
            let achadas = palavras.iter().filter(|p| janela.contains(p)).count();
            let fracao = achadas as f32 / palavras.len() as f32;
            if melhor.is_none_or(|(f, _, _)| fracao > f) {
                melhor = Some((fracao, i, pos_palavra));
            }
            pos_palavra += janela.iter().take((largura / 3).max(1)).map(|w| w.len() + 1).sum::<usize>();
        }
    }
    let (fracao, i, pos) = melhor?;
    if fracao < 0.7 { return None; }
    let texto = normalizar(&paginas[i]);
    Some(Encontro { pagina: i + 1, exato: false, cobertura: fracao, contexto: contexto(&paginas[i], &texto, pos.min(texto.len()), alvo.len()) })
}

/// Até 400 caracteres da página original em volta da posição achada no texto normalizado (a
/// posição é aproximada: o normalizado tem quase o mesmo número de caracteres).
fn contexto(original: &str, normalizado: &str, pos: usize, largura: usize) -> String {
    // Sem os hífens invisíveis e tipográficos que alguns PDFs põem no meio das palavras.
    let sem_hifens: String = original.chars().filter(|c| *c != '\u{00ad}').map(|c| if matches!(c, '\u{2010}' | '\u{2011}') { '-' } else { c }).collect();
    let mut sem_repetir = String::with_capacity(sem_hifens.len());
    for c in sem_hifens.chars() { if !(c == '-' && sem_repetir.ends_with('-')) { sem_repetir.push(c); } }
    let limpo: Vec<char> = sem_repetir.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let proporcao = limpo.len() as f32 / normalizado.chars().count().max(1) as f32;
    let centro = ((normalizado[..pos.min(normalizado.len())].chars().count() as f32) * proporcao) as usize;
    let inicio = centro.saturating_sub(120);
    let fim = limpo.len().min(centro + largura.max(80) + 120);
    let mut s: String = limpo[inicio.min(limpo.len())..fim].iter().collect();
    if inicio > 0 { s.insert(0, '…'); }
    if fim < limpo.len() { s.push('…'); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normaliza_acentos_hifenizacao_e_pontuacao() {
        assert_eq!(normalizar("Você recupera PV iguais à me-\ntade do dano causado."), "voce recupera pv iguais a metade do dano causado");
        assert_eq!(normalizar("  Toque   Vampírico!  "), "toque vampirico");
    }

    #[test]
    fn consultas_pedem_pdf_e_a_frase_exata() {
        let c = consultas("Toque Vampírico: sua mão causa 6d6 de trevas");
        assert_eq!(c[0], "\"Toque Vampírico: sua mão causa 6d6 de trevas\" filetype:pdf");
        assert!(c.iter().all(|q| q.ends_with("filetype:pdf")));
        let longo = (0..40).map(|i| format!("palavra{i}")).collect::<Vec<_>>().join(" ");
        assert_eq!(consultas(&longo).len(), 3, "trecho longo busca também o meio");
        assert!(parece_pdf("https://x.org/livros/regras.PDF?dl=1") && !parece_pdf("https://x.org/regras.html"));
    }

    #[test]
    fn acha_a_pagina_exata_ou_a_parecida_e_recusa_o_resto() {
        let paginas = vec![
            "Capítulo 1. Introdução ao jogo.".to_string(),
            "Magias de Necromancia\nToque Vampírico. Sua mão causa 6d6 pontos de dano de tre-\nvas e você recupera PV iguais à metade do dano.".to_string(),
        ];
        let e = localizar(&paginas, "você recupera PV iguais à metade do dano").unwrap();
        assert_eq!((e.pagina, e.exato), (2, true));
        assert!(e.contexto.contains("recupera PV"), "{}", e.contexto);
        let p = localizar(&paginas, "sua mão causa 6d6 pontos de dano sombrio de trevas").unwrap();
        assert_eq!((p.pagina, p.exato), (2, false), "uma palavra diferente ainda acha");
        assert!(p.cobertura >= 0.7);
        assert_eq!(localizar(&paginas, "o dragão vermelho dorme na montanha de ouro"), None);
        assert_eq!(localizar(&paginas, "a e o"), None, "sem palavra significativa");
        // Hífens invisíveis e tipográficos do PDF (como no SRD do D&D) não atrapalham nem aparecem.
        let srd = vec!["The touch of your shadow-\u{00ad}\u{2010}\u{2011}wreathed hand can siphon life force".to_string()];
        let e = localizar(&srd, "your shadow-wreathed hand can siphon").unwrap();
        assert!(e.exato && e.contexto.contains("shadow-wreathed hand"), "{}", e.contexto);
    }
}
