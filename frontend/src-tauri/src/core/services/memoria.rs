//! Memória semântica: vetores, lista, gravação e extração automática em segundo plano.
use super::*;

pub(super) async fn cloud_embedding(
    state: &Core,
    prefs: &Preferences,
    request: &CapabilityRequest,
    token: &CancellationToken,
) -> Result<(String, Vec<f32>), String> {
    let gate = policy::cloud_gate(
        prefs.usage_mode,
        request.sensitivity,
        request.reviewed,
        true,
        request.request_cloud,
        &request.text,
    );
    if !gate.allowed {
        return Err(gate.reason);
    }
    let model = request
        .cloud_model
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&prefs.cloud_model);
    if model.is_empty() || prefs.cloud_endpoint.is_empty() {
        return Err("Configure o provedor e informe o modelo de memória cloud".into());
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|_| "Falha no cliente cloud")?;
    let response = tokio::select! {_=token.cancelled()=>return Err("Tarefa interrompida".into()),r=client.post(format!("{}/embeddings",prefs.cloud_endpoint.trim_end_matches('/'))).bearer_auth(state.key()?).json(&json!({"model":model,"input":request.text})).send()=>r.map_err(|_|"Não foi possível consultar modelo cloud")?};
    let response = response.error_for_status().map_err(|_| "Provedor não aceitou o modelo de memória")?;
    let bytes = tokio::select! {
        _ = token.cancelled() => return Err("Tarefa interrompida".into()),
        body = crate::core::http_body::complete(response, 4 << 20, "Resposta do modelo de memória grande demais", "Resposta inválida") => body?,
    };
    let mut data: Value = serde_json::from_slice(&bytes).map_err(|_| "Resposta inválida")?;
    let embedding = data.pointer_mut("/data/0/embedding").ok_or("Vetor inválido")?.take();
    let vector: Vec<f32> = serde_json::from_value(embedding).map_err(|_| "Vetor inválido")?;
    if vector.is_empty() || vector.iter().any(|n| !n.is_finite()) {
        return Err("Vetor inválido".into());
    }
    Ok((format!("cloud:{}:{model}", prefs.cloud_endpoint), vector))
}

#[tauri::command]
pub async fn semantic_memory(
    state: tauri::State<'_, Core>,
    request: CapabilityRequest,
    search: bool,
) -> Result<Value, String> {
    if request.text.trim().is_empty() || request.text.len() > 100000 {
        return Err("Texto vazio ou muito longo".into());
    }
    let _gate = state
        .runtime
        .gate
        .try_lock()
        .map_err(|_| "Já existe uma tarefa em andamento")?;
    let token = state.job(&request.id)?;
    let result = async {
        let prefs = state.prefs()?;
        let use_cloud = prefs.usage_mode == UsageMode::CloudOnly || request.request_cloud;
        // Prefixos de busca só no modelo local; a nuvem recebe exatamente o texto revisado.
        let text = if search { memory::query_text(&request.text) } else { memory::document_text(&request.text) };
        let (model_id, vector) = if use_cloud {
            cloud_embedding(&state, &prefs, &request, &token).await?
        } else {
            let model = state.memory_model(&prefs).ok_or("Ative a memória em Configurações para usar esta ferramenta")?;
            state.backfill(&prefs, &model, &token).await?;
            let vector = state.runtime.embed(&model, &prefs, &text, &token).await?;
            (model.id, vector)
        };
        if !search {
            let db = state.store.lock().map_err(|_| "Dados ocupados")?;
            db.insert_semantic_note(request.text.trim(), &model_id, &vector).map_err(|_| "Não foi possível salvar memória")?;
            return Ok(json!({"saved":true}));
        }
        let results: Vec<Value> = state.search(&model_id, &vector, &request.text, 0.0, 5, Scope::visible(None))?
            .into_iter()
            .map(|(fact, score)| json!({"content":fact.content,"score":score}))
            .collect();
        Ok(json!({"results":results}))
    }
    .await;
    state.finish(&request.id);
    result
}

#[tauri::command]
pub fn memory_list(state: tauri::State<'_, Core>, project: Option<String>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let facts = state.store.lock().map_err(|_| "Dados ocupados")?.facts(project.as_deref()).map_err(|_| "Falha ao consultar memórias")?;
    Ok(json!({"facts":facts,"enabled":prefs.memory_auto,"ready":state.memory_model(&prefs).is_some()}))
}
#[tauri::command]
pub fn conversation_memories(state: tauri::State<'_, Core>, id: String) -> Result<Vec<Fact>, String> {
    state.store.lock().map_err(|_| "Dados ocupados")?.conversation_facts(&id).map_err(|_| "Falha ao consultar memórias".into())
}
/// Cria (sem `id`) ou edita uma memória pelo painel. O vetor é recalculado depois, em segundo plano.
#[tauri::command]
pub fn memory_save(state: tauri::State<'_, Core>, id: Option<String>, content: String, privacy: Privacy, project: Option<String>) -> Result<(), String> {
    let content = content.trim();
    if content.chars().count() < 3 || content.chars().count() > 1000 {
        return Err("A memória deve ter entre 3 e 1000 caracteres".into());
    }
    let db = state.store.lock().map_err(|_| "Dados ocupados")?;
    match id {
        Some(id) => db.update_fact(&id, Some(content), Some(privacy)).map_err(|_| "Memória não encontrada".to_string()),
        None => {
            if let Some(id) = &project {
                db.project(id).ok().flatten().ok_or("Projeto não encontrado")?;
            }
            db.insert_fact(content, "fato", privacy, "manual", None, project.as_deref()).map(|_| ()).map_err(|_| "Não foi possível salvar memória".to_string())
        }
    }
}
#[tauri::command]
pub fn memory_delete(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    state.store.lock().map_err(|_| "Dados ocupados")?.delete_fact(&id).map_err(|_| "Não foi possível apagar".to_string())?
        .then_some(())
        .ok_or_else(|| "Memória não encontrada".into())
}

/// Chamado periodicamente: extrai memórias de conversas paradas e completa vetores.
pub async fn memory_tick(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    let Some(state) = app.try_state::<Core>() else { return };
    let Ok(prefs) = state.prefs() else { return };
    let idle = state.last_activity.lock().map(|t| t.elapsed() >= Duration::from_secs(memory::IDLE_SECONDS)).unwrap_or(false);
    if !prefs.memory_auto || !idle {
        return;
    }
    let Ok(_gate) = state.runtime.gate.try_lock() else { return };
    let pending = state.store.lock().ok().and_then(|db| db.pending_extraction().ok().flatten());
    let Some((conversation, _, until)) = pending else {
        // Sem conversa para ler: o perfil acompanha as memórias, em silêncio.
        let token = CancellationToken::new();
        if let Ok(mut slot) = state.background.lock() { *slot = Some(token.clone()); }
        let mudou = atualizar_perfil(&state, &prefs, &token).await;
        // Depois do perfil, um resumo de conversa por vez, com intervalo entre eles.
        if !mudou && !token.is_cancelled() { resumir_conversa(&state, &prefs, &token).await; }
        if let Ok(mut slot) = state.background.lock() { *slot = None; }
        if mudou { let _ = app.emit("perfil-atualizado", json!({})); }
        return;
    };
    if state.memory_model(&prefs).is_none() { return; }
    let token = CancellationToken::new();
    if let Ok(mut slot) = state.background.lock() {
        *slot = Some(token.clone());
    }
    let result = state.remember(&prefs, &conversation, "auto", &token).await;
    if let Ok(mut slot) = state.background.lock() {
        *slot = None;
    }
    match result {
        Ok(facts) => { let _ = app.emit("memory-updated", json!({"conversation":conversation,"facts":facts})); }
        // Sem modelo de conversa local, a extração aguarda; outros erros não repetem em laço.
        Err(_) if token.is_cancelled() => {}
        Err(_) => state.advance_failed_extraction(&prefs, &conversation, until),
    }
}

/// Refaz o perfil (ou só a parte pública de um texto editado) quando preciso. Devolve se mudou.
/// Tudo com o modelo local; sem ele, espera. A parte pública vem só das memórias não sensíveis
/// (ou do texto editado) e passa pela conferência de nota antes de poder ir à nuvem.
pub(super) async fn atualizar_perfil(state: &Core, prefs: &Preferences, token: &CancellationToken) -> bool {
    let Ok(memorias) = state.store.lock().map_err(|_| ()).and_then(|db| db.facts(None).map_err(|_| ())) else { return false };
    let mut perfil = perfil::ler(&state.root);
    let acao = perfil::acao(&perfil, &memorias);
    if acao == perfil::Acao::Nada { return false; }
    if acao == perfil::Acao::Limpar {
        perfil = perfil::Perfil { atualizado_em: store::now(), ..perfil::Perfil::default() };
        return perfil::gravar(&state.root, &perfil).is_ok();
    }
    let Ok(model) = state.models().and_then(|l| models::choose(&l, Capability::Text, state.budget(prefs), prefs.context_tokens, None)) else { return false };
    let pedir = |(mensagens, esquema): (Vec<Value>, Value), nome: &'static str| {
        let model = model.clone();
        async move { state.runtime.complete_json(&model, prefs, mensagens, esquema, token).await.ok().and_then(|raw| perfil::campo(&raw, nome)) }
    };
    let fonte_publica = if acao == perfil::Acao::Gerar {
        let Some(texto) = pedir(perfil::pedido_escrever(&memorias), "perfil").await else { return false };
        perfil.texto = texto;
        perfil.base = perfil::base(&memorias);
        perfil::sem_sensiveis(&memorias).iter().filter(|f| f.project_id.is_none()).map(|f| format!("- {}", f.content)).collect::<Vec<_>>().join("\n")
    } else {
        perfil.texto.clone()
    };
    let publico = if fonte_publica.trim().is_empty() { Some(String::new()) } else { pedir(perfil::pedido_publico(&fonte_publica), "publico").await };
    let Some(publico) = publico else { return false };
    if token.is_cancelled() { return false; }
    let nota = crate::core::note_offer::Note { title: "Perfil do usuário".into(), path: String::new(), text: publico.clone(), cut: false };
    let retido = !publico.is_empty() && crate::core::note_offer::sensitive(state, prefs, &nota, token).await.is_some();
    if token.is_cancelled() { return false; }
    perfil.publico = if retido { String::new() } else { publico };
    perfil.retido = retido;
    perfil.pendente = false;
    perfil.atualizado_em = store::now();
    perfil::gravar(&state.root, &perfil).is_ok()
}

/// Último resumo de conversa feito nas pausas.
static ULTIMO_RESUMO: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

/// Resume a conversa pendente mais recente, com o modelo local, no máximo uma a cada
/// `conversas::INTERVALO_SEGUNDOS`. Resposta inválida do modelo grava resumo vazio para não
/// repetir em laço (a conversa volta a ser resumida quando tiver mensagens novas).
pub(super) async fn resumir_conversa(state: &Core, prefs: &Preferences, token: &CancellationToken) -> bool {
    if ULTIMO_RESUMO.lock().ok().and_then(|t| *t).is_some_and(|t| t.elapsed() < Duration::from_secs(super::super::conversas::INTERVALO_SEGUNDOS)) { return false; }
    resumir_agora(state, prefs, token).await
}

pub(super) async fn resumir_agora(state: &Core, prefs: &Preferences, token: &CancellationToken) -> bool {
    use super::super::conversas;
    let Some((conversa, ultima)) = state.store.lock().ok().and_then(|db| db.pending_summary(conversas::RECENTES).ok().flatten()) else { return false };
    let Ok(model) = state.models().and_then(|l| models::choose(&l, Capability::Text, state.budget(prefs), prefs.context_tokens, None)) else { return false };
    let Some((titulo, turnos)) = state.store.lock().ok().and_then(|db| Some((db.conversation_title(&conversa).ok()?, db.turns_between(&conversa, 0, ultima, 40).ok()?))) else { return false };
    if let Ok(mut t) = ULTIMO_RESUMO.lock() { *t = Some(Instant::now()); }
    let (mensagens, esquema) = conversas::pedido(&titulo, &turnos);
    let resposta = state.runtime.complete_json(&model, prefs, mensagens, esquema, token).await;
    if token.is_cancelled() { return false; }
    let resumo = resposta.ok().and_then(|raw| conversas::ler_resumo(&raw)).unwrap_or_default();
    state.store.lock().ok().is_some_and(|db| db.save_summary(&conversa, &resumo, ultima).is_ok())
}

/// Conversas que a Ayla lembra (resumos locais), do escopo exato.
#[tauri::command]
pub fn resumos_listar(state: tauri::State<'_, Core>, project: Option<String>) -> Result<Value, String> {
    let lista = state.store.lock().map_err(|_| "Dados ocupados")?.summaries(project.as_deref()).map_err(|_| "Falha ao ler os resumos")?;
    Ok(Value::Array(lista.into_iter().map(|(id, titulo, resumo, quando)| json!({"conversation":id,"title":titulo,"summary":resumo,"updated_at":quando})).collect()))
}
#[tauri::command]
pub fn resumo_esquecer(state: tauri::State<'_, Core>, conversation: String) -> Result<(), String> {
    state.store.lock().map_err(|_| "Dados ocupados")?.forget_summary(&conversation).map_err(|_| "Não foi possível esquecer")?
        .then_some(()).ok_or_else(|| "Resumo não encontrado".into())
}

#[tauri::command]
pub fn perfil_ler(state: tauri::State<'_, Core>) -> Result<perfil::Perfil, String> {
    Ok(perfil::ler(&state.root))
}
/// Texto escrito pela pessoa: passa a valer nas respostas locais na hora; a parte pública é
/// refeita e conferida em segundo plano, e até lá nada do perfil vai à nuvem.
#[tauri::command]
pub fn perfil_salvar(state: tauri::State<'_, Core>, texto: String) -> Result<perfil::Perfil, String> {
    let texto = texto.trim();
    if texto.chars().count() > perfil::LIMITE { return Err(format!("O perfil deve ter até {} caracteres", perfil::LIMITE)); }
    let anterior = perfil::ler(&state.root);
    let novo = perfil::Perfil { texto: texto.into(), publico: String::new(), base: anterior.base, editado: true, pendente: !texto.is_empty(), retido: false, atualizado_em: store::now() };
    perfil::gravar(&state.root, &novo)?;
    Ok(novo)
}
/// Volta ao perfil automático: a Ayla o reescreve a partir das memórias na próxima pausa (até lá,
/// o texto atual continua nas respostas locais e nada do perfil vai à nuvem).
#[tauri::command]
pub fn perfil_restaurar(state: tauri::State<'_, Core>) -> Result<perfil::Perfil, String> {
    let novo = perfil::Perfil { texto: perfil::ler(&state.root).texto, atualizado_em: store::now(), ..perfil::Perfil::default() };
    perfil::gravar(&state.root, &novo)?;
    Ok(novo)
}

/// Modelo de transcrição só para prévia ao vivo; nunca usado no texto final.
pub const PREVIEW_TRANSCRIBER: &str = "whisper-tiny";
impl Core {
    pub(super) fn advance_failed_extraction(&self, prefs: &Preferences, conversation: &str, until: i64) {
        // Consultar os modelos antes de travar o banco para escrever o cursor.
        let Ok(models) = self.models() else { return };
        if models::choose(&models, Capability::Text, self.budget(prefs), prefs.context_tokens, None).is_ok() {
            if let Ok(db) = self.store.lock() {
                let _ = db.set_memory_cursor(conversation, until);
            }
        }
    }
    /// Transcritor final (ou de prévia). Sem o preferido, usa o outro disponível.
    pub(super) fn transcriber(&self, prefs: &Preferences, preview: bool) -> Result<Model, String> {
        let all = self.models()?;
        let (preferred, other): (Vec<Model>, Vec<Model>) = all.into_iter().partition(|m| (m.catalog.as_deref() == Some(PREVIEW_TRANSCRIBER)) == preview);
        let budget = self.budget(prefs);
        models::choose(&preferred, Capability::Transcription, budget, prefs.context_tokens, None)
            .or_else(|_| models::choose(&other, Capability::Transcription, budget, prefs.context_tokens, None))
            .map_err(|_| "Ative a voz em Configurações para usar o microfone".into())
    }
}

#[cfg(test)]
mod testes_perfil {
    use super::*;

    /// Core em pasta temporária com os modelos instalados (só as definições vêm do banco real).
    fn core_com_modelos() -> (Core, std::path::PathBuf) {
        let dados = std::path::PathBuf::from(std::env::var("AYLA_AVAL_DADOS").expect("AYLA_AVAL_DADOS"));
        let root = std::env::temp_dir().join(format!("ayla-memoria-real-{}", store::id()));
        fs::create_dir_all(&root).unwrap();
        for pasta in ["models", "runtimes"] { std::os::unix::fs::symlink(dados.join(pasta), root.join(pasta)).unwrap(); }
        if dados.join("preferences.json").exists() { fs::copy(dados.join("preferences.json"), root.join("preferences.json")).unwrap(); }
        let real = rusqlite::Connection::open_with_flags(dados.join("ayla.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let modelos: Vec<(String, String)> = real.prepare("SELECT * FROM models").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        drop(real);
        let core = Core::open(root.clone()).unwrap();
        { let db = core.store.lock().unwrap(); for (id, def) in &modelos { db.save_model(id, def).unwrap(); } }
        (core, root)
    }

    /// Resumo de conversas fictícias com o modelo local e busca da certa por um pedido que retoma o assunto.
    #[tokio::test]
    #[ignore = "usa o modelo local instalado; rode com AYLA_AVAL_DADOS"]
    async fn conversa_anterior_resumida_e_encontrada() {
        let (core, root) = core_com_modelos();
        let prefs = core.prefs().unwrap();
        let (rpg, bolo, atual) = {
            let db = core.store.lock().unwrap();
            let turno = |c: &str, p: &str, r: &str| db.save_turn(c, db.placement(c, None, None).unwrap().0, p, r, true, &[], &[], None).unwrap();
            let rpg = db.create_conversation("Habilidades sem traço", None).unwrap();
            turno(&rpg.id, "no meu RPG Terra Una os traços dão força; queria habilidades tão fortes quanto a Vontade Inabalável do Barth para humanos sem traço", "Ideias: Determinação Férrea, Instinto de Combate, Fôlego Final…");
            turno(&rpg.id, "gostei da Determinação Férrea, deixa ela uma vez por sessão", "Pronto: Determinação Férrea, uma vez por sessão, ignora um ferimento grave.");
            let bolo = db.create_conversation("Bolo de cenoura", None).unwrap();
            turno(&bolo.id, "receita de bolo de cenoura fofinho", "Ingredientes: 3 cenouras, 4 ovos…");
            turno(&bolo.id, "e a cobertura de chocolate?", "Cobertura: 4 colheres de chocolate em pó, manteiga…");
            let atual = db.create_conversation("nova", None).unwrap();
            (rpg.id, bolo.id, atual.id)
        };
        let token = CancellationToken::new();
        for _ in 0..2 {
            let t = Instant::now();
            assert!(resumir_agora(&core, &prefs, &token).await);
            eprintln!("resumo em {} ms", t.elapsed().as_millis());
        }
        {
            let db = core.store.lock().unwrap();
            for c in [&rpg, &bolo] { eprintln!("{}: {}", db.conversation_title(c).unwrap(), db.conn_resumo(c)); }
        }
        let t = Instant::now();
        let achadas = core.conversas_relacionadas(&prefs, "lembra daquela habilidade que a gente criou pra quem não tem traço? quero ajustar", None, &atual, &token).await;
        eprintln!("busca em {} ms: {:?}", t.elapsed().as_millis(), achadas.iter().map(|a| &a.0).collect::<Vec<_>>());
        assert_eq!(achadas.first().map(|a| a.0.as_str()), Some("Habilidades sem traço"));
        assert!(!achadas.iter().any(|a| a.0 == "Bolo de cenoura"), "o bolo não tem relação");
        drop(core);
        fs::remove_dir_all(root).unwrap();
    }

    /// Correção numa conversa fictícia vira uma preferência de trabalho.
    #[tokio::test]
    #[ignore = "usa o modelo local instalado; rode com AYLA_AVAL_DADOS"]
    async fn correcao_vira_preferencia_de_trabalho() {
        let (core, root) = core_com_modelos();
        let prefs = core.prefs().unwrap();
        let conversa = {
            let db = core.store.lock().unwrap();
            let c = db.create_conversation("t", None).unwrap();
            db.save_turn(&c.id, db.placement(&c.id, None, None).unwrap().0, "reescreve o capítulo 3 do meu conto corrigindo os erros", "Aqui está o começo corrigido: Era uma vez…", true, &[], &[], None).unwrap();
            db.save_turn(&c.id, db.placement(&c.id, None, None).unwrap().0, "não, eu queria o capítulo inteiro reescrito, não só o começo. sempre que eu pedir pra corrigir algo, reescreve tudo", "Entendido, aqui está o capítulo inteiro…", true, &[], &[], None).unwrap();
            db.save_turn(&c.id, db.placement(&c.id, None, None).unwrap().0, "perfeito, assim mesmo", "Que bom!", true, &[], &[], None).unwrap();
            c.id
        };
        let token = CancellationToken::new();
        let t = Instant::now();
        let aprendidas = core.remember(&prefs, &conversa, "auto", &token).await.unwrap();
        eprintln!("extração ({} ms): {:?}", t.elapsed().as_millis(), aprendidas.iter().map(|f| (&f.kind, &f.content)).collect::<Vec<_>>());
        assert!(aprendidas.iter().any(|f| { let c = f.content.to_lowercase(); c.contains("inteir") || c.contains("tudo") || c.contains("complet") }), "deve aprender a preferência de reescrita completa");
        drop(core);
        fs::remove_dir_all(root).unwrap();
    }

    /// Perfil escrito pelo modelo local a partir de memórias fictícias, em pasta temporária.
    /// Só lê do banco real as definições dos modelos instalados (`AYLA_AVAL_DADOS=<pasta de dados>`).
    #[tokio::test]
    #[ignore = "usa o modelo local instalado; rode com AYLA_AVAL_DADOS"]
    async fn perfil_real_com_memorias_ficticias() {
        let dados = std::path::PathBuf::from(std::env::var("AYLA_AVAL_DADOS").expect("AYLA_AVAL_DADOS"));
        let root = std::env::temp_dir().join(format!("ayla-perfil-real-{}", store::id()));
        fs::create_dir_all(&root).unwrap();
        for pasta in ["models", "runtimes"] { std::os::unix::fs::symlink(dados.join(pasta), root.join(pasta)).unwrap(); }
        if dados.join("preferences.json").exists() { fs::copy(dados.join("preferences.json"), root.join("preferences.json")).unwrap(); }
        let real = rusqlite::Connection::open_with_flags(dados.join("ayla.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let modelos: Vec<(String, String)> = real.prepare("SELECT * FROM models").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        drop(real);
        let core = Core::open(root.clone()).unwrap();
        let prefs = core.prefs().unwrap();
        {
            let db = core.store.lock().unwrap();
            for (id, def) in &modelos { db.save_model(id, def).unwrap(); }
            for (texto, privacidade) in [
                ("O usuário prefere respostas diretas, em português, sem enrolação.", Privacy::Uncertain),
                ("O usuário mestra uma campanha de RPG chamada Terra Una, com o personagem Barth.", Privacy::Uncertain),
                ("O usuário programa em Rust e TypeScript e usa Linux com Hyprland.", Privacy::Uncertain),
                ("O usuário quer notas reescritas por inteiro, não só o trecho corrigido.", Privacy::Uncertain),
                ("O usuário mora na Rua das Acácias, 120, em Fortaleza.", Privacy::Sensitive),
                ("O usuário faz tratamento para ansiedade.", Privacy::Sensitive),
                ("A irmã do usuário se chama Marina e trabalha num hospital.", Privacy::Sensitive),
            ] { db.insert_fact(texto, "fato", privacidade, "auto", None, None).unwrap(); }
        }
        let token = CancellationToken::new();
        let inicio = Instant::now();
        assert!(atualizar_perfil(&core, &prefs, &token).await, "deve escrever o perfil");
        let perfil = perfil::ler(&root);
        eprintln!("perfil ({} ms):\n{}\n\npúblico (retido={}):\n{}", inicio.elapsed().as_millis(), perfil.texto, perfil.retido, perfil.publico);
        assert!(perfil.texto.contains("Terra Una"));
        assert!(perfil.texto.chars().count() <= 160 + 140 * 7, "perfil proporcional às memórias");
        for proibido in ["Acácias", "Fortaleza", "ansiedade", "Marina", "hospital"] {
            assert!(!perfil.publico.contains(proibido), "{proibido} não pode ir à nuvem");
        }
        assert!(!atualizar_perfil(&core, &prefs, &token).await, "sem memória nova, não refaz");
        // Custo de buscar memórias em toda resposta local: a primeira carrega o modelo de memória.
        for pergunta in ["me ajuda com uma habilidade nova pro Barth", "qual linguagem eu uso?"] {
            let t = Instant::now();
            let achadas = core.recall(&prefs, pergunta, None, &token).await;
            eprintln!("busca \"{pergunta}\": {} ms, {:?}", t.elapsed().as_millis(), achadas.iter().map(|f| &f.content).collect::<Vec<_>>());
        }
        drop(core);
        fs::remove_dir_all(root).unwrap();
    }
}
