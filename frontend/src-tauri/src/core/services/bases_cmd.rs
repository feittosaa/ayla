//! Bases curadas: instalação, validação e consultas geradas pelo modelo local.
use super::*;

/// Gera (modelo local) e executa a consulta numa base curada. Uma segunda tentativa leva o erro
/// ou o resultado vazio da primeira.
pub(super) async fn base_lookup(state: &Core, prefs: &Preferences, entry: &crate::core::bases::Base, message: &str, token: &CancellationToken) -> Result<(String, crate::core::bases::Table), String> {
    base_lookup_at(state,prefs,Some(entry),&entry.name,crate::core::bases::db_path(&state.root,&entry.id),message,token).await
}

pub(super) async fn base_lookup_at(state: &Core, prefs: &Preferences, entry: Option<&crate::core::bases::Base>, name: &str, path: PathBuf, message: &str, token: &CancellationToken) -> Result<(String, crate::core::bases::Table), String> {
    use crate::core::bases;
    let model = models::choose(&state.models()?, Capability::Text, state.budget(prefs), prefs.context_tokens, None)?;
    let schema = { let path = path.clone(); tauri::async_runtime::spawn_blocking(move || bases::schema(&path)).await.map_err(|_| "Falha ao ler a base")?? };
    let mut previous: Option<(String, String)> = None;
    let mut empty = None;
    for _ in 0..2 {
        let retry = previous.as_ref().map(|(s, e)| (s.as_str(), e.as_str()));
        let request = match entry {
            Some(entry) => bases::sql_request(entry, &schema, message, retry),
            None => vec![json!({"role":"system","content":format!("Gere um único SELECT SQLite somente leitura para responder à pergunta. Base local {name}. Esquema:\n{schema}. Responda em JSON com a chave sql.")}),
                json!({"role":"user","content":format!("{message}\n{}",retry.map(|(sql,err)| format!("Consulta anterior: {sql} ({err})")).unwrap_or_default())})],
        };
        let raw = state.runtime.complete_json(&model, prefs, request, bases::sql_schema(), token).await?;
        let Some(sql) = bases::parse_sql(&raw) else { previous = Some((raw.chars().take(300).collect(), "a resposta não trouxe um SQL".into())); continue };
        let (target, query) = (path.clone(), sql.clone());
        match tauri::async_runtime::spawn_blocking(move || bases::query(&target, &query)).await.map_err(|_| "Falha ao consultar a base")? {
            Ok(table) if !table.rows.is_empty() => return Ok((sql, table)),
            Ok(table) => { previous = Some((sql.clone(), "nenhuma linha".into())); empty = Some((sql, table)); }
            Err(error) => { let columns = bases::related(&schema, &sql); previous = Some((sql, format!("{error}\nColunas reais das tabelas citadas:\n{columns}"))); }
        }
    }
    empty.ok_or_else(|| "o modelo local não conseguiu montar uma consulta válida".into())
}

/// Bases da conversa: as escolhidas pela pessoa (etiquetas) e as citadas pelos termos, instaladas.
pub(super) fn bases_for(state: &Core, request: &ChatRequest) -> Vec<(crate::core::bases::Base, crate::core::bases::Installed)> {
    bases_da_mensagem(state, Some(&request.conversation), &request.message, &request.bases)
}

/// Fora de projeto (conversa ainda não criada conta como fora): as escolhidas e as citadas.
pub(super) fn bases_da_mensagem(state: &Core, conversa: Option<&str>, message: &str, escolhidas: &[String]) -> Vec<(crate::core::bases::Base, crate::core::bases::Installed)> {
    use crate::core::bases;
    let mut out = Vec::new();
    if let Some(conversa) = conversa {
        if !state.store.lock().ok().is_some_and(|db| matches!(db.conversation_project(conversa), Ok(None))) { return out; }
    }
    let request = (message, escolhidas);
    for base in bases::catalog(&state.root) {
        let chosen = request.1.iter().any(|id| *id == base.id);
        // Sem escolha, a base entra quando a pergunta cita seus termos (ou, nas adicionadas por link, suas tabelas).
        let cited = || bases::matches(&base, request.0)
            || (base.origin == "voce" && bases::matches_tables(&bases::table_terms(&bases::db_path(&state.root, &base.id)), request.0));
        if out.len() < 3 && (chosen || cited()) {
            if let Some(installed) = bases::installed(&state.root, &base.id) {
                out.push((base, installed));
            }
        }
    }
    out
}

/// Nuvem escolhida à mão: o computador consulta as bases do pedido para a pessoa revisar o
/// resultado antes do envio. Só bases públicas curadas; nada sai daqui.
#[tauri::command]
pub async fn cloud_bases_check(state: tauri::State<'_, Core>, message: String, conversation: Option<String>, project: Option<String>, bases: Vec<String>) -> Result<Value, String> {
    if project.is_some() { return Ok(json!({"bases": []})); }
    let escolhidas = bases_da_mensagem(&state, conversation.as_deref(), &message, &bases);
    if escolhidas.is_empty() || !state.models().is_ok_and(|m| m.iter().any(|m| m.supports(Capability::Text))) { return Ok(json!({"bases": []})); }
    let prefs = state.prefs()?;
    let token = CancellationToken::new();
    let _gate = state.take_gate(&token, || {}).await?;
    let mut lista = Vec::new();
    for (entry, _) in &escolhidas {
        if let Ok((sql, tabela)) = base_lookup(&state, &prefs, entry, &message, &token).await {
            lista.push(json!({"id": entry.id, "name": entry.name, "sql": sql, "columns": tabela.columns, "rows": tabela.rows, "more": tabela.more, "assinatura": crate::core::bases::assinatura(&tabela)}));
        }
    }
    Ok(json!({"bases": lista}))
}

pub(super) fn base_json(root: &std::path::Path, e: &crate::core::bases::Base) -> Value {
    let installed = crate::core::bases::installed(root, &e.id);
    json!({"id": e.id, "name": e.name, "publisher": e.publisher, "description": e.description, "license": e.license,
        "repository": e.repository, "source": e.source_url(), "commit": e.commit, "download": e.bytes, "origin": e.origin,
        "current": installed.as_ref().is_some_and(|i| i.commit == e.commit),
        "installed": installed.map(|i| json!({"commit": i.commit, "version": i.version, "bytes": i.bytes, "installedAt": i.installed_at}))})
}

/// Catálogo (da Ayla e aprovado pela pessoa), com o que está instalado neste computador.
#[tauri::command]
pub fn bases_list(state: tauri::State<'_, Core>) -> Value {
    json!(crate::core::bases::catalog(&state.root).iter().map(|e| base_json(&state.root, e)).collect::<Vec<_>>())
}

/// Baixa o commit fixado (tamanho e SHA-256 conferidos), monta e confere a base. Também atualiza.
#[tauri::command]
pub async fn bases_install(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    use crate::core::bases;
    let entry = bases::find(&state.root, &id).ok_or("Base desconhecida")?;
    let dir = bases::dir(&state.root);
    fs::create_dir_all(&dir).map_err(|_| "Não foi possível criar a pasta das bases")?;
    let archive = dir.join(format!(".{}.tar.gz.part", entry.id));
    let part = dir.join(format!(".{}.db.part", entry.id));
    let token = CancellationToken::new();
    let result = async {
        crate::core::runtime::download(&entry.archive_url(), entry.bytes, &entry.sha256, &archive, &token, |_| {}).await?;
        let (root, source, target) = (state.root.clone(), archive.clone(), part.clone());
        tauri::async_runtime::spawn_blocking(move || {
            let version = bases::build(&entry, &source, &target)?;
            bases::finish(&root, &entry, &target, version)
        }).await.map_err(|_| "Falha ao montar a base")?
    }.await;
    let _ = fs::remove_file(&archive);
    let _ = fs::remove_file(&part);
    result?;
    // Baixada de novo pelo +: volta para a barra.
    set_source_hidden(&state, &format!("base:{id}"), false)
}

/// Remove a base deste computador (e do catálogo, se foi adicionada por link).
#[tauri::command]
pub fn bases_remove(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    crate::core::bases::find(&state.root, &id).ok_or("Base desconhecida")?;
    crate::core::bases::remove(&state.root, &id)
}

pub(super) fn pending_dir(root: &std::path::Path) -> PathBuf {
    crate::core::bases::dir(root).join(".pendentes")
}

/// Confere um link do GitHub: licença, commit atual, tamanho, formato e se monta sem erro.
/// A cópia montada fica à espera da aprovação da pessoa (`bases_approve`).
#[tauri::command]
pub async fn bases_validate(state: tauri::State<'_, Core>, url: String) -> Result<Value, String> {
    use crate::core::bases::{self, link};
    let link = link::parse(&url)?;
    let client = reqwest::Client::builder().user_agent("Ayla/0.1 (assistente local)").connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(300)).build().map_err(|_| "Falha ao preparar a conexão")?;
    let api = format!("https://api.github.com/repos/{}/{}", link.owner, link.repo);
    let repo: Value = client.get(&api).send().await.map_err(|_| "Não foi possível falar com o GitHub")?
        .error_for_status().map_err(|_| "Repositório não encontrado (ou privado)")?.json().await.map_err(|_| "Resposta do GitHub inválida")?;
    let reference = link.reference.clone().or_else(|| repo["default_branch"].as_str().map(str::to_string)).ok_or("Ramo do repositório desconhecido")?;
    let commit: Value = client.get(format!("{api}/commits/{reference}")).send().await.map_err(|_| "Não foi possível falar com o GitHub")?
        .error_for_status().map_err(|_| "Ramo ou commit não encontrado")?.json().await.map_err(|_| "Resposta do GitHub inválida")?;
    let sha = commit["sha"].as_str().filter(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())).ok_or("Commit inválido")?.to_string();
    let license = repo["license"]["spdx_id"].as_str().filter(|l| *l != "NOASSERTION").unwrap_or("").to_string();
    let name = repo["name"].as_str().unwrap_or(&link.repo).replace(['-', '_'], " ");
    let description = repo["description"].as_str().unwrap_or("").chars().take(400).collect::<String>();
    let pending = pending_dir(&state.root);
    fs::create_dir_all(&pending).map_err(|_| "Não foi possível preparar a validação")?;
    let id = link::id_for(&link);
    let archive = pending.join(format!("{id}.tar.gz"));
    let kept = id.clone();
    let (bytes, sha256) = link::download(&client, &format!("https://codeload.github.com/{}/{}/tar.gz/{sha}", link.owner, link.repo), &archive).await
        .inspect_err(|_| { let _ = fs::remove_file(&archive); })?;
    let (root, path) = (state.root.clone(), link.path.clone());
    let built = tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let format = link::detect(&archive, &path)?;
        let base = link::base(&link, name, description, license, sha, bytes, sha256, format);
        let db = pending.join(format!("{id}.db"));
        let version = bases::build(&base, &archive, &db)?;
        let schema = bases::schema(&db)?;
        let size = fs::metadata(&db).map_or(0, |m| m.len());
        fs::write(pending.join(format!("{id}.json")), serde_json::to_vec(&json!({"base": base, "version": version})).map_err(|_| "Falha ao guardar a validação")?)
            .map_err(|_| "Falha ao guardar a validação")?;
        let tables: Vec<&str> = schema.lines().collect();
        let open = link::OPEN.contains(&base.license.as_str());
        let mut warnings = Vec::new();
        if base.license.is_empty() { warnings.push("O repositório não declara licença: o uso dos dados pode não ser permitido.".to_string()); }
        else if !open { warnings.push(format!("Licença {} não está entre as abertas que a Ayla reconhece; confira os termos.", base.license)); }
        if bases::find(&root, &base.id).is_some() { warnings.push("Já existe uma base com esse repositório; aprovar substitui a anterior.".into()); }
        Ok(json!({"id": base.id, "name": base.name, "repository": base.repository, "commit": base.commit, "license": base.license,
            "licenseOpen": open, "format": match &base.format { bases::Format::Flyway { .. } => "Migrações SQL (SQLite)", bases::Format::Csv { .. } => "Arquivos CSV" },
            "download": bytes, "size": size, "tables": tables, "warnings": warnings, "description": base.description}))
    }).await.map_err(|_| "Falha ao validar a base")?;
    let pending = pending_dir(&state.root);
    let _ = fs::remove_file(pending.join(format!("{kept}.tar.gz")));
    if built.is_err() {
        for ext in ["db", "json"] { let _ = fs::remove_file(pending.join(format!("{kept}.{ext}"))); }
    }
    built
}

/// Id de uma base em validação: vira nome de arquivo em `pending/`, então só letras, números e `-`.
fn valid_pending_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Aprova a base validada: entra no catálogo como curada pela pessoa e fica instalada.
#[tauri::command]
pub fn bases_approve(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    use crate::core::bases;
    if !valid_pending_id(&id) { return Err("Base inválida".into()); }
    let pending = pending_dir(&state.root);
    let saved: Value = fs::read(pending.join(format!("{id}.json"))).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("Valide o link de novo")?;
    let base: bases::Base = serde_json::from_value(saved["base"].clone()).map_err(|_| "Validação inválida")?;
    if base.id != id { return Err("Validação inválida".into()); }
    let mut list = bases::user_catalog(&state.root);
    list.retain(|b| b.id != base.id);
    list.push(base.clone());
    bases::save_user_catalog(&state.root, &list)?;
    bases::finish(&state.root, &base, &pending.join(format!("{id}.db")), saved["version"].as_str().map(str::to_string))?;
    let _ = fs::remove_file(pending.join(format!("{id}.json")));
    Ok(())
}

/// Descarta uma validação não aprovada.
#[tauri::command]
pub fn bases_discard(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    if !valid_pending_id(&id) { return Err("Base inválida".into()); }
    let pending = pending_dir(&state.root);
    for ext in ["db", "json", "tar.gz"] { let _ = fs::remove_file(pending.join(format!("{id}.{ext}"))); }
    Ok(())
}
