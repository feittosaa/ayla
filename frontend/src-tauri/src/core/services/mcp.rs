//! Servidor MCP na Ayla aberta: um socket só do usuário (`run/mcp.sock`), uma linha JSON-RPC por
//! mensagem. Ver `core::mcp` para o protocolo e a ponte `ayla --mcp`.
use super::*;
use crate::core::mcp::{self, Estado};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Abre o socket e atende cada programa conectado. Chamado uma vez ao iniciar a Ayla.
pub async fn servir(app: tauri::AppHandle) {
    use tauri::Manager;
    let Some(state) = app.try_state::<Core>() else { return };
    let caminho = state.root.join(mcp::SOCKET);
    if let Some(pasta) = caminho.parent() { let _ = fs::create_dir_all(pasta); }
    let _ = fs::remove_file(&caminho);
    let Ok(ouvinte) = tokio::net::UnixListener::bind(&caminho) else { eprintln!("Ayla: o socket do MCP não abriu."); return };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&caminho, fs::Permissions::from_mode(0o600));
    }
    while let Ok((conexao, _)) = ouvinte.accept().await {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { atender(app, conexao).await });
    }
}

async fn atender(app: tauri::AppHandle, conexao: tokio::net::UnixStream) {
    let (leitura, mut escrita) = conexao.into_split();
    let mut linhas = BufReader::new(leitura).lines();
    let mut cliente = String::from("programa sem nome");
    while let Ok(Some(linha)) = linhas.next_line().await {
        if linha.trim().is_empty() { continue; }
        let saida = match mcp::ler(&linha) {
            Err(_) => Some(mcp::erro(&Value::Null, -32700, "JSON inválido")),
            Ok((id, metodo, params)) => {
                if metodo == "initialize" { cliente = mcp::nome_do_cliente(&params); }
                match id {
                    None => None, // notificações (ex.: notifications/initialized) não têm resposta
                    Some(id) => Some(match metodo.as_str() {
                        "initialize" => mcp::resposta(&id, mcp::inicio()),
                        "ping" => mcp::resposta(&id, json!({})),
                        "tools/list" => mcp::resposta(&id, mcp::ferramentas()),
                        "tools/call" => mcp::resposta(&id, chamar(&app, &cliente, &params).await),
                        _ => mcp::erro(&id, -32601, "Método não disponível"),
                    }),
                }
            }
        };
        if let Some(saida) = saida {
            if escrita.write_all(format!("{saida}\n").as_bytes()).await.is_err() { break; }
        }
    }
}

/// Programa ainda não autorizado: fica pendente, a Ayla avisa e a chamada é recusada com instrução.
fn autorizado(app: &tauri::AppHandle, raiz: &std::path::Path, cliente: &str) -> Result<(), String> {
    use tauri::Emitter;
    let mut lista = mcp::clientes(raiz);
    match lista.get(cliente) {
        Some(Estado::Permitido) => Ok(()),
        Some(Estado::Recusado) => Err(format!("A pessoa não autorizou \"{cliente}\" a ler dados da Ayla.")),
        Some(Estado::Pendente) => Err(format!("\"{cliente}\" ainda espera autorização na Ayla (Configurações › Opções avançadas › Programas conectados).")),
        None => {
            lista.insert(cliente.to_string(), Estado::Pendente);
            let _ = mcp::gravar_clientes(raiz, &lista);
            let _ = app.emit("mcp-pedido", json!({"cliente": cliente}));
            let _ = crate::core::notify::show(app, "Ayla", &format!("\"{cliente}\" quer ler notas e memórias públicas. Autorize em Configurações › Opções avançadas."));
            Err(format!("Pedi à pessoa para autorizar \"{cliente}\" na Ayla (Configurações › Opções avançadas › Programas conectados). Tente de novo depois."))
        }
    }
}

async fn chamar(app: &tauri::AppHandle, cliente: &str, params: &Value) -> Value {
    use tauri::Manager;
    let Some(state) = app.try_state::<Core>() else { return mcp::texto("A Ayla não está pronta.", true) };
    if let Err(motivo) = autorizado(app, &state.root, cliente) { return mcp::texto(&motivo, true); }
    let Ok(prefs) = state.prefs() else { return mcp::texto("A Ayla não está pronta.", true) };
    let consulta = params.pointer("/arguments/consulta").and_then(Value::as_str).unwrap_or("").trim().chars().take(500).collect::<String>();
    match params["name"].as_str().unwrap_or("") {
        "buscar_notas" => {
            if consulta.is_empty() { return mcp::texto("Informe a consulta.", true); }
            let token = CancellationToken::new();
            let Ok(_gate) = state.take_gate(&token, || {}).await else { return mcp::texto("A Ayla está ocupada; tente de novo.", true) };
            let achados = state.notes_context(&prefs, &consulta, &consulta, "", false, None, &token).await;
            // Trechos conferidos, um a um (decisão do usuário): o que parecer pessoal fica retido.
            let (mut trechos, mut retidas) = (Vec::new(), 0);
            for (titulo, texto, caminho) in achados {
                let nota = crate::core::note_offer::Note { title: titulo.clone(), path: caminho, text: texto.clone(), cut: false };
                if crate::core::note_offer::sensitive(&state, &prefs, &nota, &token).await.is_some() { retidas += 1; } else { trechos.push((titulo, texto)); }
            }
            mcp::texto(&mcp::texto_das_notas(&trechos, retidas), false)
        }
        "buscar_memorias" => {
            let token = CancellationToken::new();
            let fatos = if consulta.is_empty() {
                state.store.lock().ok().and_then(|db| db.facts(None).ok()).unwrap_or_default()
            } else {
                state.recall(&prefs, &consulta, None, &token).await
            };
            let publicas: Vec<String> = fatos.into_iter().filter(|f| f.privacy == Privacy::Public && f.project_id.is_none()).map(|f| format!("- {}", f.content)).collect();
            mcp::texto(&if publicas.is_empty() { "Nenhuma memória pública.".to_string() } else { publicas.join("\n") }, false)
        }
        _ => mcp::texto("Ferramenta desconhecida.", true),
    }
}

/// Programas conectados por MCP e o estado de cada um (Configurações › Opções avançadas).
#[tauri::command]
pub fn mcp_clientes(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "ayla".into());
    Ok(json!({"comando": format!("{exe} --mcp"), "clientes": mcp::clientes(&state.root)}))
}

/// `estado`: "permitido", "recusado" ou "remover".
#[tauri::command]
pub fn mcp_cliente_definir(state: tauri::State<'_, Core>, cliente: String, estado: String) -> Result<(), String> {
    let mut lista = mcp::clientes(&state.root);
    if !lista.contains_key(&cliente) { return Err("Programa não encontrado".into()); }
    match estado.as_str() {
        "permitido" => { lista.insert(cliente, Estado::Permitido); }
        "recusado" => { lista.insert(cliente, Estado::Recusado); }
        "remover" => { lista.remove(&cliente); }
        _ => return Err("Estado inválido".into()),
    }
    mcp::gravar_clientes(&state.root, &lista)
}
