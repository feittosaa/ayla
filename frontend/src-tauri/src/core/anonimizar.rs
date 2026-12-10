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
    // "_" e "-" separam palavras em nomes de arquivos ("contrato_carla.pdf").
    let colado = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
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
    let lower = texto.to_ascii_lowercase(); // ASCII: mesmas posições em bytes que o original (to_lowercase muda o tamanho de İ, K, Ω…).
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
e lugares ligados à vida dela, inclusive dentro de nomes de arquivos e pastas (em \"contrato_joao_silva.pdf\" liste \"joao_silva\"; \
em \"Fotos Casamento Bruno e Carla\" liste \"Bruno\" e \"Carla\"). Não liste: figuras públicas (políticos, artistas, atletas), personagens, obras, jogos, marcas, lojas e sites \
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
        for item in itens {
            // "Joana" depois de "Joana Ribeiro": o mesmo marcador, para a nuvem saber que é a mesma
            // pessoa (a pasta "Processo Joana Ribeiro" é a "pasta da Joana").
            let prefixo = format!("[{tipo}_");
            let mesma = a.trocas.iter().find(|(m, o)| m.starts_with(&prefixo) && o.split_whitespace().any(|w| w == item)).map(|(m, _)| m.clone());
            match mesma {
                Some(m) => { if let Some(novo) = palavra_inteira(&a.texto, &item, &m) { a.texto = novo; } }
                None => a.trocar(&item, tipo),
            }
            // O mesmo nome escrito como em arquivos ("carla_menezes", "carla-menezes", "carla menezes"):
            // um marcador próprio, para o caminho voltar exatamente como é.
            let minusculo = item.to_lowercase();
            for variante in [minusculo.clone(), minusculo.replace(' ', "_"), minusculo.replace(' ', "-"), item.replace(' ', "_"), item.replace(' ', "-")] {
                if variante != item { a.trocar(&variante, tipo); }
            }
        }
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

/// O que o Hand manda para um plano na nuvem: a tarefa, as janelas abertas, as pastas e a conversa,
/// anonimizados juntos (decisão do usuário, 03/12/2026). O nome do usuário vira `[USUARIO]` nos
/// caminhos; pastas padrão e extensões ficam; nomes de pessoas e lugares em pastas, arquivos,
/// títulos de janelas e na tarefa viram marcadores. `titulos_inteiros`: o título de cada janela
/// vira `[JANELA_n]` (só o programa fica), mais reservado, mas o plano perde o que o título diz
/// (ex.: a pasta aberta no terminal). As capturas de tela nunca saem daqui.
#[derive(Clone, Debug, Default)]
pub struct Ambiente { pub anonimo: Anonimo, pub objetivo: String, pub janelas: String, pub pastas: String, pub contexto: String }

/// Primeira etapa do ambiente, sem modelo: usuário, janelas e o que se reconhece pelo formato.
pub fn ambiente_por_formato(home: &str, objetivo: &str, janelas: &[(String, String)], pastas: &str, contexto: &str, titulos_inteiros: bool) -> Anonimo {
    let mut trocas = Vec::new();
    let janelas_texto = janelas.iter().enumerate().map(|(i, (titulo, classe))| {
        if !titulos_inteiros { return format!("{titulo} ({classe})"); }
        let marcador = format!("[JANELA_{}]", i + 1);
        trocas.push((marcador.clone(), titulo.clone()));
        format!("{marcador} ({classe})")
    }).collect::<Vec<_>>().join("; ");
    let mut texto = [objetivo, janelas_texto.as_str(), pastas, contexto].join(TROCA);
    let home = home.trim_end_matches('/');
    if let Some(usuario) = home.rsplit('/').next().filter(|u| u.len() >= 2) {
        let anonimo_home = format!("{}/[USUARIO]", &home[..home.len() - usuario.len() - 1]);
        texto = texto.replace(home, &anonimo_home);
        trocas.push(("[USUARIO]".into(), usuario.to_string()));
    }
    let mut a = por_formato(&texto);
    trocas.extend(a.trocas);
    a.trocas = trocas;
    a
}

/// Separa o texto anonimizado do ambiente nas suas partes.
pub fn ambiente_separar(a: Anonimo) -> Option<Ambiente> {
    let partes: Vec<String> = a.texto.split(TROCA).map(str::to_string).collect();
    let [objetivo, janelas, pastas, contexto]: [String; 4] = partes.try_into().ok()?;
    Some(Ambiente { anonimo: a, objetivo, janelas, pastas, contexto })
}

/// As duas etapas sobre o ambiente do Hand. `None` se o modelo local falhar ou o assunto for sensível.
#[allow(clippy::too_many_arguments)]
pub async fn preparar_ambiente(state: &super::services::Core, model: &super::models::Model, prefs: &super::preferences::Preferences,
    home: &str, objetivo: &str, janelas: &[(String, String)], pastas: &str, contexto: &str, titulos_inteiros: bool, cancel: &tokio_util::sync::CancellationToken) -> Option<Ambiente> {
    let mut a = ambiente_por_formato(home, objetivo, janelas, pastas, contexto, titulos_inteiros);
    // Duas leituras curtas (numa lista longa o modelo perde nomes): a tarefa com a conversa, e as
    // janelas com as pastas, que quase não mudam entre um pedido e outro (lembradas por texto).
    let partes: Vec<String> = a.texto.split(TROCA).map(str::to_string).collect();
    let [obj, jan, pas, ctx]: [String; 4] = partes.try_into().ok()?;
    let pedido = [obj, ctx].join("\n");
    let ambiente = [jan, pas].join("\n");
    static LEMBRADAS: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);
    let marcar = |texto: String| async move {
        let mensagens = vec![json!({"role":"system","content":MARCAR}), json!({"role":"user","content":marcar_mensagem(&texto)})];
        state.runtime.complete_json_sized(model, prefs, mensagens, marcar_esquema(), 500, 0.0, cancel).await.ok()
    };
    let raw_pedido = marcar(pedido).await?;
    let lembrada = LEMBRADAS.lock().ok().and_then(|l| l.clone()).filter(|(t, _)| *t == ambiente).map(|(_, r)| r);
    let raw_ambiente = match lembrada {
        Some(raw) => raw,
        None => {
            let raw = marcar(ambiente.clone()).await?;
            if let Ok(mut l) = LEMBRADAS.lock() { *l = Some((ambiente, raw.clone())); }
            raw
        }
    };
    // Os nomes das duas leituras valem para o texto todo; sensível é só o pedido (pastas não são assunto).
    if aplicar_marcas(&mut a, &raw_pedido)? { return None; }
    aplicar_marcas(&mut a, &raw_ambiente)?;
    ambiente_separar(a)
}

/// Instrução para a nuvem no plano do Hand.
pub const USAR_MARCADORES_HAND: &str = " Trechos como [USUARIO], [JANELA_1], [PESSOA_1] e [LUGAR_1] foram trocados no computador da pessoa: \
use-os exatamente como estão (com colchetes, maiúsculas e número) nos caminhos, no comando e nos passos; o computador troca de volta antes de executar. \
[USUARIO] é só o nome da pasta pessoal: caminhos como /home/[USUARIO]/Documentos são completos, reais e existem; use-os inteiros (nunca caminhos relativos) e não pergunte por eles. \
Responda somente o objeto JSON com comando (texto), passos (lista de textos) e precisa (texto).";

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
        // Letras que mudam de tamanho em minúsculas (İ: 2 → 3 bytes; K Kelvin: 3 → 1) antes da senha.
        // Antes, a posição achada na cópia em minúsculas caía no meio do "é" (pânico) ou depois
        // dele (a senha seguia sem troca).
        for n in 1..=8 {
            for letra in ["İ", "K"] {
                let antes = letra.repeat(n);
                let s = por_formato(&format!("{antes} senha é Xyz12345 do roteador"));
                assert!(!s.texto.contains("Xyz12345"), "{antes}: {}", s.texto);
            }
        }
    }

    #[test]
    fn ambiente_do_hand_troca_usuario_e_janelas_e_volta() {
        let janelas = vec![("WhatsApp — Joana Ribeiro".to_string(), "zen".to_string()), ("lofi radio".to_string(), "zen".to_string())];
        let mut a = ambiente_por_formato("/home/ana", "move o contrato pra pasta da Joana", &janelas,
            "/home/ana/Documentos (subpastas: Processo Joana Ribeiro, Receitas)", "", true);
        aplicar_marcas(&mut a, r#"{"pessoas":["Joana Ribeiro","Joana"],"lugares":[],"sensivel":false}"#);
        let amb = ambiente_separar(a).unwrap();
        assert_eq!(amb.janelas, "[JANELA_1] (zen); [JANELA_2] (zen)");
        assert_eq!(amb.pastas, "/home/[USUARIO]/Documentos (subpastas: Processo [PESSOA_1], Receitas)");
        assert_eq!(amb.objetivo, "move o contrato pra pasta da [PESSOA_1]");
        assert_eq!(amb.anonimo.restaurar("mv -n \"/home/[USUARIO]/Downloads/contrato.pdf\" \"/home/[USUARIO]/Documentos/Processo [PESSOA_1]/\" ; [JANELA_1]"),
            "mv -n \"/home/ana/Downloads/contrato.pdf\" \"/home/ana/Documentos/Processo Joana Ribeiro/\" ; WhatsApp — Joana Ribeiro");
    }

    #[test]
    fn nome_em_arquivo_troca_e_volta_como_estava() {
        let mut a = por_formato("copia o contrato_carla_menezes.pdf, o da Carla Menezes");
        aplicar_marcas(&mut a, r#"{"pessoas":["Carla Menezes"],"lugares":[],"sensivel":false}"#);
        assert_eq!(a.texto, "copia o contrato_[PESSOA_2].pdf, o da [PESSOA_1]");
        assert_eq!(a.restaurar("cp contrato_[PESSOA_2].pdf · [PESSOA_1]"), "cp contrato_carla_menezes.pdf · Carla Menezes");
    }

    #[test]
    fn titulos_de_janela_so_com_os_nomes_trocados() {
        let janelas = vec![("WhatsApp — Joana Ribeiro".to_string(), "zen".to_string()), ("/home/ana/projetos/ayla : nvim".to_string(), "kitty".to_string())];
        let mut a = ambiente_por_formato("/home/ana", "roda git status no projeto", &janelas, "", "", false);
        aplicar_marcas(&mut a, r#"{"pessoas":["Joana Ribeiro"],"lugares":[],"sensivel":false}"#);
        assert_eq!(ambiente_separar(a).unwrap().janelas, "WhatsApp — [PESSOA_1] (zen); /home/[USUARIO]/projetos/ayla : nvim (kitty)");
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
        assert_eq!(a.texto, "o [PESSOA_1] e o [PESSOA_1] da escola [LUGAR_1]");
        // O primeiro nome sozinho volta como o nome completo (o mesmo marcador).
        assert_eq!(a.restaurar(&a.texto), "o Rafael Tavares e o Rafael Tavares da escola Colegio Santa Maria");
        let mut b = por_formato("a Ana comprou banana pra Ana Clara");
        aplicar_marcas(&mut b, r#"{"pessoas":["Ana","Ana Clara"],"lugares":[],"sensivel":false}"#);
        assert_eq!(b.texto, "a [PESSOA_1] comprou banana pra [PESSOA_1]");
    }
}
