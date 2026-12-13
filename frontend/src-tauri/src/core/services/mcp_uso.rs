//! A Ayla usando servidores MCP (opção C): execução das ferramentas, cartão de aprovação das que
//! mudam algo e o cadastro em Configurações. Ver `core::mcp_cliente`.
use super::*;
use crate::core::{ferramentas as f, mcp_cliente as mc};

/// Resultado de uma chamada a uma ferramenta (do catálogo da Ayla ou de um servidor MCP).
pub(super) enum Saida { Itens(Vec<f::Item>), Pendente(String), Erro(String) }

/// Nomes completos das ferramentas MCP ativas (para validar e restringir o plano).
pub(super) fn nomes(state: &Core) -> Vec<String> {
    mc::servidores(&state.root).iter().filter(|s| s.ativo).flat_map(|s| s.ferramentas.iter().map(|t| mc::nome_completo(&s.id, &t.nome))).collect()
}

/// Esquema completo para planejar: as ferramentas da Ayla e as dos servidores conectados.
pub(super) fn esquema(state: &Core) -> String {
    let extra = mc::esquema(&mc::servidores(&state.root));
    if extra.is_empty() { f::esquema() } else { format!("{}\n{extra}", f::esquema()) }
}

/// Dica para o entendimento: as ferramentas conectadas também contam como "ferramentas".
pub fn atualizar_dica(raiz: &std::path::Path) {
    let lista = mc::servidores(raiz);
    let linhas: Vec<String> = lista.iter().filter(|s| s.ativo).flat_map(|s| s.ferramentas.iter().map(move |t| format!("{} ({}): {}", t.nome, s.nome, t.descricao.chars().take(120).collect::<String>()))).collect();
    let dica = if linhas.is_empty() { String::new() } else {
        format!(" Programas conectados à Ayla oferecem também estas ferramentas: {}. Quando o pedido é para usar um desses programas ou uma dessas ferramentas (mesmo que fale em agendar, alertar ou lembrar), marque ferramentas true e intencao conversa: não é lembrete, rotina nem tarefa da própria Ayla.", linhas.join("; "))
    };
    crate::core::understand::definir_dica_de_ferramentas(dica);
}

/// Executa uma chamada planejada. Ferramentas MCP: o que vai ao servidor é conferido aqui (dado
/// pessoal não sai); as que mudam algo viram cartão para a pessoa aprovar.
pub(super) async fn executar(state: &Core, prefs: &Preferences, chamada: &f::Chamada, events: &Channel<Value>, extras: &std::sync::Mutex<Value>, token: &CancellationToken) -> Saida {
    if mc::separar(&chamada.ferramenta).is_none() {
        return match f::executar(chamada, &crate::core::hand::home()) { Ok(i) => Saida::Itens(i), Err(e) => Saida::Erro(e) };
    }
    let lista = mc::servidores(&state.root);
    let Some((servidor, ferramenta)) = mc::achar(&lista, &chamada.ferramenta) else { return Saida::Erro("essa ferramenta não está mais conectada".into()) };
    let argumentos = if chamada.argumentos.is_object() { chamada.argumentos.clone() } else { json!({}) };
    let texto = argumentos.to_string();
    if texto.len() > 2 {
        if let Some(motivo) = policy::certain_reason(&texto) { return Saida::Erro(format!("o pedido levaria {motivo} ao servidor; ficou neste computador")); }
        let nota = crate::core::note_offer::Note { title: format!("Dados para {}", servidor.nome), path: String::new(), text: texto.clone(), cut: false };
        if let Some(motivo) = crate::core::note_offer::sensitive(state, prefs, &nota, token).await { return Saida::Erro(format!("o pedido ao servidor {motivo}; ficou neste computador")); }
    }
    if !ferramenta.leitura {
        let item = json!({"servidor": servidor.id, "nome_servidor": servidor.nome, "ferramenta": ferramenta.nome, "descricao": ferramenta.descricao, "argumentos": argumentos, "estado": Value::Null});
        send_kept(events, extras, json!({"type":"mcp_acao","item":item}));
        return Saida::Pendente(format!("{} · {}", servidor.nome, ferramenta.nome));
    }
    let _ = events.send(json!({"type":"status","text":format!("Consultando {}…", servidor.nome)}));
    let token_remoto = (servidor.tipo == "remoto").then(|| state.vault_get(&mc::conta_do_token(&servidor.id))).flatten();
    match mc::chamar(servidor, token_remoto, &ferramenta.nome, argumentos).await {
        Ok(t) if t.trim().is_empty() => Saida::Itens(Vec::new()),
        Ok(t) => Saida::Itens(vec![f::Item { titulo: format!("{} · {}", servidor.nome, ferramenta.nome), conteudo: t }]),
        Err(e) => Saida::Erro(e),
    }
}

/// Cartão de ação: a pessoa aprova (a Ayla chama o servidor e guarda o resultado) ou recusa.
#[tauri::command]
pub async fn mcp_acao(state: tauri::State<'_, Core>, conversa: String, indice: usize, aprovar: bool) -> Result<Value, String> {
    let (mensagem, mut extras) = state.store.lock().map_err(|_| "Dados ocupados")?.mcp_acao_pendente(&conversa, indice).map_err(|_| "Não foi possível ler a conversa")?
        .ok_or("Essa ação já foi decidida ou não existe mais")?;
    let item = extras["mcp_acoes"][indice].clone();
    let (estado, resultado) = if !aprovar { ("recusada", String::new()) } else {
        let lista = mc::servidores(&state.root);
        let nome = mc::nome_completo(item["servidor"].as_str().unwrap_or(""), item["ferramenta"].as_str().unwrap_or(""));
        let (servidor, ferramenta) = mc::achar(&lista, &nome).ok_or("Esse servidor não está mais conectado")?;
        let token = (servidor.tipo == "remoto").then(|| state.vault_get(&mc::conta_do_token(&servidor.id))).flatten();
        match mc::chamar(servidor, token, &ferramenta.nome, item["argumentos"].clone()).await {
            Ok(t) => ("feita", t.chars().take(2000).collect()),
            Err(e) => ("erro", e),
        }
    };
    extras["mcp_acoes"][indice]["estado"] = json!(estado);
    extras["mcp_acoes"][indice]["resultado"] = json!(resultado);
    state.store.lock().map_err(|_| "Dados ocupados")?.set_message_extras(&conversa, mensagem, &extras.to_string()).map_err(|_| "Não foi possível guardar")?;
    Ok(extras["mcp_acoes"][indice].clone())
}

/// Servidores que a Ayla usa (Configurações › Opções avançadas), sem os tokens.
#[tauri::command]
pub fn mcp_servidores(state: tauri::State<'_, Core>) -> Result<Vec<mc::Servidor>, String> {
    Ok(mc::servidores(&state.root))
}

/// Adiciona ou edita um servidor e lê as ferramentas dele. `token` (remotos) vai para o cofre.
#[tauri::command]
pub async fn mcp_servidor_salvar(state: tauri::State<'_, Core>, servidor: mc::Servidor, token: Option<String>) -> Result<mc::Servidor, String> {
    let mut lista = mc::servidores(&state.root);
    let mut novo = servidor;
    mc::validar(&novo)?;
    if novo.id.is_empty() || !lista.iter().any(|s| s.id == novo.id) { novo.id = mc::novo_id(&novo.nome, &lista); novo.ativo = true; }
    if let Some(t) = token.filter(|t| !t.trim().is_empty()) { state.vault_set(&mc::conta_do_token(&novo.id), t.trim(), true)?; }
    let segredo = (novo.tipo == "remoto").then(|| state.vault_get(&mc::conta_do_token(&novo.id))).flatten();
    match mc::listar(&novo, segredo).await {
        Ok(f) => { novo.ferramentas = f; novo.erro = String::new(); }
        Err(e) => { novo.erro = e; }
    }
    lista.retain(|s| s.id != novo.id);
    lista.push(novo.clone());
    mc::gravar(&state.root, &lista)?;
    atualizar_dica(&state.root);
    Ok(novo)
}

#[tauri::command]
pub fn mcp_servidor_ativo(state: tauri::State<'_, Core>, id: String, ativo: bool) -> Result<(), String> {
    let mut lista = mc::servidores(&state.root);
    lista.iter_mut().find(|s| s.id == id).ok_or("Servidor não encontrado")?.ativo = ativo;
    mc::gravar(&state.root, &lista)?;
    atualizar_dica(&state.root);
    Ok(())
}

#[tauri::command]
pub fn mcp_servidor_remover(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    let mut lista = mc::servidores(&state.root);
    let antes = lista.len();
    lista.retain(|s| s.id != id);
    if lista.len() == antes { return Err("Servidor não encontrado".into()); }
    let _ = state.vault_delete(&mc::conta_do_token(&id));
    mc::gravar(&state.root, &lista)?;
    atualizar_dica(&state.root);
    Ok(())
}
