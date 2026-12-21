//! Notas da Athena que podem acompanhar um pedido à nuvem. A Ayla acha as notas do pedido, confere
//! neste computador se têm algo sensível e, se estiverem tranquilas, pergunta antes de enviar
//! (decisão do usuário, 26/11/2026). Sem a resposta, nada sai.
use super::{athena, policy, preferences::Preferences, services::Core, understand::Understanding};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, VecDeque}, path::Path, time::{Duration, Instant}};
use tokio_util::sync::CancellationToken;

/// No máximo duas notas por envio; a leitura local usa até 12 mil caracteres por nota.
pub const MAX_NOTES: usize = 2;
pub const MAX_CHARS: usize = 12_000;
/// Notas aceitas para a nuvem vão inteiras, sem limite (decisão do usuário, 11/12/2026): cortada,
/// a nuvem inventava o meio que faltava ao reescrever. A conferência local lê a nota em partes.
pub const CLOUD_CHARS: usize = usize::MAX;
/// Partes conferidas ao mesmo tempo pelo modelo local.
const LOTE: usize = 2;
/// Trecho repetido entre partes vizinhas: um endereço ou contato partido ao meio também é visto.
const SOBREPOSICAO: usize = 300;

#[derive(PartialEq, Eq)]
pub(crate) struct OfferScope {
    conversation: Option<String>,
    message: [u8; 32],
    edit_of: Option<i64>,
    regenerate: Option<i64>,
}

impl OfferScope {
    pub(crate) fn new(conversation: Option<&str>, message: &str, edit_of: Option<i64>, regenerate: Option<i64>) -> Self {
        Self { conversation: conversation.map(str::to_owned), message: Sha256::digest(message.trim().as_bytes()).into(), edit_of, regenerate }
    }
}

struct PendingOffer {
    id: String,
    created: Instant,
    scope: OfferScope,
    notes: HashMap<String, [u8; 32]>,
}

#[derive(Default)]
pub(crate) struct PendingOffers(VecDeque<PendingOffer>);

impl PendingOffers {
    pub(crate) fn save(&mut self, scope: OfferScope, notes: &[Offered]) -> Result<String, String> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| "Não foi possível preparar a oferta de notas")?;
        let id: String = random.iter().map(|b| format!("{b:02x}")).collect();
        self.0.retain(|offer| offer.created.elapsed() < Duration::from_secs(600));
        if self.0.len() >= 32 { self.0.pop_front(); }
        self.0.push_back(PendingOffer {
            id: id.clone(), created: Instant::now(), scope,
            notes: notes.iter().map(|note| (note.path.clone(), note.fingerprint)).collect(),
        });
        Ok(id)
    }

    pub(crate) fn take(&mut self, id: Option<&str>, scope: &OfferScope, paths: &[String]) -> Result<HashMap<String, [u8; 32]>, String> {
        let error = "A oferta de notas mudou ou expirou. Revise o pedido antes de enviar.";
        let index = self.0.iter().position(|offer| Some(offer.id.as_str()) == id
            && &offer.scope == scope && offer.created.elapsed() < Duration::from_secs(600)).ok_or(error)?;
        let offer = self.0.remove(index).ok_or(error)?;
        let selected: HashMap<_, _> = paths.iter().filter_map(|path| {
            offer.notes.get(path).map(|digest| (path.clone(), *digest))
        }).collect();
        if selected.len() != paths.len() { return Err(error.into()); }
        Ok(selected)
    }
}

pub(super) fn fingerprint(note: &Note) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(note.title.len().to_le_bytes());
    hash.update(note.title.as_bytes());
    hash.update(note.text.as_bytes());
    hash.finalize().into()
}

/// Nota oferecida no cartão: o caminho é a chave da busca (absoluto), usada de novo no envio.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Offered {
    pub title: String,
    pub path: String,
    pub cut: bool,
    #[serde(skip)]
    fingerprint: [u8; 32],
}

#[derive(Debug)]
pub struct Note {
    pub title: String,
    pub path: String,
    pub text: String,
    pub cut: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Kept {
    pub title: String,
    pub reason: String,
}

pub enum Offer {
    /// O pedido não depende de nenhuma nota encontrada.
    None,
    /// Notas tranquilas: a pessoa decide se vão junto. As sensíveis encontradas ficam aqui e são
    /// citadas no cartão (título e motivo).
    Notes(Vec<Offered>, Vec<Kept>),
    /// Uma nota necessária parece sensível: a resposta fica neste computador.
    Kept { title: String, reason: String },
}

/// Corta no limite sem partir caracteres: fica o começo (um terço) e o final, onde costuma estar
/// "de onde a gente parou"; o meio fica neste computador.
pub fn cut(text: &str, limit: usize) -> (String, bool) {
    let total = text.chars().count();
    if total <= limit {
        return (text.to_string(), false);
    }
    let head: String = text.chars().take(limit / 3).collect();
    let tail: String = text.chars().skip(total - (limit - limit / 3)).collect();
    (format!("{head}\n\n[…o meio da nota ficou neste computador…]\n\n{tail}"), true)
}

fn title_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(title, _)| title).to_string()
}

/// Lê a nota só se ela estiver numa raiz visível da Athena (o projeto da conversa, cofres
/// disponíveis e as notas da Ayla) e aparecer na lista dela, que já deixa de fora o que é trancado.
pub fn read(state: &Core, prefs: &Preferences, path: &str, project: Option<&str>) -> Result<Note, String> {
    read_up_to(state, prefs, path, project, MAX_CHARS)
}

/// `read` com outro limite de caracteres (uma nota inteira para reescrever).
pub fn read_up_to(state: &Core, prefs: &Preferences, path: &str, project: Option<&str>, max: usize) -> Result<Note, String> {
    // Ficha de personagem (PDF do cofre): só as páginas dele, em texto.
    if path.starts_with("ficha:") {
        let (title, text) = super::services::ficha_como_texto(state, prefs, path)?;
        let (text, cut) = cut(&text, max);
        return Ok(Note { title, path: path.to_string(), text, cut });
    }
    let full = Path::new(path);
    for root in state.athena_roots(prefs) {
        let visible = match root.kind { "project" => project.is_some_and(|p| root.id == format!("project:{p}")), "vault" => root.available, _ => true };
        if !visible { continue; }
        let Ok(relative) = full.strip_prefix(&root.path) else { continue };
        let relative = relative.to_string_lossy().to_string();
        if !athena::list(&root.path).iter().any(|n| n.path == relative) { continue; }
        let (text, _) = athena::read(&root.path, &relative)?;
        let (text, cut) = cut(&text, max);
        return Ok(Note { title: title_of(&relative), path: path.to_string(), text, cut });
    }
    Err("Essa nota não está mais na Athena".into())
}

/// Pasta da raiz de uma nota oferecida (caminho absoluto ou chave de ficha `ficha:<raiz>|…`).
fn raiz_de(state: &Core, prefs: &Preferences, path: &str, project: Option<&str>) -> Option<std::path::PathBuf> {
    if let Some(resto) = path.strip_prefix("ficha:") {
        let (root, _) = resto.split_once('|')?;
        return state.athena_path(prefs, root).ok();
    }
    state.athena_roots(prefs).into_iter()
        .filter(|r| match r.kind { "project" => project.is_some_and(|p| r.id == format!("project:{p}")), "vault" => r.available, _ => true })
        .map(|r| r.path).filter(|dir| std::path::Path::new(path).starts_with(dir)).max_by_key(|dir| dir.as_os_str().len())
}

/// Raízes que a conversa enxerga: notas da Ayla, cofres disponíveis e o projeto dela.
fn visible_roots(state: &Core, prefs: &Preferences, project: Option<&str>) -> Vec<super::services::AthenaRoot> {
    state.athena_roots(prefs).into_iter().filter(|root| match root.kind { "project" => project.is_some_and(|p| root.id == format!("project:{p}")), "vault" => root.available, _ => true }).collect()
}

/// "O último gancho", "o próximo capítulo": a nota mais avançada da série citada (caminho da busca)
/// e o título da próxima. A busca por semelhança não sabe o que é "último".
/// `hits`: notas que a busca achou (caminhos), para escolher a campanha certa. `skip`: notas criadas
/// pelas outras versões desta resposta (gerar de novo não conta a própria nota como "o último").
pub fn series_note(state: &Core, prefs: &Preferences, message: &str, project: Option<&str>, hits: &[String], skip: &[String]) -> Option<(String, String)> {
    let named = athena::writes_note(message);
    if !named && !athena::asks_sequence(message) {
        return None;
    }
    let mut roots = visible_roots(state, prefs, project);
    // Cofre citado pelo nome ("os ganchos de antaris"): a série é procurada só nele.
    let dito = super::bases::fold(message);
    if roots.iter().any(|root| dito.contains(&super::bases::fold(&root.name))) {
        roots.retain(|root| dito.contains(&super::bases::fold(&root.name)));
    }
    let lists: Vec<Vec<athena::Note>> = roots.iter().map(|root| athena::list(&root.path)).collect();
    let mut all: Vec<(&str, &athena::Note)> = Vec::new();
    let mut base: Vec<&Path> = Vec::new();
    for (root, notes) in roots.iter().zip(&lists) {
        for note in notes {
            if skip.iter().any(|path| Path::new(path) == root.path.join(&note.path)) { continue; }
            all.push((root.id.as_str(), note));
            base.push(&root.path);
        }
    }
    let text = super::bases::fold(message);
    let prefer: Vec<&str> = roots.iter()
        .filter(|root| hits.iter().any(|hit| Path::new(hit).starts_with(&root.path)) || text.contains(&super::bases::fold(&root.name)))
        .map(|root| root.id.as_str()).collect();
    let found = if named { athena::named_in_series(message, &all, &prefer) } else { None };
    let (index, next) = found.or_else(|| athena::latest_in_series(message, &all, &prefer))?;
    Some((base[index].join(&all[index].1.path).to_string_lossy().into_owned(), next))
}

/// Raiz (id e pasta) e caminho relativo de uma nota achada pela busca, se estiver numa raiz visível.
pub fn place(state: &Core, prefs: &Preferences, path: &str, project: Option<&str>) -> Option<(String, std::path::PathBuf, String)> {
    let full = Path::new(path);
    state.athena_roots(prefs).into_iter().filter(|root| match root.kind { "project" => project.is_some_and(|p| root.id == format!("project:{p}")), "vault" => root.available, _ => true })
        .filter_map(|root| { let relative = full.strip_prefix(&root.path).ok()?.to_string_lossy().to_string(); Some((root, relative)) })
        .find(|(root, relative)| athena::list(&root.path).iter().any(|n| n.path == *relative))
        .map(|(root, relative)| (root.id, root.path, relative))
}

const SOBRE: &str = "Você decide se um pedido é sobre o que está nas notas pessoais de quem pede (o mundo, os personagens, as regras e os textos que ela mesma escreveu) ou sobre conhecimento geral de fora delas (história real, mitologia, religião, ciência, outros jogos e obras, tradução, receitas). Um nome igual ao de uma nota não basta: \"quem foi o pirata Bartholomew Roberts na história real\" e \"o leviatã na mitologia bíblica\" são de fora; \"ideias de habilidades pro Barth\", \"o que tem na Catedral das Mariposas\" e \"como funciona o barco no meu rpg\" são das notas. Conselhos gerais e fatos do mundo real são de fora, mesmo quando falam de um tema que ela também tem nas notas (\"dicas gerais para mestrar rpg\", \"como era o combate na idade média\"): o pedido precisa falar do mundo, dos personagens ou dos textos DELA (\"meu\", um nome que só existe nas notas, a conversa sobre eles). Se o pedido não diz que é de fora (real, histórico, folclore de um país, mitologia de uma religião) e as notas dela têm uma pasta inteira desse tema (a pasta e as vizinhas vêm abaixo), é das notas: \"quais lendas existem no mundo?\" com a pasta Lendas dela é das notas. Mas \"o mito da fênix\", \"a hidra na mitologia grega\" e qualquer pedido que diga mito, mitologia, lenda real ou folclore de um povo são de fora. Uma palavra comum do pedido que só coincide com o título não basta: \"a ideia era um guerreiro\" não é sobre a nota \"Ideias\", e \"o combate foi difícil\" não é sobre uma nota \"Combate\"; o pedido precisa falar do que a nota trata. Se a conversa recente ou o projeto da conversa é de outro jogo, sistema ou livro que a nota não cita (por exemplo, a conversa é sobre Tormenta 20 e a nota é de outra campanha), é de fora. Responda notas=true se for das notas.";

/// O pedido cita algo das notas (ficha do personagem ou nota de título, apelido ou nome raro) e é
/// mesmo sobre elas? O computador acha a citação; o modelo local, lendo o começo da nota, desfaz a
/// dúvida entre "a nota Leviatã" e "o leviatã da Bíblia". Sem modelo, a citação basta.
pub async fn cita_e_confirma(state: &Core, prefs: &Preferences, message: &str, recente: &str, ficha: Option<&str>, project: Option<&str>, cancel: &CancellationToken) -> bool {
    let achada = match ficha {
        Some(chave) => read(state, prefs, chave, project).ok().map(|n| (n.title, n.text.chars().take(500).collect::<String>(), String::new())),
        None => match state.nota_citada(prefs, message, recente, project).await {
            Some(n) if n.certa => return true,
            Some(n) => Some((n.titulo, n.inicio, n.contexto)),
            None => None,
        },
    };
    if std::env::var("AYLA_AVAL_DEPURAR").is_ok() { eprintln!("  citada: {:?}", achada.as_ref().map(|(t, _, o)| (t, o))); }
    let Some((titulo, inicio, onde)) = achada else { return false };
    confirma(state, prefs, message, recente, &titulo, &inicio, &onde, project, cancel).await
}

/// O modelo local lê o pedido (com a conversa recente) e o começo da nota citada e diz se o pedido
/// é mesmo sobre ela. Sem modelo, a citação basta.
#[allow(clippy::too_many_arguments)]
async fn confirma(state: &Core, prefs: &Preferences, message: &str, recente: &str, titulo: &str, inicio: &str, onde: &str, project: Option<&str>, cancel: &CancellationToken) -> bool {
    let Ok(models) = state.models() else { return true };
    let Ok(model) = super::models::choose(&models, super::models::Capability::Text, state.budget(prefs), prefs.context_tokens, None) else { return true };
    let schema = json!({"type":"object","properties":{"notas":{"type":"boolean"}},"required":["notas"],"additionalProperties":false});
    let mut conversa = if recente.trim().is_empty() { String::new() } else { format!("Conversa recente:\n{recente}\n\n") };
    if let Some(p) = project.and_then(|id| state.store.lock().ok()?.project(id).ok().flatten()) {
        conversa = format!("Projeto da conversa: {}{}\n\n{conversa}", p.name, if p.description.trim().is_empty() { String::new() } else { format!(" ({})", p.description.trim()) });
    }
    let content = format!("{conversa}Pedido: {message}\n\nNota dela com o mesmo nome, \"{titulo}\". {onde}\nComeça assim:\n{inicio}");
    let messages = vec![json!({"role":"system","content":SOBRE}), json!({"role":"user","content":content})];
    match state.runtime.complete_json(&model, prefs, messages, schema, cancel).await {
        Ok(raw) => {
            if std::env::var("AYLA_AVAL_DEPURAR").is_ok() { eprintln!("  desempate: {raw}"); }
            serde_json::from_str::<Value>(&raw).ok().and_then(|v| v["notas"].as_bool()).unwrap_or(true)
        }
        Err(_) => true,
    }
}

const CHECK: &str = "Você confere se uma nota pessoal pode ir para um serviço na nuvem. Responda sensivel=true somente se a nota tiver dado real e sensível de pessoas reais: documentos, contatos (telefone, e-mail, endereço de verdade), senhas, tokens ou chaves de acesso de contas reais, saúde, finanças dela (cartão, banco, saldo, salário), assuntos jurídicos, intimidade ou informação confidencial de trabalho. Ficção (personagens, mundos, campanhas, sessões e ganchos de RPG, histórias), estudos, ideias e conhecimento geral não são sensíveis, mesmo com nomes de personagens ou com senhas, cartões, bancos e endereços que fazem parte da história (a senha de uma porta mágica, o banco de uma cidade inventada). Em motivo, diga em poucas palavras o que é sensível (vazio se não for).";

/// O que torna a nota sensível, ou `None` se estiver tranquila. Primeiro as barreiras fixas; depois
/// o modelo local lê a nota. Sem modelo para conferir, a nota não sai.
pub async fn sensitive(state: &Core, prefs: &Preferences, note: &Note, cancel: &CancellationToken) -> Option<String> {
    if let Some(reason) = policy::certain_reason(&note.text) {
        return Some(format!("tem {reason}"));
    }
    let Ok(models) = state.models() else { return Some("não há modelo local para conferir".into()) };
    let Ok(model) = super::models::choose(&models, super::models::Capability::Text, state.budget(prefs), prefs.context_tokens, None)
        else { return Some("não há modelo local para conferir".into()) };
    let schema = json!({"type":"object","properties":{"sensivel":{"type":"boolean"},"motivo":{"type":"string","maxLength":120}},"required":["sensivel","motivo"],"additionalProperties":false});
    // Cada parte cabe no contexto do modelo local (instruções e resposta à parte, ~2,5 caracteres por token).
    let contexto = state.runtime.context_for(&model, prefs) as usize;
    let cabe = (contexto.saturating_sub(1_024) * 5 / 2).max(2_000);
    let partes = partes(&note.text, cabe);
    let total = partes.len();
    // Em lotes; para no primeiro trecho sensível (ou que não deu para conferir).
    for (l, lote) in partes.chunks(LOTE).enumerate() {
        let vereditos = futures_util::future::join_all(lote.iter().enumerate().map(|(i, parte)| {
            let rotulo = if total > 1 { format!(" (parte {} de {total})", l * LOTE + i + 1) } else { String::new() };
            let content = format!("Nota \"{}\"{rotulo}:\n\n{parte}", note.title);
            let messages = vec![json!({"role":"system","content":CHECK}), json!({"role":"user","content":content})];
            let (model, schema) = (&model, schema.clone());
            async move { verdict(state.runtime.complete_json(model, prefs, messages, schema, cancel).await.ok().as_deref()) }
        })).await;
        if let Some(motivo) = vereditos.into_iter().flatten().next() { return Some(motivo); }
    }
    None
}

/// Texto em partes de até `max` caracteres, cortadas em quebra de linha quando dá, com as últimas
/// `SOBREPOSICAO` letras de cada parte repetidas no começo da seguinte.
pub fn partes(texto: &str, max: usize) -> Vec<String> {
    let letras: Vec<char> = texto.chars().collect();
    if letras.len() <= max { return vec![texto.to_string()]; }
    let mut lista = Vec::new();
    let mut inicio = 0;
    while inicio < letras.len() {
        let mut fim = (inicio + max).min(letras.len());
        if fim < letras.len() {
            // Recua até uma quebra de linha na segunda metade da parte.
            if let Some(q) = (inicio + max / 2..fim).rev().find(|&i| letras[i] == '\n') { fim = q + 1; }
        }
        lista.push(letras[inicio..fim].iter().collect());
        if fim == letras.len() { break; }
        inicio = fim.saturating_sub(SOBREPOSICAO).max(inicio + 1);
    }
    lista
}

/// Resposta do modelo → motivo para manter local (sem resposta válida, mantém).
pub fn verdict(raw: Option<&str>) -> Option<String> {
    let value: Value = raw.and_then(|r| serde_json::from_str(r).ok()).unwrap_or(Value::Null);
    match value["sensivel"].as_bool() {
        Some(false) => None,
        Some(true) => Some(value["motivo"].as_str().map(str::trim).filter(|m| !m.is_empty()).unwrap_or("o modelo local achou dado pessoal").to_string()),
        None => Some("não consegui conferir a nota".into()),
    }
}

/// Notas que o pedido usa, conferidas neste computador.
pub async fn offer(state: &Core, prefs: &Preferences, message: &str, recente: &str, plan: &Understanding, project: Option<&str>, skip: &[String], cancel: &CancellationToken) -> Offer {
    if plan.offline || plan.design || plan.ficha {
        return Offer::None;
    }
    // Agenda é dado da Athena, sem notas; mas "o que tem no meu todo do wilderfeast?" cita uma nota
    // pelo nome e o entendimento (sobretudo o da nuvem, que traduz "todo" por "lista de tarefas")
    // marca agenda. Com citação forte de uma nota, ela vale.
    let agenda = plan.agenda || plan.intencao == "agenda";
    if agenda && state.nota_citada(prefs, message, recente, project).await.is_none() {
        return Offer::None;
    }
    // O personagem citado tem ficha num cofre: ela vem primeiro (o que ele é de fato, não as notas
    // que só citam o nome). Decisão do usuário, 10/12/2026.
    let ficha = super::services::ficha_citada(state, prefs, message);
    // Usa as notas: o entendimento marcou; "o último gancho"; ou o pedido cita com clareza algo
    // que está nelas (o entendimento não sabe o que há nas notas da pessoa; o computador sabe).
    let conversa = agenda || matches!(plan.intencao.as_str(), "" | "conversa" | "nota");
    let consultar = if plan.consult && ficha.is_none() && !athena::asks_sequence(message) {
        // O entendimento marcou consultar sem saber o que há nas notas. Se o que puxaria uma nota é
        // uma citação forte mas não certa ("a ideia era um vampiro…" → a nota "Ideias"), o modelo
        // confere com a conversa (relato do usuário, 16/12/2026). Sem citação, segue como antes.
        match state.nota_citada(prefs, message, recente, project).await {
            Some(n) if !n.certa => confirma(state, prefs, message, recente, &n.titulo, &n.inicio, &n.contexto, project, cancel).await,
            _ => true,
        }
    } else {
        plan.consult || athena::asks_sequence(message)
            || (conversa && cita_e_confirma(state, prefs, message, recente, ficha.as_deref(), project, cancel).await)
    };
    if !consultar {
        return Offer::None;
    }
    let found = state.notes_context(prefs, &plan.query(message), message, recente, plan.collection, project, cancel).await;
    let hits: Vec<String> = found.iter().map(|(_, _, path)| path.clone()).collect();
    let mut paths: Vec<String> = series_note(state, prefs, message, project, &hits, skip).map(|(path, _)| path).into_iter().collect();
    if let Some(ficha) = ficha { paths.insert(0, ficha); }
    // A ficha ou o gancho decidem o cofre: as outras notas vêm do mesmo (o "Ganchos" do outro RPG não entra).
    let raiz = paths.first().and_then(|p| raiz_de(state, prefs, p, project));
    for (_, _, path) in found {
        let mesma = raiz.as_ref().is_none_or(|r| std::path::Path::new(&path).starts_with(r));
        if mesma && !paths.contains(&path) && !skip.contains(&path) { paths.push(path); }
    }
    // A busca devolve as mais parecidas primeiro; confere até quatro para achar duas tranquilas.
    let (mut offered, mut kept) = (Vec::new(), Vec::new());
    for path in paths.into_iter().take(MAX_NOTES + 2) {
        if offered.len() == MAX_NOTES { break; }
        let Ok(note) = read_up_to(state, prefs, &path, project, CLOUD_CHARS) else { continue };
        match sensitive(state, prefs, &note, cancel).await {
            Some(reason) => kept.push(Kept { title: note.title, reason }),
            None => {
                let fingerprint = fingerprint(&note);
                offered.push(Offered { title: note.title, path: note.path, cut: note.cut, fingerprint });
            }
        }
    }
    if !offered.is_empty() { return Offer::Notes(offered, kept); }
    match kept.into_iter().next() {
        Some(first) => Offer::Kept { title: first.title, reason: first.reason },
        None => Offer::None,
    }
}

/// O que vai junto do pedido para a nuvem.
pub fn block(notes: &[Note]) -> String {
    let mut out = String::from("\n\n---\nNotas da pessoa na Athena, enviadas com a permissão dela para este pedido (use-as como base):");
    for note in notes {
        out.push_str(&format!("\n\n## {}\n\n{}", note.title, note.text.trim()));
        
    }
    out
}

/// Antes do envio, confere novamente a versão atual de cada nota neste computador.
pub(super) async fn confirmed(
    state: &Core,
    prefs: &Preferences,
    paths: &[String],
    project: Option<&str>,
    cancel: &CancellationToken,
    selected: &HashMap<String, [u8; 32]>,
) -> Result<Vec<Note>, String> {
    if paths.len() > MAX_NOTES {
        return Err("Envie até duas notas por pedido".into());
    }
    let mut notes = Vec::with_capacity(paths.len());
    for path in paths {
        let note = read_up_to(state, prefs, path, project, CLOUD_CHARS)?;
        if selected.get(path) != Some(&fingerprint(&note)) {
            return Err("Uma nota mudou desde a revisão. Revise o pedido antes de enviar.".into());
        }
        if let Some(reason) = sensitive(state, prefs, &note, cancel).await {
            return Err(format!("A nota \"{}\" fica neste computador: {reason}.", note.title));
        }
        notes.push(note);
    }
    Ok(notes)
}

/// Notas criadas pelas outras versões da resposta (ao gerar de novo ou editar), pelo caminho.
pub fn sibling_paths(state: &Core, conversation: Option<&str>, edit_of: Option<i64>, regenerate: Option<i64>) -> Vec<String> {
    let (Some(conversation), true) = (conversation, edit_of.is_some() || regenerate.is_some()) else { return Vec::new() };
    let Ok(db) = state.store.lock() else { return Vec::new() };
    let Ok((placement, _)) = db.placement(conversation, edit_of, regenerate) else { return Vec::new() };
    db.sibling_notes(conversation, &placement).unwrap_or_default().iter().filter_map(|n| n["note"].as_str().map(str::to_string)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nota_longa_e_conferida_em_partes_que_cobrem_tudo() {
        let linha = "O grupo atravessa a ilha e conversa ao redor da fogueira.\n";
        let texto = format!("{}Telefone 11 98765-4321\n{}", linha.repeat(150), linha.repeat(150));
        assert_eq!(partes("curta", 2_000), vec!["curta"]);
        let lista = partes(&texto, 2_000);
        assert!(lista.len() > 4 && lista.iter().all(|p| p.chars().count() <= 2_000));
        assert!(lista[..lista.len() - 1].iter().all(|p| p.ends_with('\n')), "corta em quebra de linha");
        // Sem buraco: o fim de cada parte reaparece no começo da seguinte.
        for par in lista.windows(2) {
            let cauda: String = par[0].chars().rev().take(SOBREPOSICAO).collect::<Vec<_>>().into_iter().rev().collect();
            assert!(par[1].starts_with(&cauda), "sobreposição entre partes");
        }
        assert!(lista.iter().any(|p| p.contains("Telefone 11 98765-4321")), "o contato aparece inteiro numa parte");
        assert!(lista.last().unwrap().ends_with(linha), "vai até o fim");
    }

    #[test]
    fn oferta_vale_para_o_pedido_e_as_notas_exatas_uma_vez() {
        let mut offers = PendingOffers::default();
        let scope = || OfferScope::new(Some("conversa"), "Escreva um resumo", Some(3), None);
        let note = Offered { title: "Nota".into(), path: "/notas/Nota.md".into(), cut: false, fingerprint: [7; 32] };
        let paths = vec![note.path.clone()];
        let id = offers.save(scope(), std::slice::from_ref(&note)).unwrap();
        let other = OfferScope::new(Some("conversa"), "Escreva um resumo", Some(4), None);
        assert!(offers.take(Some(&id), &other, &paths).is_err());
        assert!(offers.take(Some(&id), &scope(), &["/notas/Outra.md".into()]).is_err());
        let id = offers.save(scope(), &[note]).unwrap();
        assert_eq!(offers.take(Some(&id), &scope(), &paths).unwrap()[&paths[0]], [7; 32]);
        assert!(offers.take(Some(&id), &scope(), &paths).is_err());
    }

    #[test]
    fn corta_sem_partir_acentos_e_avisa() {
        assert_eq!(cut("abcdefghi", 6), ("ab\n\n[…o meio da nota ficou neste computador…]\n\nfghi".to_string(), true));
        assert_eq!(cut("ççççãããã", 3).0.chars().filter(|c| *c == 'ç' || *c == 'ã').count(), 3, "sem partir acentos");
        assert_eq!(cut("ação", 10), ("ação".to_string(), false));
        let text = block(&[Note { title: "Gancho 3".into(), path: "/x/Gancho 3.md".into(), text: "O barco some.\n".into(), cut: true }]);
        assert!(text.contains("## Gancho 3\n\nO barco some.") );
    }

    #[test]
    fn sem_resposta_valida_a_nota_fica() {
        assert_eq!(verdict(Some(r#"{"sensivel":false,"motivo":""}"#)), None);
        assert_eq!(verdict(Some(r#"{"sensivel":true,"motivo":"endereço da avó"}"#)).as_deref(), Some("endereço da avó"));
        assert!(verdict(Some(r#"{"sensivel":true,"motivo":"  "}"#)).is_some());
        assert!(verdict(Some("texto")).is_some() && verdict(None).is_some());
    }
}
