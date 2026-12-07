//! Conversas exportadas do WhatsApp ("Exportar conversa › Sem mídia"), só para aprender o jeito de
//! escrever da pessoa. Ficam apenas as mensagens dela; as dos outros nunca são guardadas.
//! Formatos: Android "02/12/2024 20:13 - Nome: texto" (ou "02/12/24, 20:13 - …") e iPhone
//! "[02/12/2024, 20:13:05] Nome: texto". Linhas sem cabeçalho continuam a mensagem anterior.

#[derive(Clone, Debug, PartialEq)]
pub struct Mensagem { pub autor: String, pub texto: String }

/// Data no começo da linha: "dd/mm/aa(aa)" ou "dd.mm.aa", "d/m/aa".
fn data(s: &str) -> Option<&str> {
    let fim = s.find(|c: char| !(c.is_ascii_digit() || c == '/' || c == '.' || c == '-'))?;
    let d = &s[..fim];
    let partes: Vec<&str> = d.split(['/', '.', '-']).collect();
    (partes.len() == 3 && partes.iter().all(|p| !p.is_empty() && p.len() <= 4)).then_some(&s[fim..])
}

/// Hora depois da data: ", 20:13", " 20:13:05", " 8:13 PM".
fn hora(s: &str) -> Option<&str> {
    let s = s.trim_start_matches([',', ' ', '\u{202f}', '\u{a0}']);
    let fim = s.find(|c: char| !(c.is_ascii_digit() || c == ':')).unwrap_or(s.len());
    let h = &s[..fim];
    if !(h.contains(':') && h.len() >= 4) { return None; }
    let resto = s[fim..].trim_start_matches(['\u{202f}', '\u{a0}', ' ']);
    let resto = ["AM", "PM", "am", "pm", "a.m.", "p.m."].iter().find_map(|m| resto.strip_prefix(m)).unwrap_or(resto);
    Some(resto)
}

/// Cabeçalho de uma mensagem: (autor, texto).
fn cabecalho(linha: &str) -> Option<(String, String)> {
    let l = linha.trim_start_matches(['\u{200e}', '\u{feff}', ' ']);
    let resto = if let Some(r) = l.strip_prefix('[') {
        let r = hora(data(r)?)?;
        r.trim_start().strip_prefix(']')?.trim_start()
    } else {
        let r = hora(data(l)?)?;
        r.trim_start().strip_prefix('-').or_else(|| r.trim_start().strip_prefix('–'))?.trim_start()
    };
    let (autor, texto) = resto.split_once(": ")?;
    let autor = autor.trim_matches(['\u{200e}', '~', ' ', '\u{a0}']).trim();
    (!autor.is_empty() && autor.chars().count() <= 60).then(|| (autor.to_string(), texto.trim_start_matches('\u{200e}').to_string()))
}

/// Sem conteúdo de escrita: mídia, apagada, editada, chamadas, enquetes, avisos do sistema.
fn vazia(texto: &str) -> bool {
    let t = texto.trim().to_lowercase();
    t.is_empty() || t.starts_with('<') && t.ends_with('>')
        || ["mídia oculta", "media omitted", "esta mensagem foi apagada", "mensagem apagada", "this message was deleted", "you deleted this message",
            "imagem ocultada", "áudio ocultado", "vídeo ocultado", "figurinha omitida", "sticker omitted", "null", "enquete:", "poll:",
            "chamada de voz perdida", "chamada de vídeo perdida", "missed voice call", "missed video call", "localização:", "location:"]
            .iter().any(|k| t.starts_with(k) || t == *k)
}

pub fn ler(texto: &str) -> Vec<Mensagem> {
    let mut saida: Vec<Mensagem> = Vec::new();
    let mut atual: Option<Mensagem> = None;
    for linha in texto.lines() {
        if let Some((autor, texto)) = cabecalho(linha) {
            if let Some(m) = atual.take() { saida.push(m); }
            atual = Some(Mensagem { autor, texto });
        } else if let Some(m) = atual.as_mut() {
            // Continuação (mensagem com várias linhas). Avisos do sistema sem autor não têm cabeçalho
            // com ": ", mas têm data; esses são descartados.
            if data(linha.trim_start_matches(['\u{200e}', '['])).is_none() { m.texto.push('\n'); m.texto.push_str(linha); }
        }
    }
    if let Some(m) = atual { saida.push(m); }
    saida.into_iter().map(|mut m| { m.texto = m.texto.replace("<Mensagem editada>", "").replace("<This message was edited>", "").trim().to_string(); m })
        .filter(|m| !vazia(&m.texto)).collect()
}

/// Autores e quantas mensagens cada um escreveu, do que mais escreveu ao que menos.
pub fn autores(mensagens: &[Mensagem]) -> Vec<(String, usize)> {
    let mut contagem: Vec<(String, usize)> = Vec::new();
    for m in mensagens {
        match contagem.iter_mut().find(|(a, _)| *a == m.autor) { Some(c) => c.1 += 1, None => contagem.push((m.autor.clone(), 1)) }
    }
    contagem.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    contagem
}

fn normal(s: &str) -> String {
    s.to_lowercase().chars().map(|c| match c { 'á' | 'à' | 'â' | 'ã' => 'a', 'é' | 'ê' => 'e', 'í' => 'i', 'ó' | 'ô' | 'õ' => 'o', 'ú' | 'ü' => 'u', 'ç' => 'c', c => c }).collect()
}

/// O autor que a mensagem cita ("sou o Lucas", "Lucas Feitosa", "o 2"): nome inteiro, um nome que
/// só um autor tem, ou o número da lista. `None` se não houver um só candidato.
pub fn escolhido(message: &str, autores: &[String]) -> Option<String> {
    let m = format!(" {} ", normal(message).split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    let palavras = |a: &str| normal(a).split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let inteiros: Vec<&String> = autores.iter().filter(|a| { let p = palavras(a); !p.is_empty() && m.contains(&format!(" {} ", p.join(" "))) }).collect();
    if inteiros.len() == 1 { return Some(inteiros[0].clone()); }
    let parciais: Vec<&String> = autores.iter().filter(|a| palavras(a).iter().any(|w| w.chars().count() >= 3 && m.contains(&format!(" {w} ")))).collect();
    if parciais.len() == 1 { return Some(parciais[0].clone()); }
    let numeros: Vec<usize> = m.split_whitespace().filter_map(|w| w.parse::<usize>().ok()).filter(|n| (1..=autores.len()).contains(n)).collect();
    (numeros.len() == 1 && autores.len() > 1).then(|| autores[numeros[0] - 1].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANDROID: &str = "02/12/2024 20:13 - As mensagens e as ligações são protegidas com a criptografia de ponta a ponta.\n\
02/12/2024 20:13 - Lucas Feitosa: oi gente, tudo certo?\n\
02/12/2024 20:14 - Maria: tudo sim\n\
02/12/2024 20:15 - Lucas Feitosa: blz, entao amanha a gente fala\n\
continua aqui\n\
02/12/2024 20:16 - Lucas Feitosa: <Mídia oculta>\n\
02/12/2024 20:17 - Maria saiu\n";

    const IPHONE: &str = "\u{200e}[02/12/2024, 20:13:05] Lucas: kkkk pode ser\n[02/12/2024, 20:14:00] ~\u{a0}Ana Paula: Bora!\n\u{200e}[02/12/2024, 20:15:00] Lucas: \u{200e}imagem ocultada\n[2/12/24, 8:16:00 PM] Lucas: vlw";

    #[test]
    fn le_android_com_continuacao_e_sem_midia_nem_avisos() {
        let m = ler(ANDROID);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!(m[1], Mensagem { autor: "Maria".into(), texto: "tudo sim".into() });
        assert_eq!(m[2].texto, "blz, entao amanha a gente fala\ncontinua aqui");
        assert_eq!(autores(&m), vec![("Lucas Feitosa".into(), 2), ("Maria".into(), 1)]);
    }

    #[test]
    fn le_iphone_com_marcas_invisiveis_e_hora_am_pm() {
        let m = ler(IPHONE);
        assert_eq!(m.iter().map(|m| (m.autor.as_str(), m.texto.as_str())).collect::<Vec<_>>(), vec![("Lucas", "kkkk pode ser"), ("Ana Paula", "Bora!"), ("Lucas", "vlw")]);
    }

    #[test]
    fn escolhe_o_autor_pelo_nome_ou_numero() {
        let a = vec!["Lucas Feitosa".to_string(), "Maria".to_string(), "Lucas Silva".to_string()];
        assert_eq!(escolhido("sou o Lucas Feitosa", &a), Some("Lucas Feitosa".into()));
        assert_eq!(escolhido("eu sou a maria", &a), Some("Maria".into()));
        assert_eq!(escolhido("lucas", &a), None, "dois Lucas: precisa do nome inteiro");
        assert_eq!(escolhido("o 3", &a), Some("Lucas Silva".into()));
        assert_eq!(escolhido("aprende meu jeito de escrever com isso", &a), None);
    }
}
