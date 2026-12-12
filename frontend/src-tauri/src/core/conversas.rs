//! Memória de conversas anteriores (decisão do usuário, 11/12/2026): um resumo local de cada
//! conversa, escrito pelo modelo local nas pausas e buscado por significado quando um pedido
//! retoma um assunto. Os resumos só entram em respostas feitas neste computador; nunca vão à nuvem.
use super::memory::Turn;
use serde_json::{json, Value};

/// Todas as conversas ganham resumo com o tempo, das mais novas para as mais antigas (decisão do
/// usuário, 12/12/2026: lembrar mesmo de um projeto parado há meses).
pub const RECENTES: usize = usize::MAX >> 1;
/// Intervalo mínimo entre dois resumos feitos nas pausas, para não ocupar o computador sem parar.
pub const INTERVALO_SEGUNDOS: u64 = 120;
/// Resumos que entram numa resposta.
pub const NO_CONTEXTO: usize = 3;
/// Similaridade mínima de um resumo ao pedido (a mesma régua das memórias).
pub const MINIMO: f64 = super::memory::RETRIEVAL_MIN;
pub const LIMITE: usize = 700;

const RESUMIR: &str = "Você resume uma conversa entre uma pessoa e a assistente pessoal dela, para a assistente lembrar depois. Devolva só JSON.\n\
Escreva em português, até 600 caracteres: os assuntos tratados, o que foi decidido ou entregue e o que ficou pendente, com os nomes próprios que importam (projetos, personagens, arquivos). \
Não copie dados como documentos, números de cartão, senhas ou contatos. Se a conversa não tiver nada que valha lembrar (só um cumprimento, um teste), devolva resumo vazio.";

/// Pedido ao modelo local para resumir a conversa (as trocas mais recentes primeiro cortadas ao limite).
pub fn pedido(titulo: &str, turnos: &[Turn]) -> (Vec<Value>, Value) {
    let mut conversa = String::new();
    for t in turnos {
        let (quem, limite) = if t.role == "user" { ("Pessoa", 800) } else { ("Assistente", 600) };
        conversa.push_str(&format!("{quem}: {}\n", t.content.chars().take(limite).collect::<String>()));
    }
    let esquema = json!({"type":"object","properties":{"resumo":{"type":"string","maxLength":LIMITE}},"required":["resumo"],"additionalProperties":false});
    (vec![json!({"role":"system","content":RESUMIR}), json!({"role":"user","content":format!("Título: {titulo}\n\n{conversa}")})], esquema)
}

/// Bloco das respostas locais com trechos de conversas antigas achados por palavras (quando
/// nenhum resumo serviu): até 2 trechos por conversa.
pub fn bloco_trechos(achados: &[(String, String, String)]) -> Option<String> {
    if achados.is_empty() { return None; }
    let mut por_conversa: Vec<(String, Vec<String>)> = Vec::new();
    for (titulo, papel, trecho) in achados {
        let quem = if papel == "user" { "a pessoa" } else { "você" };
        let linha = format!("{quem}: {}", trecho.replace('\n', " "));
        match por_conversa.iter().position(|(t, _)| t == titulo) {
            Some(i) => if por_conversa[i].1.len() < 2 { por_conversa[i].1.push(linha) },
            None => if por_conversa.len() < NO_CONTEXTO { por_conversa.push((titulo.clone(), vec![linha])) },
        }
    }
    let linhas: Vec<String> = por_conversa.into_iter().map(|(t, l)| format!("- «{t}»: {}", l.join(" / "))).collect();
    Some(format!("\n\nTrechos de conversas antigas com a pessoa que citam o assunto (use se ela retomar algo já falado; diga que é o que lembra de conversas anteriores):\n{}", linhas.join("\n")))
}

pub fn ler_resumo(raw: &str) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    Some(v["resumo"].as_str()?.trim().chars().take(LIMITE).collect())
}

/// Bloco das respostas locais com as conversas anteriores ligadas ao pedido.
pub fn bloco(achadas: &[(String, String)]) -> Option<String> {
    if achadas.is_empty() { return None; }
    let linhas: Vec<String> = achadas.iter().map(|(titulo, resumo)| format!("- «{titulo}»: {resumo}")).collect();
    Some(format!("\n\nConversas anteriores com a pessoa sobre assuntos ligados a este pedido (resumos; use se ela retomar o assunto, sem repetir tudo):\n{}", linhas.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumo_e_bloco() {
        let turnos = vec![Turn { role: "user".into(), content: "x".repeat(2000), refeita: false }, Turn { role: "assistant".into(), content: "ok".into(), refeita: false }];
        let (msgs, _) = pedido("Gancho 10.2", &turnos);
        let texto = msgs[1]["content"].as_str().unwrap();
        assert!(texto.starts_with("Título: Gancho 10.2") && texto.matches('x').count() == 800);
        assert_eq!(ler_resumo(r#"{"resumo":" Falamos do Barth. "}"#).as_deref(), Some("Falamos do Barth."));
        assert_eq!(ler_resumo("{}"), None);
        assert_eq!(bloco(&[]), None);
        assert!(bloco(&[("RPG".into(), "Habilidades sem traço.".into())]).unwrap().contains("- «RPG»: Habilidades sem traço."));
        let t = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let trechos = bloco_trechos(&[t("Mapa", "user", "o rio\ncorta a vila"), t("Mapa", "assistant", "ponte ao norte"), t("Mapa", "user", "terceiro"), t("Outra", "user", "x")]).unwrap();
        assert!(trechos.contains("- «Mapa»: a pessoa: o rio corta a vila / você: ponte ao norte") && !trechos.contains("terceiro") && trechos.contains("«Outra»"));
        assert_eq!(bloco_trechos(&[]), None);
    }
}
