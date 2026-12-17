use super::*;
use crate::core::{bases, store::ProjectSource, trechos};
use std::collections::HashSet;

fn source(kind: &str, root: &str, path: &str, name: &str) -> ProjectSource {
    ProjectSource { id: String::new(), kind: kind.into(), root: root.into(), path: path.into(), name: name.into(), origin: String::new() }
}

/// De onde vem uma raiz, para distinguir pastas de mesmo nome (computador × cofre, dois cofres).
fn origin(id: &str, path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let shown = match path.strip_prefix(&home) { Some(rest) if !home.is_empty() => format!("~{rest}"), _ => path.to_owned() };
    let place = if id == "ayla" { "Notas da Ayla" } else if id.starts_with("vault:") { "Cofre da Athena" }
        else if id.starts_with("project:") { "Pasta do projeto" } else { "No computador" };
    if shown.is_empty() { place.into() } else { format!("{place} · {shown}") }
}

fn saved(state: &Core, project: &str) -> Result<Vec<ProjectSource>, String> {
    let db = state.store.lock().map_err(|_| "Dados ocupados")?;
    db.project(project).map_err(|_| "Falha ao ler o projeto")?.ok_or("Projeto não encontrado")?;
    db.project_sources(project).map_err(|_| "Falha ao ler os vínculos".into())
}

#[tauri::command]
pub fn project_links(state: tauri::State<'_, Core>, project: String) -> Result<Vec<ProjectSource>, String> {
    saved(&state, &project)
}

async fn options(state: &Core, project: &str, group: &str) -> Result<Vec<ProjectSource>, String> {
    let mut result = Vec::new();
    let own = project_root_id(project);
    let visible = |root: &str| !root.starts_with("project:") || root == own;
    match group {
        "athena" => {
            let roots = state.athena_roots(&state.prefs()?);
            return tauri::async_runtime::spawn_blocking(move || {
                let mut out = Vec::new();
                for root in roots.into_iter().filter(|r| r.available && (r.kind != "project" || r.id == own)) {
                    let mut vault = source("vault", &root.id, "", &root.name);
                    vault.origin = origin(&root.id, &root.path.to_string_lossy());
                    out.push(vault);
                    let notas: Vec<_> = athena::list(&root.path).into_iter().chain(athena::texts(&root.path))
                        .filter(|n| athena_lock::protected_file_of(&root.path, &n.path).is_none()).collect();
                    // Pastas com notas também se ligam ao projeto ("vault" com o caminho da pasta).
                    let mut pastas: Vec<String> = notas.iter().flat_map(|n| {
                        let partes: Vec<&str> = n.path.split('/').collect();
                        (1..partes.len()).map(move |i| partes[..i].join("/")).collect::<Vec<_>>()
                    }).collect();
                    pastas.sort();
                    pastas.dedup();
                    for pasta in pastas {
                        if athena_lock::protected_folder_of(&root.path, &pasta).is_some() { continue; }
                        out.push(source("vault", &root.id, &pasta, &format!("{} / {pasta}", root.name)));
                    }
                    for note in notas {
                        out.push(source("note", &root.id, &note.path, &format!("{} / {}", root.name, note.path)));
                    }
                }
                out
            }).await.map_err(|_| "Falha ao listar a Athena".into());
        }
        "iris" => {
            let lib = iris_library_for(state).await?;
            for root in ["roots","athenaRoots"].iter().flat_map(|k| lib[k].as_array().into_iter().flatten()) {
                let id = root["id"].as_str().unwrap_or_default();
                if !visible(id) || root["available"] != true { continue; }
                let name = root["name"].as_str().unwrap_or_default();
                let mut top = source("folder", id, "", name);
                top.origin = origin(id, root["path"].as_str().unwrap_or_default());
                result.push(top);
                for path in root["folders"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    result.push(source("folder", id, path, &format!("{name} / {path}")));
                }
            }
            for item in lib["items"].as_array().into_iter().flatten() {
                let root = item["root"].as_str().unwrap_or_default();
                if item["kind"] != "image" || !visible(root) { continue; }
                let key = item["key"].as_str().unwrap_or_default();
                let name = item["name"].as_str().unwrap_or_default();
                result.push(source("image", root, key, name));
            }
        }
        "catalog" => {
            for base in bases::catalog(&state.root) {
                if bases::installed(&state.root, &base.id).is_some() {
                    result.push(source("catalog", &base.id, "", &base.name));
                }
            }
        }
        _ => return Err("Origem desconhecida".into()),
    }
    Ok(result)
}

#[tauri::command]
pub async fn project_source_options(state: tauri::State<'_, Core>, project: String, group: String) -> Result<Vec<ProjectSource>, String> {
    saved(&state, &project)?;
    options(&state, &project, &group).await
}

fn group(kind: &str) -> &str {
    match kind { "folder" | "image" => "iris", "vault" | "note" => "athena", _ => "catalog" }
}

#[tauri::command]
pub async fn project_link(state: tauri::State<'_, Core>, project: String, item: ProjectSource) -> Result<(), String> {
    let mut item = options(&state, &project, group(&item.kind)).await?.into_iter()
        .find(|s| s.kind == item.kind && s.root == item.root && s.path == item.path).ok_or("Origem indisponível")?;
    item.id = store::id();
    state.store.lock().map_err(|_| "Dados ocupados")?.link_source(&project, &item).map_err(|_| "Não foi possível conectar a origem".into())
}

pub(super) fn database(root: &std::path::Path, id: &str) -> PathBuf {
    root.join("files").join("project-databases").join(format!("{id}.sqlite"))
}

fn import_database(path: &std::path::Path, dest: &std::path::Path) -> Result<(), String> {
    use rusqlite::{Connection, OpenFlags};
    let name = path.file_name().and_then(|s| s.to_str()).ok_or("Nome de arquivo inválido")?;
    if !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= bases::link::MAX_ARCHIVE) {
        return Err("Escolha um arquivo de até 300 MB".into());
    }
    fs::create_dir_all(dest.parent().ok_or("Pasta inválida")?).map_err(|_| "Falha ao preparar a importação")?;
    match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "csv" => {
            let bytes = fs::read(path).map_err(|_| "Falha ao ler CSV")?;
            let db = Connection::open(dest).map_err(|_| "Falha ao criar a base")?;
            bases::csv::import(&db, &[(name.to_owned(), bytes)])?;
        }
        "db" | "sqlite" | "sqlite3" => {
            let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| "Falha ao abrir SQLite")?;
            db.backup("main", dest, rusqlite::backup::NO_PROGRESS).map_err(|_| "O arquivo não é uma base SQLite legível")?;
        }
        _ => return Err("Escolha uma base CSV ou SQLite".into()),
    }
    Ok(())
}

#[tauri::command]
pub async fn project_import_database(app: tauri::AppHandle, state: tauri::State<'_, Core>, project: String) -> Result<(), String> {
    saved(&state, &project)?;
    let file = crate::seletor::um(&app, crate::seletor::Pedido::arquivo().filtro("CSV ou SQLite", &["csv","db","sqlite","sqlite3"])).await?;
    let Some(path) = file else { return Ok(()) };
    let id = store::id();
    let mut item = source("database", "", &id, &path.file_name().unwrap_or_default().to_string_lossy());
    item.id = id.clone();
    let dest = database(&state.root, &id);
    let output = dest.clone();
    let result = tauri::async_runtime::spawn_blocking(move || import_database(&path, &output)).await.map_err(|_| "Falha na importação")?
        .and_then(|_| state.store.lock().map_err(|_| "Dados ocupados".to_string())?.link_source(&project, &item).map_err(|_| "Falha ao guardar a base".to_string()));
    if result.is_err() { let _ = fs::remove_file(dest); }
    result
}

#[tauri::command]
pub fn project_unlink(state: tauri::State<'_, Core>, project: String, id: String) -> Result<(), String> {
    let item = saved(&state,&project)?.into_iter().find(|s| s.id == id).ok_or("Vínculo não encontrado")?;
    state.store.lock().map_err(|_| "Dados ocupados")?.unlink_source(&project,&id).map_err(|_| "Falha ao desconectar")?;
    if item.kind == "database" { let _ = fs::remove_file(database(&state.root,&id)); }
    Ok(())
}

pub(super) fn selected(state: &Core, conversation: &str, bases: &[String]) -> Result<Vec<ProjectSource>, String> {
    let ids: Vec<_> = bases.iter().filter_map(|s| s.strip_prefix("project-source:")).collect();
    if ids.is_empty() { return Ok(Vec::new()); }
    let project = state.store.lock().map_err(|_| "Dados ocupados")?.conversation_project(conversation)
        .map_err(|_| "Conversa indisponível")?.ok_or("Esta conversa não pertence a um projeto")?;
    let list = saved(state,&project)?;
    ids.into_iter().map(|id| list.iter().find(|s| s.id == id).cloned().ok_or_else(|| "Origem desconectada deste projeto".into())).collect()
}

/// Pasta real de uma pasta da Iris ligada ao projeto (sem itens ocultos nem saída da pasta).
fn pasta_ligada(prefs: &Preferences, root: &str, path: &str) -> Option<PathBuf> {
    use std::path::Component;
    if !std::path::Path::new(path).components().all(|p| matches!(p, Component::Normal(_))) { return None; }
    prefs.system_folders().into_iter().filter(|dir| iris_root_id(dir) == root && !has_hidden_component(dir)).find_map(|dir| {
        let alvo = dir.join(path);
        (!has_hidden_component(std::path::Path::new(path)) && alvo.canonicalize().ok()? == alvo && alvo.is_dir()).then_some(alvo)
    })
}

/// Pastas com documentos (PDF, texto): os trechos podem acompanhar um pedido à nuvem no
/// Automático, depois de conferidos (decisão do usuário, 16/12/2026). Outras fontes (notas,
/// imagens, bases importadas) continuam só neste computador.
pub(super) fn so_documentos(state: &Core, sources: &[ProjectSource]) -> bool {
    let Ok(prefs) = state.prefs() else { return false };
    !sources.is_empty() && sources.iter().all(|s| s.kind == "folder"
        && pasta_ligada(&prefs, &s.root, &s.path).is_some_and(|d| !trechos::documentos(&d).is_empty()))
}

/// Pastas de documentos do projeto da conversa: entram sozinhas em toda mensagem do projeto, sem
/// escolher de novo (pedido do usuário, 16/12/2026). As outras fontes continuam escolhidas à mão.
pub(super) fn automaticas(state: &Core, conversation: &str) -> Vec<ProjectSource> {
    let Ok(Some(project)) = state.store.lock().map_err(|_| ()).and_then(|db| db.conversation_project(conversation).map_err(|_| ())) else { return Vec::new() };
    let Ok(prefs) = state.prefs() else { return Vec::new() };
    saved(state, &project).unwrap_or_default().into_iter()
        .filter(|s| s.kind == "folder" && pasta_ligada(&prefs, &s.root, &s.path).is_some_and(|d| !trechos::documentos(&d).is_empty()))
        .collect()
}

const CONFERIR_PROJETO: &str = "Você confere, neste computador, se o nome e a descrição de um projeto podem acompanhar um pedido a um serviço na nuvem. \
Responda pessoal false quando o projeto é um jogo, RPG, livro, estudo, curso, ficção, hobby, pesquisa ou programação, sem dados da pessoa. \
Responda pessoal true quando fala de saúde, finanças, família, pessoas reais, endereço, trabalho confidencial ou qualquer coisa que identifique a pessoa. Na dúvida, true. Responda em JSON.";

/// Nome e "sobre" do projeto da conversa para a nuvem, quando o modelo local confere que não são
/// pessoais (como os projetos da parte pública do perfil). Sem modelo local, nada vai.
pub(super) async fn projeto_para_nuvem(state: &Core, prefs: &Preferences, conversation: &str, token: &CancellationToken) -> Option<String> {
    let project = {
        let db = state.store.lock().ok()?;
        db.conversation_project(conversation).ok().flatten().and_then(|id| db.project(&id).ok().flatten())?
    };
    let texto = format!("{}: {}", project.name, project.description);
    if policy::suspect_content(&texto) { return None; }
    let modelo = state.models().ok().and_then(|l| models::choose(&l, Capability::Text, state.budget(prefs), prefs.context_tokens, None).ok())?;
    let mensagens = vec![json!({"role":"system","content":CONFERIR_PROJETO}), json!({"role":"user","content":texto})];
    let raw = state.runtime.complete_json(&modelo, prefs, mensagens, super::super::estilo::conferir_esquema(), token).await.ok()?;
    (serde_json::from_str::<Value>(&raw).ok()?["pessoal"] == false).then(|| super::project_block(&project))
}

const JULGAR_DOCUMENTOS: &str = "Você decide, neste computador, quais documentos podem ter trechos enviados a um serviço na nuvem que vai escrever a resposta. \
Um documento é publico quando é material publicado ou de referência que não revela nada da pessoa: livro, livro de regras ou suplemento de jogo, manual, apostila, artigo, ficção. \
É privado quando é documento pessoal: extrato, contrato, exame, receita médica, documento de identidade, currículo, mensagem, diário, anotação íntima ou qualquer coisa que identifique a pessoa ou terceiros. \
Na dúvida, privado. Responda só JSON com a lista \"publicos\" com os números dos documentos públicos.";

/// Páginas mais relevantes dos documentos de uma pasta, com o índice posto em dia antes.
/// Na nuvem (`nuvem`), a própria nuvem escreve as buscas quando o Automático já a usou neste pedido
/// (pedido anonimizado; ela conhece o vocabulário dos livros) e recebe mais trechos, sem a escolha
/// do modelo local. Neste computador, o modelo local escreve as buscas e escolhe os trechos.
async fn trechos_da_pasta(state: &Core, prefs: &Preferences, dir: PathBuf, message: &str, recente: &str, nuvem: bool, events: &Channel<Value>, token: &CancellationToken) -> Result<Vec<trechos::Trecho>, String> {
    // A conversa recente acompanha as buscas e a escolha: "a ideia era um guerreiro" continua o assunto.
    let com_conversa = if recente.trim().is_empty() { message.to_string() } else { format!("Conversa recente:\n{recente}\n\nPedido atual: {message}") };
    let modelo = state.models().ok().and_then(|l| models::choose(&l, Capability::Text, state.budget(prefs), prefs.context_tokens, None).ok());
    let _ = events.send(json!({"type":"status","text":"Procurando nos documentos da pasta…"}));
    let da_nuvem = if nuvem { super::acao_pela_nuvem(state, prefs, &com_conversa, &format!("{} Formato: {{\"buscas\":[\"…\"]}}.", trechos::BUSCAS), token).await } else { None };
    let buscas = match (&modelo, da_nuvem) {
        (_, Some(raw)) => Some(raw.get(raw.find('{').unwrap_or(0)..raw.rfind('}').map_or(raw.len(), |f| f + 1)).unwrap_or(&raw).to_string()),
        (Some(m), None) => {
            let mensagens = vec![json!({"role":"system","content":trechos::BUSCAS}), json!({"role":"user","content":com_conversa.clone()})];
            state.runtime.complete_json(m, prefs, mensagens, trechos::buscas_esquema(), token).await.ok()
        }
        (None, None) => None,
    };
    if token.is_cancelled() { return Err("Resposta interrompida".into()); }
    let consultas = trechos::consultas(buscas.as_deref(), message);
    let (indice, avisos) = (state.root.join(trechos::ARQUIVO), events.clone());
    let termos = consultas.clone();
    let dir_busca = dir.clone();
    let candidatos = tauri::async_runtime::spawn_blocking(move || {
        let mut conn = trechos::abrir(&indice)?;
        trechos::atualizar(&mut conn, &dir, &mut |nome| { let _ = avisos.send(json!({"type":"status","text":format!("Lendo {nome}… (só na primeira vez)")})); })?;
        trechos::buscar(&conn, &dir, &termos, 40)
    }).await.map_err(|_| "Falha ao ler os documentos da pasta".to_string())??;
    let mut candidatos = candidatos;
    let mut feitas = consultas.clone();
    let mut extras = 0;
    // Rodadas: o modelo local vê o que já foi achado e pede o que falta (quem tem acesso, combos, itens).
    if let Some(m) = modelo.as_ref().filter(|_| !consultas.is_empty()) {
        for rodada in 0..trechos::RODADAS {
            let _ = events.send(json!({"type":"status","text":"Conferindo se falta algo nos livros…"}));
            let mensagens = vec![json!({"role":"system","content":trechos::COMPLETAR}), json!({"role":"user","content":trechos::completar_mensagem(&com_conversa, &feitas, &candidatos)})];
            let raw = state.runtime.complete_json(m, prefs, mensagens, trechos::completar_esquema(), token).await.ok();
            if token.is_cancelled() { return Err("Resposta interrompida".into()); }
            let Some(novas) = trechos::proximas(raw.as_deref(), &feitas) else { break };
            let _ = events.send(json!({"type":"status","text":format!("Buscando mais nos livros ({}ª rodada)…", rodada + 2)}));
            let (indice, dir, termos) = (state.root.join(trechos::ARQUIVO), dir_busca.clone(), novas.clone());
            let achados = tauri::async_runtime::spawn_blocking(move || trechos::buscar(&trechos::abrir(&indice)?, &dir, &termos, 40))
                .await.map_err(|_| "Falha ao ler os documentos da pasta".to_string())??;
            feitas.extend(novas);
            let n = trechos::juntar(&mut candidatos, achados, trechos::NOVOS_POR_RODADA);
            extras += n;
            if n == 0 { break; }
        }
    }
    // Na nuvem vão os melhores da primeira busca e os que as rodadas trouxeram.
    // Fichas de criaturas e NPCs depois das opções de jogador (as 3 primeiras da busca ficam).
    trechos::fichas_por_ultimo(&mut candidatos, 3);
    // Na nuvem, sem a escolha local: os primeiros, já com os das rodadas intercalados.
    if nuvem { return Ok(candidatos.into_iter().take(20 + extras.min(8)).collect()); }
    // O modelo local lê o começo dos candidatos e fica com os que tratam do pedido.
    let escolha = match (&modelo, candidatos.len() > 1) {
        (Some(m), true) => {
            let _ = events.send(json!({"type":"status","text":"Escolhendo os trechos que respondem…"}));
            let mensagens = vec![json!({"role":"system","content":trechos::ESCOLHER}), json!({"role":"user","content":trechos::escolher_mensagem(&com_conversa, &candidatos, &feitas, state.runtime.context_for(m, prefs))})];
            state.runtime.complete_json(m, prefs, mensagens, trechos::escolher_esquema(), token).await.ok()
        }
        _ => None,
    };
    if token.is_cancelled() { return Err("Resposta interrompida".into()); }
    Ok(trechos::escolhidos(escolha.as_deref(), candidatos, 8))
}

/// Quais documentos podem ir à nuvem: barreira fixa e julgamento do modelo local, por documento.
/// Sem modelo local, nada vai.
async fn documentos_publicos(state: &Core, prefs: &Preferences, achados: &[trechos::Trecho], token: &CancellationToken) -> HashSet<String> {
    let mut docs: Vec<(&str, String)> = Vec::new();
    for t in achados {
        if !docs.iter().any(|(a, _)| *a == t.arquivo) { docs.push((&t.arquivo, t.texto.chars().take(300).collect())); }
    }
    let barrados: HashSet<&str> = achados.iter().filter(|t| policy::suspect_content(&t.texto)).map(|t| t.arquivo.as_str()).collect();
    docs.retain(|(a, _)| !barrados.contains(a));
    let Some(modelo) = state.models().ok().and_then(|l| models::choose(&l, Capability::Text, state.budget(prefs), prefs.context_tokens, None).ok()) else { return HashSet::new() };
    if docs.is_empty() { return HashSet::new(); }
    let lista = docs.iter().enumerate().map(|(i, (a, inicio))| format!("{}. {} — {}", i + 1, a, inicio.split_whitespace().collect::<Vec<_>>().join(" "))).collect::<Vec<_>>().join("\n");
    let mensagens = vec![json!({"role":"system","content":JULGAR_DOCUMENTOS}), json!({"role":"user","content":lista})];
    let Ok(raw) = state.runtime.complete_json(&modelo, prefs, mensagens, super::super::ferramentas::julgar_esquema(), token).await else { return HashSet::new() };
    super::super::ferramentas::publicos(&raw, docs.len()).into_iter().map(|n| docs[n - 1].0.to_string()).collect()
}

/// Fontes do projeto escolhidas para a mensagem (`explicitas`) ou as pastas automáticas. Na nuvem (`nuvem`), só pastas com documentos
/// chegam aqui e só vão os trechos dos documentos públicos; imagens ficam neste computador.
/// Devolve as fontes para mostrar sob a resposta.
#[allow(clippy::too_many_arguments)]
pub(super) async fn context(state: &Core, prefs: &Preferences, sources: &[ProjectSource], message: &str, recente: &str, nuvem: bool, explicitas: bool, events: &Channel<Value>, token: &CancellationToken,
    texts: &mut Vec<(String,Kind,String)>, images: &mut Vec<PathBuf>) -> Result<Vec<Value>, String> {
    let iris = if !nuvem && sources.iter().any(|s| group(&s.kind) == "iris") { iris_library_for(state).await? } else { Value::Null };
    let mut fontes = Vec::new();
    for s in sources {
        let mut text = String::new();
        match s.kind.as_str() {
            "folder" if pasta_ligada(prefs, &s.root, &s.path).is_some_and(|d| !trechos::documentos(&d).is_empty()) => {
                let dir = pasta_ligada(prefs, &s.root, &s.path).ok_or("Pasta indisponível")?;
                let mut achados = trechos_da_pasta(state, prefs, dir, message, recente, nuvem, events, token).await?;
                if nuvem {
                    let _ = events.send(json!({"type":"status","text":"Conferindo o que pode ir para a nuvem…"}));
                    let publicos = documentos_publicos(state, prefs, &achados, token).await;
                    let antes = achados.len();
                    achados.retain(|t| publicos.contains(&t.arquivo));
                    if achados.len() < antes {
                        let _ = events.send(json!({"type":"routing","text":format!("{} {} de {} ficou neste computador", antes - achados.len(), if antes - achados.len() == 1 { "trecho" } else { "trechos" }, s.name)}));
                    }
                }
                if achados.is_empty() {
                    // Fonte automática sem nada do pedido: a conversa segue como se ela não existisse.
                    if !explicitas { continue; }
                    texts.push((s.name.clone(), Kind::Text, "Nenhum trecho dos documentos da pasta tratou deste pedido. Diga isso à pessoa em vez de inventar regras.".into()));
                    continue;
                }
                let mut livros: Vec<(String, Vec<(u32, String)>)> = Vec::new();
                for t in &achados {
                    let titulo = trechos::titulo(&t.arquivo);
                    texts.push((format!("{titulo}, {}", t.citada()), Kind::Text, t.texto.clone()));
                    // Fontes: "p. 44" (impressa); sem ela, "p. 12 do PDF".
                    let pagina = (t.impressa.unwrap_or(t.pagina), t.citada());
                    match livros.iter_mut().find(|(l, _)| *l == titulo) { Some((_, p)) => p.push(pagina), None => livros.push((titulo, vec![pagina])) }
                }
                for (titulo, mut paginas) in livros {
                    paginas.sort_unstable(); paginas.dedup();
                    let paginas: Vec<String> = paginas.into_iter().map(|(_, rotulo)| rotulo).collect();
                    let nome = if nuvem { format!("{titulo} (enviado à nuvem)") } else { titulo.clone() };
                    fontes.push(json!({"id":format!("project-source:{}:{titulo}",s.id),"name":nome,"pages":paginas}));
                }
                continue;
            }
            _ if nuvem => return Err("Esta fonte fica neste computador. Responda neste computador para usá-la.".into()),
            "vault" | "note" => {
                let dir = state.athena_path(prefs,&s.root)?;
                let mut notes = athena::list(&dir);
                notes.extend(athena::texts(&dir));
                notes.retain(|n| athena_lock::protected_file_of(&dir,&n.path).is_none());
                if s.kind == "note" { notes.retain(|n| n.path == s.path); }
                // Pasta da Athena ligada ao projeto: só as notas dela (e das subpastas).
                if s.kind == "vault" && !s.path.is_empty() { let prefixo = format!("{}/", s.path); notes.retain(|n| n.path.starts_with(&prefixo)); }
                if notes.is_empty() { return Err(format!("Nenhuma nota disponível em {}", s.name)); }
                notes.sort_by_key(|n| std::cmp::Reverse(message.split_whitespace().filter(|w| w.len()>2 && n.path.to_lowercase().contains(&w.to_lowercase())).count()));
                for n in notes.iter().take(8) {
                    let (body,_) = athena::read(&dir,&n.path)?;
                    text.push_str(&format!("\n{}\n{}\n",n.path,body.chars().take(16000).collect::<String>()));
                }
            }
            "folder" | "image" => {
                let mut found = false;
                for item in iris["items"].as_array().into_iter().flatten().filter(|i| i["kind"] == "image") {
                    let path = item["path"].as_str().unwrap_or_default();
                    let matches = if s.kind == "image" { item["key"] == s.path } else {
                        item["root"] == s.root && (s.path.is_empty() || path.starts_with(&format!("{}/",s.path)))
                    };
                    if !matches { continue; }
                    found = true;
                    let name = item["name"].as_str().unwrap_or_default();
                    text.push_str(name); text.push('\n');
                    if images.len() < files::MAX_IMAGES {
                        let field = |k: &str| item[k].as_str().map(str::to_owned);
                        let (path,_,_) = iris_source(state,&field("file"),&field("root"),&field("path"),"Imagem protegida")?;
                        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
                        let image = if matches!(ext.as_str(),"png"|"jpg"|"jpeg") && fs::metadata(&path).is_ok_and(|m| m.len() <= 16 << 20) {
                            path
                        } else {
                            media::thumbnail(&thumbnails(state), &path, false).ok_or("Não foi possível ler a imagem da Iris")?
                        };
                        images.push(image);
                    }
                    if text.len() > 16000 { break; }
                }
                if !found { return Err(format!("Nenhuma imagem disponível em {}",s.name)); }
            }
            "database" | "catalog" => {
                let entry = if s.kind == "catalog" { Some(bases::find(&state.root,&s.root).ok_or("Base fora do catálogo")?) } else { None };
                let path = if entry.is_some() { bases::db_path(&state.root,&s.root) } else { database(&state.root,&s.id) };
                let (sql,table) = base_lookup_at(state,prefs,entry.as_ref(),&s.name,path,message,token).await?;
                text = format!("Consulta: {sql}\n{}",json!({"colunas":table.columns,"linhas":table.rows,"mais":table.more}));
            }
            _ => return Err("Vínculo desconhecido".into()),
        }
        texts.push((s.name.clone(),Kind::Text,text));
        fontes.push(json!({"id":format!("project-source:{}",s.id),"name":s.name,"pages":[]}));
    }
    Ok(fontes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origem_distingue_computador_cofre_e_projeto() {
        let home = std::env::var("HOME").unwrap_or_default();
        assert_eq!(origin("iris:ab", &format!("{home}/Pictures")), "No computador · ~/Pictures");
        assert_eq!(origin("vault:x", "/mnt/notas/rpg"), "Cofre da Athena · /mnt/notas/rpg");
        assert!(origin("project:1", "").starts_with("Pasta do projeto"));
        assert!(origin("ayla", "").starts_with("Notas da Ayla"));
    }

    #[tokio::test]
    async fn linked_note_reads_current_original_only_for_its_project() {
        let temp = std::env::temp_dir().join(format!("ayla-linked-{}",store::id()));
        let state = Core::open(temp.clone()).unwrap();
        let (project,chat,other) = {
            let db = state.store.lock().unwrap();
            let one = db.create_project("Pesquisa","").unwrap();
            let two = db.create_project("Outro","").unwrap();
            let a = db.create_conversation("A", Some(&one.id)).unwrap();
            let b = db.create_conversation("B", Some(&two.id)).unwrap();
            (one.id,a.id,b.id)
        };
        let dir = state.athena_path(&state.prefs().unwrap(),"ayla").unwrap();
        fs::write(dir.join("Nota.md"),"Versão inicial").unwrap();
        let mut note = options(&state,&project,"athena").await.unwrap().into_iter().find(|s| s.path=="Nota.md").unwrap();
        note.id = store::id();
        state.store.lock().unwrap().link_source(&project,&note).unwrap();
        let choice = [format!("project-source:{}",note.id)];
        assert!(selected(&state,&other,&choice).is_err());
        assert!(selected(&state,&chat,&[]).unwrap().is_empty());
        let chosen = selected(&state,&chat,&choice).unwrap();
        fs::write(dir.join("Nota.md"),"Versão atual").unwrap();
        let mut text = Vec::new();
        context(&state,&state.prefs().unwrap(),&chosen,"nota","",false,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut text,&mut Vec::new()).await.unwrap();
        assert!(text[0].2.contains("Versão atual"));
        fs::remove_file(dir.join("Nota.md")).unwrap();
        assert!(context(&state,&state.prefs().unwrap(),&chosen,"nota","",false,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut text,&mut Vec::new()).await.is_err());
        state.store.lock().unwrap().unlink_source(&project,&note.id).unwrap();
        assert!(selected(&state,&chat,&choice).is_err());
        drop(state);
        fs::remove_dir_all(temp).unwrap();
    }

    #[tokio::test]
    async fn iris_folder_and_image_lose_access_after_disconnect() {
        let temp = std::env::temp_dir().join(format!("ayla-linked-iris-{}",store::id()));
        let state = Core::open(temp.join("ayla")).unwrap();
        let dir = temp.join("Fotos");
        fs::create_dir_all(dir.join("Mapas")).unwrap();
        fs::write(dir.join("Mapas/rota.png"), b"fixture").unwrap();
        let mut prefs = state.prefs().unwrap();
        prefs.iris_folders = vec![dir.clone()];
        state.preferences.lock().unwrap().save(&prefs).unwrap();
        let options = options(&state,"example","iris").await.unwrap();
        for selected in [("folder","Mapas"),("image","rota.png")] {
            let item = options.iter().find(|s| s.kind == selected.0 && s.name.ends_with(selected.1)).unwrap();
            let mut images = Vec::new();
            context(&state,&prefs,std::slice::from_ref(item),"mapa","",false,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut Vec::new(),&mut images).await.unwrap();
            assert_eq!(images, [dir.join("Mapas/rota.png")]);
        }
        prefs.iris_folders.clear();
        state.preferences.lock().unwrap().save(&prefs).unwrap();
        let image = options.iter().find(|s| s.kind == "image").unwrap();
        assert!(context(&state,&prefs,std::slice::from_ref(image),"mapa","",false,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut Vec::new(),&mut Vec::new()).await.is_err());
        drop(state);
        fs::remove_dir_all(temp).unwrap();
    }

    #[tokio::test]
    async fn folder_with_documents_sends_passages_and_cloud_only_takes_checked_ones() {
        let temp = std::env::temp_dir().join(format!("ayla-linked-docs-{}",store::id()));
        let state = Core::open(temp.join("ayla")).unwrap();
        let dir = temp.join("Pictures");
        fs::create_dir_all(dir.join("rpg/Livros")).unwrap();
        fs::create_dir_all(dir.join("Mapas")).unwrap();
        fs::write(dir.join("rpg/Livros/Basico.md"), "Toque Vampírico: você recupera pontos de vida iguais à metade do dano causado.").unwrap();
        fs::write(dir.join("rpg/retrato.png"), b"fixture").unwrap();
        fs::write(dir.join("Mapas/rota.png"), b"fixture").unwrap();
        let mut prefs = state.prefs().unwrap();
        prefs.iris_folders = vec![dir.clone()];
        state.preferences.lock().unwrap().save(&prefs).unwrap();
        let options = options(&state,"example","iris").await.unwrap();
        let rpg = options.iter().find(|s| s.kind == "folder" && s.path == "rpg").unwrap();
        let mapas = options.iter().find(|s| s.kind == "folder" && s.path == "Mapas").unwrap();
        assert!(so_documentos(&state, std::slice::from_ref(rpg)));
        assert!(!so_documentos(&state, &[rpg.clone(), mapas.clone()]), "pasta só de imagens continua local");
        let (projeto, conversa, geral) = {
            let db = state.store.lock().unwrap();
            let p = db.create_project("Tormenta", "RPG Tormenta 20").unwrap();
            (p.id.clone(), db.create_conversation("A", Some(&p.id)).unwrap().id, db.create_conversation("B", None).unwrap().id)
        };
        for fonte in [rpg, mapas] {
            let mut f = fonte.clone();
            f.id = store::id();
            state.store.lock().unwrap().link_source(&projeto, &f).unwrap();
        }
        assert_eq!(automaticas(&state, &conversa).iter().map(|s| s.path.as_str()).collect::<Vec<_>>(), ["rpg"], "só a pasta com documentos entra sozinha");
        assert!(automaticas(&state, &geral).is_empty(), "conversa fora de projeto não recebe fontes");

        let (mut texts, mut images) = (Vec::new(), Vec::new());
        let fontes = context(&state,&prefs,std::slice::from_ref(rpg),"recupera vida com dano","",false,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut texts,&mut images).await.unwrap();
        assert!(images.is_empty(), "com documentos, as imagens da pasta não entram");
        assert_eq!(texts[0].0, "Basico, parte 1", "texto não tem página impressa");
        assert!(texts[0].2.contains("Toque Vampírico"));
        assert_eq!(fontes[0]["name"], "Basico");
        assert_eq!(fontes[0]["pages"], json!(["parte 1"]));

        // Sem modelo local para conferir, nenhum trecho vai à nuvem.
        let mut texts = Vec::new();
        let fontes = context(&state,&prefs,std::slice::from_ref(rpg),"recupera vida com dano","",true,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut texts,&mut Vec::new()).await.unwrap();
        assert!(fontes.is_empty());
        assert!(texts.iter().all(|(_,_,t)| !t.contains("Vampírico")));
        assert!(context(&state,&prefs,std::slice::from_ref(mapas),"mapa","",true,true,&Channel::new(|_| Ok(())),&CancellationToken::new(),&mut Vec::new(),&mut Vec::new()).await.is_err(),
            "imagens da Iris nunca vão à nuvem");
        drop(state);
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn csv_and_sqlite_are_independent_queryable_copies() {
        let dir = std::env::temp_dir().join(format!("ayla-local-db-{}",store::id()));
        fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("amostras.csv");
        fs::write(&csv,"cor;quantidade\nazul;3\n").unwrap();
        let db = dir.join("importada.sqlite");
        import_database(&csv,&db).unwrap();
        let copy = dir.join("segunda.sqlite");
        import_database(&db,&copy).unwrap();
        fs::remove_file(csv).unwrap();
        fs::remove_file(db).unwrap();
        assert_eq!(bases::query(&copy,"SELECT COR, QUANTIDADE FROM AMOSTRAS").unwrap().rows[0], ["azul","3"]);
        fs::remove_dir_all(dir).unwrap();
    }
}

/// Onde fica uma nota criada pela conversa de um projeto: a primeira pasta (ou cofre) da Athena
/// ligada a ele; uma nota ligada vale pela pasta dela. Sem nenhuma, `None` (notas gerais).
pub(super) fn pasta_das_notas(state: &Core, prefs: &Preferences, project: &str) -> Option<(String, PathBuf, String)> {
    let fontes = state.store.lock().ok()?.project_sources(project).ok()?;
    fontes.iter().filter(|s| s.kind == "vault").chain(fontes.iter().filter(|s| s.kind == "note")).find_map(|s| {
        let dir = state.athena_path(prefs, &s.root).ok()?;
        let pasta = if s.kind == "note" { s.path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default() } else { s.path.clone() };
        (pasta.is_empty() || dir.join(&pasta).is_dir()).then(|| (s.root.clone(), dir, pasta))
    })
}
