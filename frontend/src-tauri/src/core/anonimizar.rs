//! Anonimização antes da nuvem (decisão do usuário, 03/12/2026): a nuvem entende o pedido com os
//! dados pessoais trocados por marcadores ("[PESSOA_1]", "[EMAIL_1]"); a tabela dos marcadores
//! nunca sai deste computador, e o que volta é traduzido de volta aqui.
//! Duas etapas: uma regra fixa pelo formato (e-mail, telefone, documento, CEP, placa, chave, senha,
//! endereço com número), sem modelo; e o modelo local, que marca nomes de pessoas e lugares
//! privados e diz se o assunto é sensível (saúde, sexualidade, situação jurídica da própria pessoa),
//! caso em que nada vai para a nuvem.
use serde_json::{json, Value};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Anonimo {
    pub texto: String,
    /// (marcador, original), na ordem em que apareceram.
    pub trocas: Vec<(String, String)>,
}

impl Anonimo {
    /// Troca um trecho por um marcador do tipo (o mesmo trecho reaproveita o marcador).
    fn trocar(&mut self, original: &str, tipo: &str) {
        let original = original.trim_matches(|c: char| c.is_whitespace() || ",.;:?\"'".contains(c));
        if original.chars().count() < 2 || palavra_inteira(&self.texto, original, "").is_none() { return; }
        let marcador = match self.trocas.iter().find(|(_, o)| o == original) {
            Some((m, _)) => m.clone(),
            None => {
                let n = self.trocas.iter().filter(|(m, _)| m.starts_with(&format!("[{tipo}_"))).count() + 1;
                let m = format!("[{tipo}_{n}]");
                self.trocas.push((m.clone(), original.to_string()));
                m
            }
        };
        if let Some(novo) = palavra_inteira(&self.texto, original, &marcador) { self.texto = novo; }
    }

    /// Devolve os dados no lugar dos marcadores (no texto que voltou da nuvem).
    pub fn restaurar(&self, texto: &str) -> String {
        // Do maior número para o menor: [PESSOA_10] antes de [PESSOA_1].
        let mut t = texto.to_string();
        for (m, o) in self.trocas.iter().rev() { t = t.replace(m.as_str(), o); }
        t
    }
}

/// Troca `alvo` só onde ele não está grudado em outra letra ou número ("Ana" não muda "banana").
/// `None` se não aparecer assim nenhuma vez.
fn palavra_inteira(texto: &str, alvo: &str, por: &str) -> Option<String> {
    let colado = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let (mut saida, mut resto, mut achou) = (String::new(), texto, false);
    while let Some(i) = resto.find(alvo) {
        let antes = resto[..i].chars().next_back();
        let depois = resto[i + alvo.len()..].chars().next();
        let borda = !(colado(antes) && alvo.chars().next().is_some_and(char::is_alphanumeric))
            && !(colado(depois) && alvo.chars().next_back().is_some_and(char::is_alphanumeric));
        saida.push_str(&resto[..i]);
        if borda { saida.push_str(por); achou = true; } else { saida.push_str(alvo); }
        resto = &resto[i + alvo.len()..];
    }
    saida.push_str(resto);
    achou.then_some(saida)
}

fn so_digitos(s: &str) -> String { s.chars().filter(|c| c.is_ascii_digit()).collect() }

/// Trechos de número com separadores ("(11) 98765-4321", "529.982.247-25", "01310-100").
fn numeros(texto: &str) -> Vec<String> {
    let mut saida = Vec::new();
    let chars: Vec<char> = texto.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() || (chars[i] == '(' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())) || (chars[i] == '+' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())) {
            let inicio = i;
            let mut fim = i;
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || "().-/ +".contains(chars[j])) {
                if chars[j].is_ascii_digit() || chars[j] == ')' { fim = j; }
                j += 1;
            }
            let trecho: String = chars[inicio..=fim].iter().collect();
            saida.push(trecho.trim().to_string());
            i = j.max(i + 1);
        } else { i += 1; }
    }
    saida
}

fn tipo_do_numero(trecho: &str) -> Option<&'static str> {
    let d = so_digitos(trecho);
    if trecho.contains('/') { return None; }
    let cep = trecho.len() == 9 && trecho.as_bytes().get(5) == Some(&b'-') && d.len() == 8;
    if cep { return Some("CEP"); }
    match d.len() {
        11 if trecho.contains('.') => Some("DOCUMENTO"),
        14 => Some("DOCUMENTO"),
        8 | 9 if trecho.contains('-') => Some("TELEFONE"),
        10 | 11 | 12 | 13 => Some(if trecho.contains('(') || trecho.contains('-') || trecho.contains('+') || trecho.contains(' ') { "TELEFONE" } else { "NUMERO" }),
        15..=19 => Some("CARTAO"),
        n if n >= 8 => Some("NUMERO"),
        _ => None,
    }
}

/// Placa de carro: "ABC1D23" ou "ABC-1234".
fn placa(w: &str) -> bool {
    let w: Vec<char> = w.chars().filter(|c| *c != '-').collect();
    w.len() == 7 && w[..3].iter().all(|c| c.is_ascii_uppercase()) && w[3].is_ascii_digit()
        && (w[4].is_ascii_digit() || w[4].is_ascii_uppercase()) && w[5..].iter().all(|c| c.is_ascii_digit())
}

const LOGRADOUROS: &[&str] = &["rua", "r.", "av.", "av", "avenida", "travessa", "alameda", "estrada", "rodovia", "praça", "praca", "largo", "quadra", "qd."];

/// Primeira etapa: o que se reconhece pelo formato, sem modelo.
pub fn por_formato(texto: &str) -> Anonimo {
    let mut a = Anonimo { texto: texto.to_string(), trocas: Vec::new() };
    let palavras: Vec<String> = texto.split(|c: char| c.is_whitespace()).map(|w| w.trim_matches(|c: char| ",;()<>\"'".contains(c)).to_string()).filter(|w| !w.is_empty()).collect();
    for w in &palavras {
        let w = w.trim_end_matches(['.', ',', '?']);
        let links = w.starts_with("http://") || w.starts_with("https://") || w.starts_with("www.");
        if links {
            // Link: fica, menos a parte com sessão ou chave (token=, code=, sid=…).
            if let Some((base, consulta)) = w.split_once('?') {
                let l = consulta.to_lowercase();
                if ["token", "code=", "sid=", "session", "auth", "key=", "senha", "password", "email="].iter().any(|t| l.contains(t)) { a.trocar(&format!("?{consulta}"), "PARAMETROS"); let _ = base; }
            }
            continue;
        }
        if let Some((u, d)) = w.split_once('@') {
            if !u.is_empty() && d.contains('.') && !d.ends_with('.') { a.trocar(w, "EMAIL"); }
            else if !u.is_empty() { a.trocar(w, "SEGREDO"); }
            continue;
        }
        if ["sk-", "ghp_", "github_pat_", "xoxb-", "AKIA", "AIza"].iter().any(|p| w.starts_with(p) && w.len() >= 20) { a.trocar(w, "CHAVE"); continue; }
        if placa(w) { a.trocar(w, "PLACA"); }
    }
    // Senha dita no texto: "senha (do wifi) é X", "senha: X".
    let lower = texto.to_lowercase();
    for gatilho in ["senha", "password"] {
        for (pos, _) in lower.match_indices(gatilho) {
            let depois: Vec<&str> = texto[pos + gatilho.len()..].split_whitespace().take(7).collect();
            if let Some(i) = depois.iter().position(|w| matches!(*w, "é" | "eh" | "is" | "=" | ":")) {
                if let Some(alvo) = depois.get(i + 1) { let alvo = alvo.trim_end_matches([',', ';', '.']); if alvo.chars().count() >= 4 { a.trocar(alvo, "SENHA"); } }
            }
        }
    }
    for n in numeros(&a.texto.clone()) {
        if let Some(tipo) = tipo_do_numero(&n) { a.trocar(&n, tipo); }
    }
    // Endereço: logradouro seguido de até 5 palavras e um número ("Rua das Flores 120", "Av. Paulista, 900").
    let ws: Vec<&str> = a.texto.split(' ').collect();
    let mut enderecos = Vec::new();
    for (i, w) in ws.iter().enumerate() {
        if !LOGRADOUROS.contains(&w.to_lowercase().as_str()) { continue; }
        for j in i + 1..(i + 7).min(ws.len()) {
            let limpo = ws[j].trim_end_matches([',', '.', '?', '!', ';']);
            let maiuscula = |k: usize| ws.get(k).and_then(|w| w.chars().next()).is_some_and(char::is_uppercase);
            let nome = maiuscula(i + 1) || (matches!(ws[i + 1], "da" | "das" | "do" | "dos" | "de") && maiuscula(i + 2));
            if nome && !limpo.is_empty() && limpo.chars().all(|c| c.is_ascii_digit()) {
                let trecho = ws[i..=j].join(" ");
                enderecos.push(trecho.trim_end_matches([',', '.', '?', '!', ';']).to_string());
                break;
            }
        }
    }
    for e in enderecos { a.trocar(&e, "ENDERECO"); }
    a
}

/// Instruções do modelo local: só marcar, nunca responder.
pub const MARCAR: &str = "Você protege a privacidade de uma pessoa antes de um pedido dela ir para um serviço na nuvem. \
Não responda ao pedido. Liste, copiados exatamente como aparecem, os trechos que identificam pessoas privadas ou lugares privados: \
nomes e apelidos de pessoas comuns (amigos, família, colegas, chefe, clientes, vizinhos), nomes de escolas, empresas pequenas, condomínios \
e lugares ligados à vida dela. Não liste: figuras públicas (políticos, artistas, atletas), personagens, obras, jogos, marcas, lojas e sites \
conhecidos, cidades, estados, países e bairros, nem o nome da própria assistente (Ayla) ou de programas. Trechos já trocados por marcadores \
como [EMAIL_1] ficam como estão. \
sensivel: true só quando a pessoa conta algo dela própria (ou de alguém próximo) sobre saúde física ou mental, sexualidade ou vida sexual, \
situação jurídica ou policial, religião ou política pessoal; false para perguntas gerais sobre esses temas e para todo o resto. \
Responda só JSON.";

pub fn marcar_esquema() -> Value {
    json!({"type":"object","properties":{
        "pessoas":{"type":"array","items":{"type":"string"},"maxItems":12},
        "lugares":{"type":"array","items":{"type":"string"},"maxItems":12},
        "sensivel":{"type":"boolean"}},
        "required":["pessoas","lugares","sensivel"],"additionalProperties":false})
}

/// Mensagem ao modelo local: o texto já sem o que a regra fixa achou.
pub fn marcar_mensagem(texto: &str) -> String { format!("Pedido:\n{texto}") }

/// Pronomes e parentescos ou funções sem nome ("ela", "minha mãe", "o pedreiro") não identificam
/// ninguém: trocá-los só estraga o texto que volta ("visitar ela na…").
fn generico(item: &str) -> bool {
    const PRONOMES: &[&str] = &["ele", "ela", "eles", "elas", "você", "voce", "vocês", "voces", "eu", "nós", "nos", "a gente", "dele", "dela", "deles", "delas", "lhe", "te", "tu"];
    const PAPEIS: &[&str] = &["mãe", "mae", "pai", "vó", "vo", "avó", "avo", "avô", "irmão", "irmao", "irmã", "irma", "filho", "filha", "filhos", "tio", "tia", "primo", "prima",
        "namorado", "namorada", "marido", "esposa", "esposo", "noivo", "noiva", "sogra", "sogro", "cunhado", "cunhada", "chefe", "amigo", "amiga", "amigos", "colega", "colegas",
        "vizinho", "vizinha", "professor", "professora", "médico", "medico", "médica", "medica", "dentista", "pedreiro", "cliente", "clientes", "família", "familia", "galera", "grupo", "crush", "mozão", "mozao", "bebê", "bebe"];
    let t = item.to_lowercase();
    let t = t.trim();
    if PRONOMES.contains(&t) { return true; }
    let resto = ["minha ", "meu ", "minhas ", "meus ", "a ", "o ", "as ", "os ", "sua ", "seu ", "pra ", "pro "].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(t);
    PAPEIS.contains(&resto.trim())
}

/// Aplica as marcas do modelo local. Devolve se o assunto é sensível.
pub fn aplicar_marcas(a: &mut Anonimo, raw: &str) -> Option<bool> {
    let v: Value = serde_json::from_str(raw).ok()?;
    for (campo, tipo) in [("pessoas", "PESSOA"), ("lugares", "LUGAR")] {
        let mut itens: Vec<String> = v[campo].as_array().into_iter().flatten().filter_map(|s| s.as_str()).map(|s| s.trim().to_string())
            .filter(|s| s.chars().count() >= 2 && !s.starts_with('[') && !generico(s) && !["ayla", "athena", "iris", "moneta"].contains(&s.to_lowercase().as_str())).collect();
        // Maiores primeiro: "Rafael Tavares" antes de "Rafael".
        itens.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
        for item in itens { a.trocar(&item, tipo); }
    }
    v["sensivel"].as_bool()
}

const SEPARADOR: &str = "\n<<<PEDIDO>>>\n";

/// Pedido e conversa recente anonimizados juntos (os mesmos marcadores nos dois).
#[derive(Clone, Debug, Default)]
pub struct Preparado { pub anonimo: Anonimo, pub mensagem: String, pub recente: String, pub sensivel: bool }

/// As duas etapas com o modelo local. `None` se o modelo local falhar: aí nada vai para a nuvem.
pub async fn preparar(state: &super::services::Core, model: &super::models::Model, prefs: &super::preferences::Preferences,
    message: &str, recent: &str, cancel: &tokio_util::sync::CancellationToken) -> Option<Preparado> {
    let junto = if recent.trim().is_empty() { message.to_string() } else { format!("{recent}{SEPARADOR}{message}") };
    let mut a = por_formato(&junto);
    let mensagens = vec![json!({"role":"system","content":MARCAR}), json!({"role":"user","content":marcar_mensagem(&a.texto)})];
    let raw = state.runtime.complete_json_sized(model, prefs, mensagens, marcar_esquema(), 400, 0.0, cancel).await.ok()?;
    let sensivel = aplicar_marcas(&mut a, &raw)?;
    let (recente, mensagem) = match a.texto.split_once(SEPARADOR) { Some((r, m)) => (r.to_string(), m.to_string()), None => (String::new(), a.texto.clone()) };
    Some(Preparado { anonimo: a, mensagem, recente, sensivel })
}

const TROCA: &str = "\n<<<TROCA>>>\n";

/// Conversa anonimizada para uma resposta na nuvem: as trocas anteriores e o pedido com os mesmos
/// marcadores (decisão do usuário, 03/12/2026: a nuvem não guarda a sessão, então o histórico vai
/// junto a cada envio, anonimizado).
#[derive(Clone, Debug, Default)]
pub struct Conversa { pub anonimo: Anonimo, pub historico: Vec<(String, String)>, pub mensagem: String, pub sensivel: bool }

/// Junta o histórico e o pedido num texto só (para os marcadores serem os mesmos em todos).
pub fn juntar(historico: &[(String, String)], mensagem: &str) -> String {
    historico.iter().map(|(_, t)| t.as_str()).chain(std::iter::once(mensagem)).collect::<Vec<_>>().join(TROCA)
}

/// Separa de volta o texto anonimizado, nos papéis do histórico. `None` se a separação se perdeu.
pub fn separar(historico: &[(String, String)], texto: &str) -> Option<(Vec<(String, String)>, String)> {
    let partes: Vec<&str> = texto.split(TROCA).collect();
    if partes.len() != historico.len() + 1 { return None; }
    let novo = historico.iter().zip(&partes).map(|((papel, _), t)| (papel.clone(), t.to_string())).collect();
    Some((novo, partes[historico.len()].to_string()))
}

/// As duas etapas sobre a conversa inteira. Sem modelo local, só a regra fixa (a pessoa escolheu a
/// nuvem no cartão, já que sem modelo o Automático pergunta); se o modelo falhar, o assunto conta
/// como sensível e nada vai.
pub async fn preparar_conversa(state: &super::services::Core, model: Option<&super::models::Model>, prefs: &super::preferences::Preferences,
    historico: &[(String, String)], mensagem: &str, cancel: &tokio_util::sync::CancellationToken) -> Conversa {
    let mut a = por_formato(&juntar(historico, mensagem));
    let sensivel = match model {
        Some(model) => {
            let mensagens = vec![json!({"role":"system","content":MARCAR}), json!({"role":"user","content":marcar_mensagem(&a.texto)})];
            match state.runtime.complete_json_sized(model, prefs, mensagens, marcar_esquema(), 500, 0.0, cancel).await.ok() {
                Some(raw) => aplicar_marcas(&mut a, &raw).unwrap_or(true),
                None => true,
            }
        }
        None => false,
    };
    match separar(historico, &a.texto) {
        Some((historico, mensagem)) => Conversa { anonimo: a, historico, mensagem, sensivel },
        None => Conversa { sensivel: true, ..Default::default() },
    }
}

/// Instrução para a nuvem usar os marcadores como estão.
pub const USAR_MARCADORES: &str = "\n\nAlguns dados pessoais foram trocados no computador da pessoa por marcadores como [PESSOA_1], [EMAIL_1], [ENDERECO_1]. \
Use os marcadores exatamente como estão (com colchetes, maiúsculas e número) onde o dado entraria; nunca invente o dado no lugar deles nem comente que existem.";

/// Devolve os dados no texto que chega aos pedaços: um marcador pode vir partido entre dois
/// pedaços, então o trecho a partir de um "[" ainda aberto espera o próximo.
pub struct Restaurador { anonimo: Anonimo, pendente: String }

impl Restaurador {
    pub fn new(anonimo: Anonimo) -> Self { Self { anonimo, pendente: String::new() } }

    pub fn empurrar(&mut self, texto: &str) -> String {
        if self.anonimo.trocas.is_empty() { return texto.to_string(); }
        self.pendente.push_str(texto);
        let corte = match self.pendente.rfind('[') {
            Some(i) if !self.pendente[i..].contains(']') && self.pendente.len() - i <= 24 => i,
            _ => self.pendente.len(),
        };
        let pronto = self.pendente[..corte].to_string();
        self.pendente.drain(..corte);
        self.anonimo.restaurar(&pronto)
    }

    pub fn terminar(&mut self) -> String {
        let resto = std::mem::take(&mut self.pendente);
        self.anonimo.restaurar(&resto)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regra_fixa_troca_contato_documento_endereco_e_senha() {
        let a = por_formato("manda pro (11) 98765-4321 e pro joao.pereira@empresa.com.br; cpf 529.982.247-25, cep 01310-100, placa ABC1D23");
        assert_eq!(a.texto, "manda pro [TELEFONE_1] e pro [EMAIL_1]; cpf [DOCUMENTO_1], cep [CEP_1], placa [PLACA_1]");
        assert_eq!(a.restaurar("ligar pro [TELEFONE_1]"), "ligar pro (11) 98765-4321");
        let e = por_formato("como chego na Rua Augusta 1500 saindo da Av. Paulista 900?");
        assert_eq!(e.texto, "como chego na [ENDERECO_1] saindo da [ENDERECO_2]?");
        let s = por_formato("minha senha do wifi é Casa@2024!, como compartilho?");
        assert!(!s.texto.contains("Casa@2024"), "{}", s.texto);
    }

    #[test]
    fn regra_fixa_mantem_o_que_e_publico() {
        for t in ["quanto é 17 vezes 23?", "na rua tem 3 carros", "a prova é 12/01/2025", "resume https://blog.rust-lang.org/2025/01/09/Rust-1.84.0.html", "vou pra Lisboa dia 10 e volto dia 20",
                  "quanto rende 1000 reais a 1% ao mes em 12 meses?", "o rtx 5070 ta quanto?", "a cada 2 horas me lembra"] {
            assert_eq!(por_formato(t).texto, t);
        }
        let l = por_formato("abre https://site.com/callback?code=abc123&state=x");
        assert_eq!(l.texto, "abre https://site.com/callback?[PARAMETROS_1]");
    }

    #[test]
    fn conversa_separa_nos_mesmos_papeis_e_restaura_aos_pedacos() {
        let historico = vec![("user".to_string(), "minha chefe Carla me cobra".to_string()), ("assistant".to_string(), "Fale com a Carla com calma.".to_string())];
        let mut a = por_formato(&juntar(&historico, "e se a Carla nao responder? meu email é eu@x.com"));
        aplicar_marcas(&mut a, r#"{"pessoas":["Carla"],"lugares":[],"sensivel":false}"#);
        let (h, m) = separar(&historico, &a.texto).unwrap();
        assert_eq!(h[0], ("user".to_string(), "minha chefe [PESSOA_1] me cobra".to_string()));
        assert_eq!(h[1].0, "assistant");
        assert_eq!(m, "e se a [PESSOA_1] nao responder? meu email é [EMAIL_1]");
        let mut r = Restaurador::new(a);
        let pedacos = ["Oi, [PES", "SOA_1]! Mando pro [EMAIL_", "1] e [nota] fim ["];
        let saida: String = pedacos.iter().map(|p| r.empurrar(p)).collect::<String>() + &r.terminar();
        assert_eq!(saida, "Oi, Carla! Mando pro eu@x.com e [nota] fim [");
        let mut vazio = Restaurador::new(Anonimo::default());
        assert_eq!(vazio.empurrar("[PESSOA_1"), "[PESSOA_1");
    }

    #[test]
    fn marcas_do_modelo_trocam_maiores_primeiro_e_ignoram_marcadores() {
        let mut a = por_formato("o Rafael Tavares e o Rafael da escola Colegio Santa Maria");
        let sensivel = aplicar_marcas(&mut a, r#"{"pessoas":["Rafael","Rafael Tavares","Ayla","ela","minha mãe","o pedreiro"],"lugares":["Colegio Santa Maria","[EMAIL_1]"],"sensivel":false}"#);
        assert_eq!(sensivel, Some(false));
        assert_eq!(a.texto, "o [PESSOA_1] e o [PESSOA_2] da escola [LUGAR_1]");
        assert_eq!(a.restaurar(&a.texto), "o Rafael Tavares e o Rafael da escola Colegio Santa Maria");
        let mut b = por_formato("a Ana comprou banana pra Ana Clara");
        aplicar_marcas(&mut b, r#"{"pessoas":["Ana","Ana Clara"],"lugares":[],"sensivel":false}"#);
        assert_eq!(b.texto, "a [PESSOA_2] comprou banana pra [PESSOA_1]");
    }
}
