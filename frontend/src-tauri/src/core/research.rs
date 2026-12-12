//! O Automático classifica o texto no computador antes de acessar a conta na nuvem.
use super::{athena, iris, organs, policy, reminders};
use serde_json::{json, Value};

fn words(message: &str) -> String {
    let mut text = String::from(" ");
    for c in message.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ã' | 'â' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_alphanumeric() { text.push(c); }
        else if !text.ends_with(' ') { text.push(' '); }
    }
    text.push(' ');
    text
}

/// Sempre local: dados sensíveis, órgãos, notas, lembretes, arquivos e pedidos para não usar a internet.
pub fn private_or_local(message: &str) -> bool {
    let text = words(message);
    let any = |terms: &[&str]| terms.iter().any(|term| text.contains(term));
    policy::suspect_content(message) || organs::finance_question(message) || super::fichas::pedido(message)
        || athena::note_request(message) || reminders::is_request(message) || super::rotinas::pedido(message)
        || super::estilo::pede_atualizar(message)
        || iris::comparison_question(message)
        || any(&[" que criei ", " eu criei ", " que escrevi ", " que conversamos ", " nas notas ",
            " no cofre ", " na pasta ", " no projeto ", " athena ", " iris ", " obsidian ",
            " anexo ", " anexado ", " nesta conversa ", " sem pesquisar ", " sem internet ",
            " nao pesquise ", " nao procure ", " nao busque ", " nao pesquisa ", " nao procura ",
            " sem usar a internet ", " sem usar a web ", " nao quero ", " nao me ", " somente local ", " so local ", " em anexo ", " confidencial ", " privado ", " particular ",
            " paciente ", " endereco ", " mora na ", " moro ", " telefone ", " chave de api ",
            " que te mandei ", " que enviei ", " aqui na conversa ", " que discutimos "])
        || super::memory::explicit_command(message)
        || own_data(&text)
}

/// Mensagem anterior com dado de fato da pessoa (sensível, finanças, contato, saúde…). Não conta a
/// intenção do pedido (nota, ficha, lembrete, Athena): isso decide onde responder, não o que é privado.
/// `anonimizada`: a troca vai anonimizada (Automático), então contato e endereço saem pelos
/// marcadores; finanças, saúde e o que é confidencial continuam retidos.
fn personal_turn(message: &str, anonimizada: bool) -> bool {
    let text = words(message);
    policy::certain_reason(message).is_some() || organs::finance_question(message)
        || [" confidencial ", " paciente ", " chave de api ", " salario ", " diagnostico ", " prontuario "]
            .iter().any(|term| text.contains(term))
        || (!anonimizada && [" endereco ", " mora na ", " moro ", " telefone ", " cpf "].iter().any(|term| text.contains(term)))
}

/// A resposta leu dados guardados neste computador: notas ou arquivos (fontes sem link), ficha ou Hand.
fn private_extras(raw: Option<&str>) -> bool {
    let Some(extras) = raw.and_then(|r| serde_json::from_str::<Value>(r).ok()) else { return false };
    ["ficha", "ficha_ref", "hand"].iter().any(|k| !extras[*k].is_null())
        || extras["sources"].as_array().is_some_and(|list| list.iter().any(|s| s["url"].as_str().is_none_or(str::is_empty)))
}

/// Trocas anteriores que podem acompanhar um envio à nuvem (decisão do usuário, 27/11/2026).
/// Vão em pares pergunta/resposta. Um par já respondido na nuvem vai de novo sem conferência (já foi
/// compartilhado); um par respondido neste computador não pode ter arquivos, notas/arquivos lidos,
/// ficha, Hand nem dado de fato da pessoa (pelo formato, como em notas; palavras de ficção não contam). Os pares retidos são contados
/// para a Ayla perguntar antes de enviar sem eles.
/// `anonimizada`: no Automático as trocas vão anonimizadas no computador (decisão de 03/12/2026).
/// Uma resposta da nuvem a um pedido anonimizado (`cloud_anonimo`) tem os dados de volta: é
/// conferida como as respostas deste computador.
/// Origem de uma resposta da nuvem feita com o pedido anonimizado.
pub const ORIGEM_ANONIMA: &str = "cloud_anonimo";

pub fn cloud_history(turns: &[super::store::HistoryTurn], anonimizada: bool) -> (Vec<(String, String)>, usize) {
    let (mut sent, mut held) = (Vec::new(), 0);
    let mut index = 0;
    while index < turns.len() {
        // Um par começa na pergunta; uma resposta solta (corte do limite) vale sozinha.
        let pair: &[super::store::HistoryTurn] = if turns[index].role == "user" && turns.get(index + 1).is_some_and(|t| t.role == "assistant") {
            &turns[index..index + 2]
        } else { &turns[index..index + 1] };
        index += pair.len();
        let cloud = pair.iter().any(|t| t.role == "assistant" && t.origin.as_deref().is_some_and(|o| o.starts_with("cloud") && o != ORIGEM_ANONIMA));
        // O que já foi compartilhado com a nuvem continua podendo ir.
        // Resposta de uma extensão local: nunca acompanha um envio à nuvem.
        let privado = pair.iter().any(|t| t.origin.as_deref() == Some(super::services::extensoes::ORIGEM));
        let public = !privado && (cloud || pair.iter().all(|t| !t.files && !private_extras(t.extras.as_deref()) && !personal_turn(&t.content, anonimizada)));
        if public { sent.extend(pair.iter().map(|t| (t.role.clone(), t.content.clone()))); } else { held += 1; }
    }
    (sent, held)
}

/// "minhas notas", "meu arquivo", "minha conta"…: dados guardados da pessoa.
fn own_data(text: &str) -> bool {
    const OWN: [&str; 4] = [" meu ", " meus ", " minha ", " minhas "];
    const DATA: [&str; 30] = ["nota", "pasta", "arquivo", "documento", "projeto", "conversa", "cofre", "foto",
        "imagem", "video", "email", "mensage", "conta", "saldo", "senha", "exame", "dado", "historico",
        "planilha", "codigo", "computador", "contato", "agenda", "calendario", "cpf", "rg", "salario",
        "diagnostico", "prontuario", "npc"];
    OWN.iter().filter_map(|own| text.find(own).map(|i| &text[i + own.len()..]))
        .any(|after| after.split_whitespace().take(3).any(|word| DATA.iter().any(|d| word.starts_with(d))))
}

/// Link de site no pedido ("https://…", "www.…"): ler a página exige a pesquisa na web.
pub fn has_link(message: &str) -> bool {
    message.split(|c: char| c.is_whitespace() || "()<>[]\"'".contains(c)).any(|word| {
        let lower = word.to_lowercase();
        let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")).or_else(|| lower.strip_prefix("www."));
        rest.is_some_and(|r| r.split(['/', '?', '#']).next().is_some_and(|host| host.contains('.') && host.len() > 3))
    })
}

#[tauri::command]
pub fn suggests_web_search(message: &str) -> bool {
    if private_or_local(message) { return false; }
    if has_link(message) { return true; }
    let text = words(message);
    let any = |terms: &[&str]| terms.iter().any(|term| text.contains(term));
    let search = any(&[" pesquise ", " pesquisa na ", " pesquisa sobre ", " pesquisar ", " procura ",
        " procure ", " procurar ", " busque ", " busca ", " buscar ", " buscando ", " encontre ",
        " na internet ", " na web ", " com fontes ", " com links ", " onde comprar ", " onde assistir ",
        " ultimas noticias ", " noticias de hoje ", " previsao do tempo ", " preco atual ",
        " versao mais recente ", " ultima versao ", " cotacao de hoje ", " que horas joga ", " horario de hoje ", " noticias recentes ", " em cartaz ", " placar de hoje "]);
    let recommend = any(&[" indica ", " indique ", " recomenda ", " recomende ", 
        " recomendacoes ", " sugira ", " sugere ", " sugestoes de ", " qual o melhor ", " quais os melhores "]);
    let resource = any(&[" youtube ", " video ", " videos ", " links ", " link ", " tutoriais ",
        " artigos ", " documentacao ", " cursos ", " podcasts ", " sites ", " opcoes "]);
    search || recommend || resource && any(&[" manda ", " mande ", " envia ", " envie ", " quero ",
        " preciso ", " encontra ",  " tem ", " onde ", " mostre ", " mostra ", " qual ", " quais "])
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AutoRoute { Local, Cloud, Search, Ask }

fn public_route(message: &str) -> AutoRoute {
    if suggests_web_search(message) { AutoRoute::Search } else { AutoRoute::Cloud }
}

/// Automático: entende o pedido (na nuvem, anonimizado; ou no modelo local) e classifica a
/// privacidade pelo sentido. Dado inequívoco (trava) e assunto sensível ficam locais; dado pessoal
/// comum vai anonimizado; sem entendimento ou em dúvida, a pessoa escolhe (`Ask`).
/// O entendimento fica guardado para a resposta usar na busca.
pub async fn automatic_route(state: &super::services::Core, prefs: &super::preferences::Preferences,
    message: &str, recent: &str, cancel: &tokio_util::sync::CancellationToken) -> AutoRoute {
    use super::understand::{guard, understand, Privacy};
    if guard(message) { return AutoRoute::Local; }
    let Ok(models) = state.models() else { return AutoRoute::Ask };
    let Ok(model) = super::models::choose(&models, super::models::Capability::Text, state.budget(prefs), prefs.context_tokens, None)
        else { return AutoRoute::Ask };
    // Entendimento pela nuvem (decisão de 03/12/2026): o pedido e a conversa recente vão
    // anonimizados no computador; assunto sensível ou pedido para ficar local não sai daqui.
    // Sem nuvem, sem resposta dela ou com falha, o modelo local entende (reserva e modo offline).
    let pela_nuvem = match entender_na_nuvem(state, prefs, &model, message, recent, cancel).await {
        Nuvem::Entendeu(u) => Some(u),
        Nuvem::Sensivel => {
            // Fica local, mas a resposta ainda precisa saber o que fazer (sem perguntar de novo).
            if let Some(u) = understand(state, &model, prefs, json!(message), recent, cancel).await {
                if let Ok(mut kept) = state.understood.lock() { *kept = Some((message.to_string(), u)); }
            }
            return AutoRoute::Local;
        }
        Nuvem::Indisponivel => None,
    };
    let found = match pela_nuvem {
        Some(u) => u,
        None => { let Some(u) = understand(state, &model, prefs, json!(message), recent, cancel).await else { return AutoRoute::Ask }; u }
    };
    // A agenda é dado da Athena: fica neste computador em qualquer modo. Pedidos ao computador
    // (Hand) também. Designs são montados pelo
    // modelo local e guardados na Iris.
    // O conteúdo vem deste computador (ferramentas, como as abas do navegador): a nuvem escreve
    // com os itens enviados, sem pesquisa na web (que descartava links que ela não conferiu).
    // Links colados no pedido não forçam pesquisa: o entendimento marca pesquisa_publica quando
    // é para ler a página, e não quando são dados para usar ("inclui esses 2 links").
    // Fichas, agenda, finanças e arquivos dela também ficam (pela intenção entendida, não por palavras).
    let local = matches!(found.intencao.as_str(), "ficha" | "agenda" | "financas" | "arquivos" | "computador");
    let route = if local || found.offline || found.agenda || found.design || found.computador || found.ficha { AutoRoute::Local } else { match found.privacy {
        Privacy::Search if found.ferramentas => AutoRoute::Cloud,
        Privacy::Search => AutoRoute::Search,
        Privacy::Public => AutoRoute::Cloud,
        // Dado pessoal que a anonimização tirou (nomes, contatos, endereços): a resposta também vai
        // anonimizada (decisão de 03/12/2026). O que pede as notas ou arquivos dela fica.
        Privacy::Local if found.nuvem && !found.consult => AutoRoute::Cloud,
        Privacy::Local => AutoRoute::Local,
        Privacy::Doubt => AutoRoute::Ask,
    } };
    if let Ok(mut kept) = state.understood.lock() { *kept = Some((message.to_string(), found)); }
    route
}

pub enum Nuvem { Entendeu(super::understand::Understanding), Sensivel, Indisponivel }

/// Pedido para não usar a internet ou a nuvem, ou marcado como privado: nem o entendimento sai.
pub fn pede_local(message: &str) -> bool {
    let text = words(message);
    [" sem internet ", " sem usar internet ", " sem usar a internet ", " sem usar nuvem ", " sem usar a web ", " sem pesquisar ", " sem nuvem ", " sem usar a nuvem ",
     " nao use a nuvem ", " nao usa a nuvem ", " nao manda pra nuvem ", " nao mande pra nuvem ", " offline ", " somente local ",
     " so local ", " so no computador ", " confidencial ", " privado "]
        .iter().any(|t| text.contains(t))
}

/// Entende o pedido na nuvem conectada, anonimizado no computador.
pub async fn entender_na_nuvem(state: &super::services::Core, prefs: &super::preferences::Preferences, model: &super::models::Model,
    message: &str, recent: &str, cancel: &tokio_util::sync::CancellationToken) -> Nuvem {
    use super::policy::UsageMode;
    if prefs.usage_mode == UsageMode::LocalOnly || prefs.cloud_platform().is_none() { return Nuvem::Indisponivel; }
    if pede_local(message) { return Nuvem::Sensivel; }
    let Some(preparado) = super::anonimizar::preparar(state, model, prefs, message, recent, cancel).await else { return Nuvem::Indisponivel };
    if preparado.sensivel { return Nuvem::Sensivel; }
    let Some((api, base, secret, modelo)) = state.nuvem_do_entendimento(prefs).await else { return Nuvem::Indisponivel };
    match super::understand::understand_cloud(api, &base, &secret, &modelo, None, &preparado.mensagem, &preparado.recente, cancel).await {
        Some(mut u) => {
            // As palavras-chave servem para buscar nas notas, neste computador: com os dados de volta.
            u.keywords = u.keywords.iter().map(|k| preparado.anonimo.restaurar(k)).collect();
            u.nuvem = true;
            Nuvem::Entendeu(u)
        }
        None => Nuvem::Indisponivel,
    }
}

/// Escolha feita pela pessoa depois da pergunta. O que é sempre local continua local.
pub fn confirmed_route(message: &str, choice: &str) -> AutoRoute {
    if super::understand::guard(message) { return AutoRoute::Local; }
    match choice {
        "search" => AutoRoute::Search,
        "cloud" => public_route(message),
        _ => AutoRoute::Local,
    }
}

/// Classifica antes do envio, para a interface perguntar quando houver dúvida.
#[tauri::command]
pub async fn automatic_check(state: tauri::State<'_, super::services::Core>, message: String, project: Option<String>, conversation: Option<String>, edit_of: Option<i64>, regenerate: Option<i64>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let token = tokio_util::sync::CancellationToken::new();
    if super::understand::guard(&message) {
        return Ok(json!({"route": "local", "search": false}));
    }
    // Extensão local: sempre neste computador.
    if super::services::extensoes::local(&message) {
        return Ok(json!({"route": "local", "search": false}));
    }
    // Resposta à pergunta do Hand ("pela Ayla"): neste computador.
    if super::services::hand::segue_hand(&state, conversation.as_deref(), edit_of, regenerate, &message) {
        return Ok(json!({"route": "local", "search": false}));
    }
    // Mudança na ficha de que a resposta anterior tratou: fica neste computador, como as fichas.
    if super::services::segue_ficha(&state, conversation.as_deref(), edit_of, regenerate, &message) {
        return Ok(json!({"route": "local", "search": false}));
    }
    // O classificador usa o modelo local: espera a vez como as respostas.
    let _gate = state.take_gate(&token, || {}).await?;
    let route = automatic_route(&state, &prefs, &message, &super::services::conversa_recente(&state, conversation.as_deref(), edit_of, regenerate), &token).await;
    // O pedido usa notas da Athena: elas só vão junto se estiverem tranquilas e a pessoa aceitar.
    let plan = state.understood.lock().ok().and_then(|kept| kept.clone()).filter(|(m, _)| *m == message).map(|(_, plan)| plan);
    // Com o entendimento, a pesquisa é a decisão dele; sem, as palavras do pedido sugerem.
    let search = route == AutoRoute::Search || (plan.is_none() && suggests_web_search(&message));
    // Pedido ao computador (Hand): sem notas junto, neste computador.
    if plan.as_ref().is_some_and(|p| p.computador) { return Ok(json!({"route": "local", "search": false})); }
    // Tarefas feitas antes da resposta (lembrete, rotina, estilo, busca de imagens, nota nova sem
    // consultar as notas): sem cartão de escolha nem notas oferecidas; cada uma usa a nuvem por si.
    if plan.as_ref().is_some_and(|p| matches!(p.intencao.as_str(), "lembrete" | "rotina" | "estilo" | "imagens") || (p.intencao == "nota" && !p.consult)) {
        return Ok(json!({"route": "local", "search": false}));
    }
    if let Some(plan) = plan {
        use super::note_offer::{offer, Offer};
        let skip = super::note_offer::sibling_paths(&state, conversation.as_deref(), edit_of, regenerate);
        let recente = super::services::conversa_recente(&state, conversation.as_deref(), edit_of, regenerate);
        match offer(&state, &prefs, &message, &recente, &plan, project.as_deref(), &skip, &token).await {
            Offer::Notes(notes, kept) => {
                let scope = super::note_offer::OfferScope::new(conversation.as_deref(), &message, edit_of, regenerate);
                let id = state.note_offers.lock().map_err(|_| "Ofertas de notas ocupadas")?.save(scope, &notes)?;
                return Ok(json!({"route": "notes", "notes": notes, "kept": kept, "search": search, "note_offer": id}));
            }
            Offer::Kept { title, reason } => return Ok(json!({"route": "local", "search": false,
                "notice": format!("A nota \"{title}\" ficou neste computador ({reason}), então a resposta também fica.")})),
            Offer::None => {}
        }
    }
    let name = match route { AutoRoute::Local => "local", AutoRoute::Cloud => "cloud", AutoRoute::Search => "search", AutoRoute::Ask => "ask" };
    // Trocas anteriores com dado da pessoa: pergunta antes de enviar sem elas.
    if matches!(route, AutoRoute::Cloud | AutoRoute::Search) {
        if let Some(conversation) = conversation.as_deref() {
            let held = state.store.lock().ok().and_then(|db| {
                let (placement, _) = db.placement(conversation, edit_of, regenerate).ok()?;
                db.history_turns(conversation, placement.parent, prefs.history_messages, prefs.history_chars).ok()
            }).map(|turns| cloud_history(&turns, true).1).unwrap_or(0);
            if held > 0 { return Ok(json!({"route": "ask", "search": search, "held": held})); }
        }
    }
    Ok(json!({"route": name, "search": search}))
}

/// Nuvem manual: as notas que o pedido usa, conferidas neste computador, para a pessoa decidir se
/// vão junto. Sem modelo local para entender o pedido, nenhuma nota é oferecida.
#[tauri::command]
pub async fn cloud_notes_check(state: tauri::State<'_, super::services::Core>, message: String, project: Option<String>, conversation: Option<String>, edit_of: Option<i64>, regenerate: Option<i64>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let token = tokio_util::sync::CancellationToken::new();
    if super::understand::guard(&message) { return Ok(json!({"notes": []})); }
    let Ok(models) = state.models() else { return Ok(json!({"notes": []})) };
    let Ok(model) = super::models::choose(&models, super::models::Capability::Text, state.budget(&prefs), prefs.context_tokens, None)
        else { return Ok(json!({"notes": []})) };
    let _gate = state.take_gate(&token, || {}).await?;
    let recente = super::services::conversa_recente(&state, conversation.as_deref(), edit_of, regenerate);
    let Some(plan) = super::understand::understand(&state, &model, &prefs, json!(message), &recente, &token).await else { return Ok(json!({"notes": []})) };
    use super::note_offer::{offer, Offer};
    let skip = super::note_offer::sibling_paths(&state, conversation.as_deref(), edit_of, regenerate);
    Ok(match offer(&state, &prefs, &message, &recente, &plan, project.as_deref(), &skip, &token).await {
        Offer::Notes(notes, kept) => {
            let scope = super::note_offer::OfferScope::new(conversation.as_deref(), &message, edit_of, regenerate);
            let id = state.note_offers.lock().map_err(|_| "Ofertas de notas ocupadas")?.save(scope, &notes)?;
            json!({"notes": notes, "kept": kept, "note_offer": id})
        }
        Offer::Kept { title, reason } => json!({"notes": [], "notice": format!("A nota \"{title}\" não vai junto ({reason}).")}),
        Offer::None => json!({"notes": []}),
    })
}

const SEARCH_EMPTY: &str = "A pesquisa não encontrou fontes diretas para esse pedido. Tente detalhar o que deseja encontrar.";
const SEARCH_UNFINISHED: &str = "O modelo não concluiu uma pesquisa na web.";
/// A pesquisa terminou sem fontes: a conversa na nuvem ainda pode responder.
pub fn search_came_empty(error: &str) -> bool { error == SEARCH_EMPTY || error == SEARCH_UNFINISHED }

// Apenas a saída final de uma pesquisa concluída pode virar resposta na conversa.
pub fn answer(response: &Value, videos: bool) -> Result<String, String> {
    let missing = SEARCH_EMPTY;
    let items = response["output"].as_array().ok_or(missing)?;
    if !items.iter().any(|item| item["type"] == "web_search_call" && item["status"] == "completed") {
        return Err(SEARCH_UNFINISHED.into());
    }
    let mut paragraphs = Vec::new();
    for part in items.iter().filter(|item| item["type"] == "message")
        .filter_map(|item| item["content"].as_array()).flatten().filter(|p| p["type"] == "output_text") {
        let Some(text) = part["text"].as_str() else { continue };
        let mut spans = Vec::new();
        let chars: Vec<_> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        for citation in part["annotations"].as_array().into_iter().flatten() {
            if citation["type"] != "url_citation" { continue; }
            let Some(url) = citation["url"].as_str().and_then(|s| reqwest::Url::parse(s).ok()) else { continue };
            if !matches!(url.scheme(), "https" | "http") || !url.username().is_empty() || url.password().is_some() { continue; }
            if videos && !video_url(&url) { continue; }
            let offsets = |key: &str| citation[key].as_u64().and_then(|n| usize::try_from(n).ok()).and_then(|n| chars.get(n).copied());
            if let (Some(start), Some(end)) = (offsets("start_index"), offsets("end_index")) {
                if start <= end { spans.push((start, end, url, citation["title"].as_str().unwrap_or("Fonte"))); }
            }
        }
        if spans.is_empty() { continue; }
        spans.sort_by_key(|s| (s.0,s.1));
        let mut cited = Vec::new();
        let mut extra_link = false;
        let has_link = |s: &str| {
            let lower = s.to_lowercase();
            ["://", "www.", "](", "]:", "]["].iter().any(|marker| lower.contains(marker))
        };
        let mut pos = 0;
        let mut output = String::new();
        for (start,end,url,title) in spans {
            if start < pos { continue; }
            let before = &text[pos..start];
            extra_link |= has_link(before);
            output.push_str(before);
            let label = title.replace(['[',']','\\','\n','\r'], " ");
            let link = format!("[{label}](<{}>)",url.as_str());
            let marked = text[start..end].trim();
            if !marked.is_empty() && !has_link(marked) && !marked.starts_with(['[', '(', '']) {
                output.push_str(&text[start..end]);
            }
            output.push(' ');
            output.push_str(&link);
            if !cited.contains(&link) { cited.push(link); }
            pos = end;
        }
        output.push_str(&text[pos..]);
        if extra_link || has_link(&text[pos..]) {
            paragraphs.push(cited.join("\n\n"));
        } else {
            paragraphs.push(output);
        }
    }
    if paragraphs.is_empty() { return Err(missing.into()); }
    Ok(paragraphs.join("\n\n"))
}

pub fn wants_youtube(message: &str) -> bool {
    let text = words(message);
    text.contains(" youtube ") && (text.contains(" video ") || text.contains(" videos ") ||
        [" no youtube ", " do youtube ", " pelo youtube "].iter().any(|phrase| text.contains(phrase))
        && ![" canal ", " canais ", " playlist ", " playlists ", " documentacao ", " politica ", " politicas ", " regras "].iter().any(|phrase| text.contains(phrase)))
}

fn video_url(url: &reqwest::Url) -> bool {
    let valid_id = |s: &str| s.len() == 11 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    match url.host_str() {
        Some("youtu.be") => valid_id(url.path().trim_start_matches('/')),
        Some("youtube.com" | "www.youtube.com" | "m.youtube.com") =>
            url.path() == "/watch" && url.query_pairs().any(|(k,v)| k == "v" && valid_id(&v))
            || ["/shorts/", "/live/"].iter().any(|p| url.path().strip_prefix(p).is_some_and(valid_id)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    /// Lê o pedido HTTP até o fim dos cabeçalhos (uma leitura só pode vir partida).
    fn ler_cabecalhos(socket: &mut std::net::TcpStream) {
        use std::io::Read;
        let (mut buf, mut lido) = ([0u8; 4096], 0);
        while lido < buf.len() && !buf[..lido].windows(4).any(|w| w == b"\r\n\r\n") {
            match socket.read(&mut buf[lido..]) { Ok(0) | Err(_) => break, Ok(n) => lido += n }
        }
    }
    #[test]
    fn pedido_para_ficar_local_nem_vai_para_o_entendimento_na_nuvem() {
        assert!(pede_local("sem usar internet, me explica recursão"));
        assert!(pede_local("isso é confidencial: o projeto novo da empresa"));
        assert!(!pede_local("monta uma mensagem pro grupo de natal"));
        assert!(!pede_local("quero aula particular de violão"));
    }

    use super::*;
    use serde_json::json;

    fn turn(role: &str, content: &str, origin: Option<&str>) -> crate::core::store::HistoryTurn {
        crate::core::store::HistoryTurn { role: role.into(), content: content.into(), origin: origin.map(str::to_string), extras: None, files: false }
    }

    #[test]
    fn resposta_privada_nunca_acompanha_a_nuvem() {
        let turns = vec![turn("user", "pedido privado", None), turn("assistant", "Encontrei 3 resultados", Some(crate::core::services::extensoes::ORIGEM)),
            turn("user", "qual a capital da França?", None), turn("assistant", "Paris", Some("cloud"))];
        let (sent, held) = cloud_history(&turns, false);
        assert_eq!((sent.len(), held), (2, 1));
        assert!(sent.iter().all(|(_, c)| !c.contains("privado") && !c.contains("Encontrei")));
    }

    #[test]
    fn cloud_history_keeps_public_pairs_and_counts_held_ones() {
        let mut with_file = turn("user", "o que acha deste roteiro?", None);
        with_file.files = true;
        let mut read_note = turn("assistant", "Segundo a sua nota…", None);
        read_note.extras = Some(json!({"sources":[{"id":"nota:Gancho.md","name":"Gancho","pages":[]}]}).to_string());
        let mut created = turn("assistant", "Gancho 10.1 reescrito", None);
        created.extras = Some(json!({"created":[{"title":"Gancho"}],"sources":[{"id":"w","name":"Site","url":"https://exemplo.org"}]}).to_string());
        let turns = vec![
            turn("user", "me ajuda a criar um vilão para a campanha", None), turn("assistant", "Ideias de vilão", Some("cloud")),
            turn("user", "qual é o meu saldo na Moneta?", None), turn("assistant", "R$ 1.234", None),
            with_file, turn("assistant", "Gostei do roteiro", None),
            turn("user", "usa a nota do gancho", None), read_note,
            // Pedido de nota/ficha sem dado pessoal: a intenção não torna a troca privada.
            turn("user", "altera o gancho 10.1 pra mim, com um pescador", None), created,
            turn("user", "meu telefone é 11 98765-4321, decora", None), turn("assistant", "Anotado", None),
            // Ficção com palavras de segredo, respondida localmente, e resposta da nuvem: vão.
            turn("user", "a porta secreta tem uma senha mágica", None), turn("assistant", "A senha é o nome do rei", None),
            turn("user", "e o que eles veem?", None), turn("assistant", "Uma passagem secreta", Some("cloud_search")),
        ];
        let (sent, held) = cloud_history(&turns, false);
        assert_eq!(held, 4, "finanças, arquivo, nota lida e telefone ficam");
        assert_eq!(sent.iter().map(|(_, c)| c.as_str()).collect::<Vec<_>>(),
            ["me ajuda a criar um vilão para a campanha", "Ideias de vilão", "altera o gancho 10.1 pra mim, com um pescador", "Gancho 10.1 reescrito",
             "a porta secreta tem uma senha mágica", "A senha é o nome do rei", "e o que eles veem?", "Uma passagem secreta"]);
        // Resposta solta (cortada pelo limite) sem dado pessoal também vai.
        assert_eq!(cloud_history(&[turn("assistant", "Ideias", Some("cloud"))], false), (vec![("assistant".into(), "Ideias".into())], 0));
        // Anonimizada (Automático): finanças, arquivo, nota lida e dado inequívoco (telefone pelo
        // formato) continuam retidos; endereço dito em palavras vai, pelos marcadores.
        assert_eq!(cloud_history(&turns, true).1, 4);
        // Resposta da nuvem a um pedido anonimizado: tem os dados de volta, então é conferida.
        let anonima = [turn("user", "meu endereco é Rua A 10", None), turn("assistant", "Rua A 10 anotada", Some(ORIGEM_ANONIMA))];
        assert_eq!(cloud_history(&anonima, false).1, 1);
        assert_eq!(cloud_history(&anonima, true).1, 0);
        assert!(search_came_empty(SEARCH_EMPTY) && search_came_empty(SEARCH_UNFINISHED) && !search_came_empty("HTTP 429"));
    }

    #[test]
    fn public_research_is_general_and_private_tasks_stay_local() {
        for message in ["oi ayla, me manda uma receita de frango do youtube", "Me indica três podcasts de história",
            "Quero links para aprender aquarela", "Qual a versão mais recente do Blender?", "Pesquise horários de trem"] {
            assert!(suggests_web_search(message), "{message}");
        }
        // Links colados: ler a página pede a pesquisa na web.
        let marmitas = "https://www.dataninha.com.br/online-ordering\nhttps://nordelli.com.br/\n\nbaseado nesses sites de marmita, queria saber uma estimativa de 60 marmitas por mês";
        assert!(has_link(marmitas) && suggests_web_search(marmitas));
        assert!(suggests_web_search("o que diz www.exemplo.com.br sobre frete?"));
        for message in ["vale a pena o plano?", "versão 1.2.3 do app", "http:// sozinho", "meu email é a@b.com"] {
            assert!(!has_link(message), "{message}");
        }
        // Dado pessoal continua local, mesmo com link.
        assert!(!suggests_web_search("https://banco.com.br meu saldo está certo?"));
        for message in ["Me ajuda a escrever uma história", "Pesquise na minha pasta de NPCs", "Me indica algo com base no meu saldo",
            "Pesquise meu CPF", "Qual NPC que eu criei é o melhor?", "Sem internet, me indica um livro",
            "Me lembra de pesquisar vídeos amanhã", "Pesquise na Athena", "Não me mande vídeos do YouTube"] {
            assert!(!suggests_web_search(message), "{message}");
        }
    }

    #[tokio::test]
    async fn automatic_keeps_unmistakable_data_local_and_asks_without_a_model() {
        let dir = std::env::temp_dir().join(format!("ayla-auto-{}", crate::core::store::id()));
        let state = crate::core::services::Core::open(dir.clone()).unwrap();
        let prefs = state.prefs().unwrap();
        let token = tokio_util::sync::CancellationToken::new();
        for (prompt, expected) in [
            ("Me indica um vídeo. CPF 12345678900", AutoRoute::Local),
            ("Quanto gastei no cartão este mês?", AutoRoute::Local),
            // Sem modelo local para entender o pedido, a pessoa escolhe; nada vai à nuvem sozinho.
            ("Explique como funciona a fotossíntese", AutoRoute::Ask),
            ("Pesquise nas minhas notas uma receita de frango", AutoRoute::Ask),
            ("Qual a melhor dieta para o meu caso?", AutoRoute::Ask),
        ] {
            assert_eq!(automatic_route(&state,&prefs,prompt,"",&token).await,expected,"{prompt}");
        }
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn confirmed_choice_never_overrides_what_is_always_local() {
        assert_eq!(confirmed_route("Qual a melhor dieta para o meu caso?", "cloud"), AutoRoute::Cloud);
        assert_eq!(confirmed_route("Me indica três podcasts de história", "cloud"), AutoRoute::Search);
        assert_eq!(confirmed_route("Qual a melhor dieta para o meu caso?", "search"), AutoRoute::Search);
        assert_eq!(confirmed_route("Qual a melhor dieta para o meu caso?", "local"), AutoRoute::Local);
        for message in ["Pesquise meu CPF 12345678900", "Quanto gastei no cartão este mês?"] {
            assert_eq!(confirmed_route(message, "cloud"), AutoRoute::Local, "{message}");
            assert_eq!(confirmed_route(message, "search"), AutoRoute::Local, "{message}");
        }
        assert_eq!(confirmed_route("Explique a fotossíntese", "qualquer"), AutoRoute::Local);
    }

    #[test]
    fn automatic_model_uses_available_text_model_in_account_order() {
        use crate::core::cloud::{automatic_model,parse_models,Api};
        let catalog = parse_models(Api::ChatGpt, &json!({"models":[
            {"slug":"hidden","visibility":"hidden"},{"slug":"gpt-image","visibility":"list"},
            {"slug":"eligible","visibility":"list"},{"slug":"second","visibility":"list"}]}));
        assert_eq!(automatic_model("chatgpt",&catalog).unwrap(),"eligible");
        let catalog = parse_models(Api::Compatible,&json!({"data":[{"id":"tts-1"},{"id":"gpt-image"},{"id":"gpt-text"}]}));
        assert_eq!(automatic_model("openai",&catalog).unwrap(),"gpt-text");
        assert!(automatic_model("openai",&catalog[..2]).is_err());
    }

    fn response() -> Value {
        let text = "Há duas opções.\n\nAo molho [1]\n\nEmpanado [2]";
        let cite = |marker: &str, title: &str, url: &str| {
            let offset = text[..text.find(marker).unwrap()].chars().count();
            json!({"type":"url_citation", "start_index":offset, "end_index":offset+3, "title":title,"url":url})
        };
        json!({"output":[{"type":"web_search_call","status":"completed"},{"type":"message","content":[{"type":"output_text",
            "text":text,"annotations":[cite("[1]","Primeiro vídeo","https://www.youtube.com/watch?v=abcdefghijk"),
            cite("[2]","Segundo vídeo","https://youtu.be/12345678901")]}]}]})
    }

    #[test]
    fn research_requires_completed_search_and_direct_sources() {
        let mut body = response();
        let answer_text = answer(&body, true).unwrap();
        assert!(answer_text.contains("Ao molho") && answer_text.contains("Empanado") && answer_text.contains("Segundo vídeo"));
        assert!(answer_text.contains("youtu.be/12345678901") && !answer_text.contains("[1]"));
        body["output"][0]["status"] = json!("failed");
        assert!(answer(&body, true).is_err());
        let mut body = response();
        let part = &mut body["output"][1]["content"][0];
        part["annotations"][0]["url"] = json!("https://www.youtube.com/results?search_query=receita");
        part["annotations"][1]["url"] = json!("https://example.org/watch?v=12345678901");
        assert!(answer(&body, true).is_err());
        assert!(answer(&body, false).is_ok());
        body["output"][1]["content"][0]["annotations"] = json!([]);
        assert!(answer(&body, false).is_err());
    }


    #[test]
    fn ungrounded_urls_in_prose_are_discarded() {
        let mut body = response();
        let text = &mut body["output"][1]["content"][0]["text"];
        *text = json!(format!("{} veja https://example.org/inventado", text.as_str().unwrap()));
        let result = answer(&body,true).unwrap();
        assert!(result.contains("Primeiro vídeo") && !result.contains("inventado"));
    }

    #[tokio::test]
    async fn completed_research_is_emitted_once_after_grounding() {
        use std::io::Write;
        use std::net::TcpListener;
        use tokio_util::sync::CancellationToken;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/responses", server.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            ler_cabecalhos(&mut socket);
            let draft = json!({"type":"response.output_text.delta","delta":"rascunho sem fonte"});
            let done = json!({"type":"response.completed","response":response()});
            let body = format!("data: {draft}\n\ndata: {done}\n\n");
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        });
        let outgoing = reqwest::Client::builder().no_proxy().build().unwrap().post(endpoint);
        let mut events = Vec::new();
        let result = crate::core::cloud::stream_search(outgoing, &CancellationToken::new(), true, |event| events.push(event)).await.unwrap();
        worker.join().unwrap();
        assert_eq!(events, vec![json!({"type":"token","text":result})]);
        assert!(result.contains("Empanado") && !result.contains("rascunho"));
    }

    #[tokio::test]
    async fn research_accepts_items_streamed_before_an_empty_completion() {
        use std::io::Write;
        use std::net::TcpListener;
        use tokio_util::sync::CancellationToken;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/responses", server.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            ler_cabecalhos(&mut socket);
            let mut body = String::new();
            for item in response()["output"].as_array().unwrap() {
                body.push_str(&format!("data: {}\n\n", json!({"type":"response.output_item.done","item":item})));
            }
            body.push_str(&format!("data: {}\n\n", json!({"type":"response.completed","response":{"output":[]}})));
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        });
        let outgoing = reqwest::Client::builder().no_proxy().build().unwrap().post(endpoint);
        let result = crate::core::cloud::stream_search(outgoing, &CancellationToken::new(), true, |_| {}).await.unwrap();
        worker.join().unwrap();
        assert!(result.contains("Empanado") && result.contains("youtu.be/12345678901"));
    }

    #[test]
    fn research_uses_connected_account_and_requires_search_tool() {
        use crate::core::cloud::{search_request,Secret};
        for (platform, secret) in [("chatgpt", Secret::ChatGpt("fixture".into())), ("openai", Secret::Key("fixture".into()))] {
            let request = search_request(platform,&secret,"model",Some("low"),"Personalidade revisada",&[],"Pedido público").unwrap().build().unwrap();
            assert_eq!(request.url().as_str(),"https://api.openai.com/v1/responses");
            let body: Value = serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap();
            assert_eq!(body["tools"][0]["type"], "web_search");
            assert_eq!(body["tool_choice"], "required");
            assert_eq!(body["store"],false);
            assert_eq!(body["stream"],true);
            assert_eq!(body["input"].as_array().unwrap().len(),1);
            assert_eq!(body["input"][0]["content"],"Pedido público");
            assert!(body["instructions"].as_str().unwrap().contains("Personalidade revisada"));
        }
        assert!(search_request("custom",&Secret::Key("fixture".into()),"model",None,"p",&[],"q").is_err());
    }
}
