//! Plataformas de nuvem: conexão, login, desconexão e modelos.
use super::*;

/// Plataformas de nuvem e se cada uma está conectada (consulta o cofre do sistema).
#[tauri::command]
pub fn cloud_providers(state: tauri::State<'_, Core>) -> Result<Value, String> {
    Ok(json!(cloud::providers().iter().map(|p| {
        let (connected, account) = if p.login == Login::ChatGpt {
            let session = state.chatgpt_session();
            (session.is_some(), session.and_then(|s| s.email))
        } else {
            (state.vault_get(&cloud::vault_account(p.id)).is_some(), None)
        };
        json!({"id":p.id,"name":p.name,"summary":p.summary,"login":p.login,"keys_url":p.keys_url,"default_model":p.default_model,"images":p.images,"connected":connected,"account":account})
    }).collect::<Vec<_>>()))
}
/// Conecta uma plataforma por chave de API (guardada no cofre ou só nesta sessão).
#[tauri::command]
pub fn cloud_connect(state: tauri::State<'_, Core>, provider: String, key: String, remember: bool) -> Result<(), String> {
    let platform = cloud::provider(&provider).ok_or("Plataforma de nuvem desconhecida")?;
    let key = key.trim();
    if platform.login == Login::ChatGpt || key.len() < 8 || key.len() > 4096 || key.chars().any(char::is_whitespace) {
        return Err("Cole a chave de API completa, sem espaços".into());
    }
    state.vault_set(&cloud::vault_account(platform.id), key, remember)
}
/// Login pelo navegador: OpenRouter (chave da conta) ou "Entrar com ChatGPT" (plano).
#[tauri::command]
pub async fn cloud_login(state: tauri::State<'_, Core>, provider: String, request_id: String) -> Result<Value, String> {
    let platform = cloud::provider(&provider).ok_or("Plataforma de nuvem desconhecida")?;
    let token = state.job(&request_id)?;
    let result = async {
        match platform.login {
            Login::OpenRouter => {
                let key = cloud::openrouter_login(&token).await?;
                let remembered = state.vault_set(&cloud::vault_account(platform.id), &key, true);
                Ok(json!({"account":null,"warning":remembered.err()}))
            }
            Login::ChatGpt => {
                let host = state.host_id()?;
                let previous = state.chatgpt_session();
                let session = cloud::chatgpt_login(&host, previous.as_ref(), &token, store::now()).await?;
                let saved = serde_json::to_string(&session).map_err(|_| "Credencial inválida")?;
                let remembered = state.vault_set(&cloud::vault_account("chatgpt"), &saved, true);
                Ok(json!({"account":session.email,"warning":remembered.err()}))
            }
            Login::Key => Err("Esta plataforma usa chave de API".into()),
        }
    }
    .await;
    state.finish(&request_id);
    result
}
#[tauri::command]
pub async fn cloud_disconnect(state: tauri::State<'_, Core>, provider: String) -> Result<(), String> {
    let platform = cloud::provider(&provider).ok_or("Plataforma de nuvem desconhecida")?;
    if platform.login == Login::ChatGpt {
        if let Some(session) = state.chatgpt_session() {
            cloud::chatgpt_revoke(&session).await;
        }
    }
    state.vault_delete(&cloud::vault_account(platform.id))
}
/// Modelos disponíveis na conta conectada.
#[tauri::command]
pub async fn cloud_models(state: tauri::State<'_, Core>, provider: String, images: Option<bool>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let (api, base, secret) = state.cloud_secret(&prefs, &provider).await?;
    let list = cloud::models(api, &base, &secret, images.unwrap_or(false)).await?;
    Ok(json!(list.into_iter().map(|(id, name)| json!({"id":id,"name":name})).collect::<Vec<_>>()))
}
#[derive(Deserialize)]
pub struct ImageRequest {
    pub id: String,
    pub conversation: String,
    pub prompt: String,
    pub sensitivity: Sensitivity,
    pub reviewed: bool,
}
