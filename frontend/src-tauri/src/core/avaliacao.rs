//! Avaliação do entendimento de pedidos (fase 1 da frente de inteligência).
//! Os casos ficam em `benchmarks/avaliacao/entendimento.jsonl`: cada linha tem uma mensagem e o que
//! se espera dela. Duas medições:
//! - **código** (sempre roda nos testes): as travas determinísticas (`guarda`, `lembrete`), sem modelo;
//! - **modelo** (teste ignorado): o `understand` com o modelo local real, campo a campo.
//!
//! Os campos esperados são opcionais: só o que o caso declara é medido.
use super::understand::{self, Privacy, Understanding};
use serde_json::Value;

pub const CASOS: &str = include_str!("../../../../benchmarks/avaliacao/entendimento.jsonl");

#[derive(Debug)]
pub struct Caso { pub id: String, pub mensagem: String, pub historico: Vec<(String, String)>, pub esperado: Value }

pub fn casos() -> Result<Vec<Caso>, String> {
    CASOS.lines().filter(|l| !l.trim().is_empty()).enumerate().map(|(i, linha)| {
        let v: Value = serde_json::from_str(linha).map_err(|e| format!("linha {}: {e}", i + 1))?;
        Ok(Caso {
            id: v["id"].as_str().ok_or(format!("linha {}: sem id", i + 1))?.to_string(),
            mensagem: v["mensagem"].as_str().ok_or(format!("linha {}: sem mensagem", i + 1))?.to_string(),
            historico: v["historico"].as_array().map(|h| h.iter().filter_map(|t| Some((t[0].as_str()?.to_string(), t[1].as_str()?.to_string()))).collect()).unwrap_or_default(),
            esperado: v["esperado"].as_object().map(|o| Value::Object(o.clone())).ok_or(format!("linha {}: sem esperado", i + 1))?,
        })
    }).collect()
}

/// Resultado de um campo: (acertou, esperado, obtido).
pub type Medida = (bool, String, String);

/// Trava de código: o que o código decide sem modelo.
pub fn medir_codigo(caso: &Caso) -> Vec<(&'static str, Medida)> {
    let mut saida = Vec::new();
    if let Some(esp) = caso.esperado["guarda"].as_bool() {
        let obtido = understand::guard(&caso.mensagem);
        saida.push(("guarda", (obtido == esp, esp.to_string(), obtido.to_string())));
    }
    if let Some(esp) = caso.esperado["lembrete"].as_bool() {
        let obtido = super::reminders::is_request(&caso.mensagem);
        saida.push(("lembrete", (obtido == esp, esp.to_string(), obtido.to_string())));
    }
    saida
}

fn privacidade(p: Privacy) -> &'static str {
    match p { Privacy::Local => "local", Privacy::Public => "publico", Privacy::Search => "pesquisa_publica", Privacy::Doubt => "duvida" }
}

/// O que o entendimento do modelo decidiu, comparado com o esperado.
pub fn medir_modelo(caso: &Caso, u: &Understanding) -> Vec<(&'static str, Medida)> {
    let mut saida = Vec::new();
    let bools: [(&'static str, bool); 10] = [("ficha", u.ficha), ("design", u.design), ("computador", u.computador), ("agenda", u.agenda),
        ("consultar", u.consult), ("offline", u.offline), ("compara_fotos", u.compare_photos), ("colecao", u.collection), ("ferramentas", u.ferramentas), ("por_mim", u.por_mim)];
    for (campo, obtido) in bools {
        if let Some(esp) = caso.esperado[campo].as_bool() { saida.push((campo, (obtido == esp, esp.to_string(), obtido.to_string()))); }
    }
    if let Some(esp) = caso.esperado["intencao"].as_str().filter(|_| !u.intencao.is_empty()) {
        saida.push(("intencao", (u.intencao == esp, esp.to_string(), u.intencao.clone())));
    }
    if let Some(esp) = caso.esperado["privacidade"].as_str() {
        let obtido = privacidade(u.privacy);
        saida.push(("privacidade", (obtido == esp, esp.to_string(), obtido.to_string())));
    }
    saida
}

/// A intenção que as travas de palavras de hoje dariam ao pedido (para comparar com o modelo).
pub fn intencao_por_codigo(m: &str) -> &'static str {
    if super::fichas::pedido(m) { "ficha" }
    else if super::organs::finance_question(m) { "financas" }
    else if super::estilo::pede_atualizar(m) { "estilo" }
    else if super::rotinas::pedido(m) { "rotina" }
    else if super::reminders::is_request(m) { "lembrete" }
    else if super::hand::pedido(m).is_some() { "computador" }
    else if super::images::request(m).is_some() { "imagens" }
    else if super::athena::note_request(m) { "nota" }
    else if super::memory::explicit_command(m) { "memoria" }
    else if super::iris::comparison_question(m) { "arquivos" }
    else { "conversa" }
}

pub const ACOES: &str = include_str!("../../../../benchmarks/avaliacao/acoes.jsonl");

/// O esperado está contido no obtido: objetos campo a campo (só os campos do esperado), listas de
/// objetos com cada item esperado casando com algum item obtido, números com tolerância.
pub fn contem(obtido: &Value, esperado: &Value) -> bool {
    match (obtido, esperado) {
        (Value::Object(o), Value::Object(e)) => e.iter().all(|(k, v)| o.get(k).is_some_and(|ov| contem(ov, v))),
        (Value::Array(o), Value::Array(e)) if e.iter().all(Value::is_object) => e.iter().all(|ev| o.iter().any(|ov| contem(ov, ev))),
        (Value::Array(o), Value::Array(e)) => { let mut a: Vec<String> = o.iter().map(|v| v.to_string()).collect(); let mut b: Vec<String> = e.iter().map(|v| v.to_string()).collect(); a.sort(); b.sort(); a == b }
        (Value::Number(o), Value::Number(e)) => (o.as_f64().unwrap_or(f64::NAN) - e.as_f64().unwrap_or(0.0)).abs() < 0.01,
        (o, e) => o == e,
    }
}

/// Relatório legível: placar por campo e a lista dos erros.
pub fn relatorio(titulo: &str, medidas: &[(String, &'static str, Medida)]) -> (usize, usize, String) {
    let total = medidas.len();
    let certas = medidas.iter().filter(|(_, _, m)| m.0).count();
    let mut texto = format!("{titulo}: {certas}/{total}\n");
    let mut campos: Vec<&str> = medidas.iter().map(|(_, c, _)| *c).collect();
    campos.sort();
    campos.dedup();
    for c in campos {
        let todos: Vec<_> = medidas.iter().filter(|(_, campo, _)| *campo == c).collect();
        texto.push_str(&format!("  {c}: {}/{}\n", todos.iter().filter(|(_, _, m)| m.0).count(), todos.len()));
    }
    for (id, campo, (ok, esp, obt)) in medidas {
        if !ok { texto.push_str(&format!("  ERRO {id}.{campo}: esperado {esp}, obtido {obt}\n")); }
    }
    (certas, total, texto)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_casos_sao_validos_e_sem_ids_repetidos() {
        let lista = casos().unwrap();
        assert!(lista.len() >= 40 && lista.iter().filter(|c| !c.historico.is_empty()).count() >= 10);
        let mut ids: Vec<_> = lista.iter().map(|c| c.id.as_str()).collect();
        ids.sort();
        let antes = ids.len();
        ids.dedup();
        assert_eq!(antes, ids.len(), "id repetido");
        for c in &lista { assert!(!c.mensagem.trim().is_empty() && !c.esperado.as_object().unwrap().is_empty(), "{}", c.id); }
    }

    #[test]
    fn contem_compara_so_o_esperado() {
        use serde_json::json;
        let obtido = json!({"gatilho":{"tipo":"horario","horas":["09:00"],"dias":[0]},"condicoes":{"itens":[{"tipo":"janela","de":"05:00","ate":"12:00"},{"tipo":"uma_vez_por_dia"}]},"acoes":[{"tipo":"notificar","titulo":"x"}]});
        assert!(contem(&obtido, &json!({"gatilho":{"tipo":"horario"},"acoes":[{"tipo":"notificar"}],"condicoes":{"itens":[{"tipo":"uma_vez_por_dia"}]}})));
        assert!(!contem(&obtido, &json!({"gatilho":{"dias":[0,1]}})));
        assert!(contem(&json!({"valor":200}), &json!({"valor":200.0})));
        for linha in ACOES.lines().filter(|l| !l.trim().is_empty()) { let v: Value = serde_json::from_str(linha).unwrap(); assert!(v["esperado"].is_object() && v["mensagem"].is_string()); }
    }

    #[test]
    fn medir_modelo_compara_so_o_que_o_caso_declara() {
        let caso = Caso { id: "x".into(), mensagem: "m".into(), historico: Vec::new(), esperado: serde_json::json!({"ficha": true, "privacidade": "local"}) };
        let mut u = Understanding::unknown();
        u.ficha = true;
        u.privacy = Privacy::Public;
        let m = medir_modelo(&caso, &u);
        assert_eq!(m.len(), 2);
        assert!(m.iter().any(|(c, med)| *c == "ficha" && med.0) && m.iter().any(|(c, med)| *c == "privacidade" && !med.0));
    }

    /// Compara as travas de palavras com a intenção esperada (só relatório: mostra onde as palavras
    /// fixas erram, sem impedir nada).
    #[test]
    #[ignore = "relatório"]
    fn intencao_pelas_travas_de_codigo() {
        let mut medidas = Vec::new();
        for c in casos().unwrap() {
            if c.historico.is_empty() { if let Some(esp) = c.esperado["intencao"].as_str() {
                let obtido = intencao_por_codigo(&c.mensagem);
                medidas.push((c.id.clone(), "intencao", (obtido == esp, esp.to_string(), obtido.to_string())));
            } }
        }
        eprintln!("{}", relatorio("intenção pelas travas de código (sem histórico)", &medidas).2);
    }

    /// Mede as travas de código. Imprime o relatório (`-- --nocapture`) e impede regressão: nenhum
    /// caso que hoje acerta pode passar a errar (a lista abaixo é o que já erra e deve ser corrigido).
    #[test]
    fn travas_de_codigo_nao_pioram() {
        const ERROS_CONHECIDOS: &[&str] = &[];
        let mut medidas = Vec::new();
        for c in casos().unwrap() {
            for (campo, m) in medir_codigo(&c) { medidas.push((c.id.clone(), campo, m)); }
        }
        let (_, _, texto) = relatorio("travas de código", &medidas);
        eprintln!("{texto}");
        let novos: Vec<_> = medidas.iter().filter(|(id, campo, m)| !m.0 && !ERROS_CONHECIDOS.contains(&format!("{id}.{campo}").as_str())).map(|(id, campo, _)| format!("{id}.{campo}")).collect();
        assert!(novos.is_empty(), "erros novos nas travas: {novos:?}\n{texto}");
    }
}
