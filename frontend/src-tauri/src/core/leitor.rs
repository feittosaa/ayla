//! Leitor oculto (decisão do usuário, 11/12/2026): abre a página de resultado do Google Lens ou do
//! Bing numa janela invisível do WebKit e lê os links achados (`leitor_oculto.js`), para o Odin
//! encontrar perfis em redes sociais e alimentar o "quem é". A janela não tem acesso ao núcleo
//! (as permissões valem só para `main` e `athena`), não contorna captcha e fecha ao terminar.
use serde::Deserialize;
use std::{sync::{Arc, Mutex}, time::Duration};
use tokio_util::sync::CancellationToken;

/// Rótulo das janelas do leitor: a navegação delas pode ir a sites de fora (só elas).
pub const PREFIXO: &str = "odin-leitor-";
/// Endereço que o script usa para devolver o que leu (interceptado, nunca carregado).
pub const ESQUEMA: &str = "ayla-leitura";
const SCRIPT: &str = include_str!("leitor_oculto.js");
/// Prazo de uma leitura, do envio ao resultado.
pub const PRAZO: Duration = Duration::from_secs(40);

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lido { pub titulo: String, pub url: String, pub miniatura: Option<String> }

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pacote { pub bloqueado: bool, pub itens: Vec<Lido>,
    /// Página em que a verificação apareceu (sem a consulta), para explicar o bloqueio.
    pub endereco: String }

pub fn e_do_leitor(rotulo: &str) -> bool { rotulo.starts_with(PREFIXO) }

/// O pacote devolvido pelo script no endereço `ayla-leitura://r?d=<json>`.
pub fn pacote(url: &tauri::Url) -> Option<Pacote> {
    if url.scheme() != ESQUEMA { return None; }
    let d = url.query_pairs().find(|(k, _)| k == "d")?.1.into_owned();
    let mut p: Pacote = serde_json::from_str(&d).ok()?;
    p.itens.retain(|i| i.url.starts_with("http://") || i.url.starts_with("https://"));
    p.itens.truncate(60);
    for i in &mut p.itens {
        i.titulo = i.titulo.chars().take(200).collect();
        if i.miniatura.as_deref().is_some_and(|m| !(m.starts_with("https://") || m.starts_with("http://"))) { i.miniatura = None; }
    }
    Some(p)
}

/// Abre `inicio` numa janela invisível e espera o pacote (ou o prazo, ou o cancelamento).
pub async fn ler<R: tauri::Runtime>(app: &tauri::AppHandle<R>, inicio: tauri::Url, cancel: &CancellationToken) -> Result<Pacote, String> {
    use tauri::Manager;
    let rotulo = format!("{PREFIXO}{}", super::store::id());
    let (tx, rx) = tokio::sync::oneshot::channel::<Option<Pacote>>();
    let vaga = Arc::new(Mutex::new(Some(tx)));
    let janela = tauri::WebviewWindowBuilder::new(app, &rotulo, tauri::WebviewUrl::External(inicio))
        .title("Odin")
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .inner_size(1280.0, 900.0)
        .initialization_script(SCRIPT)
        .on_navigation(move |url| {
            if url.scheme() == ESQUEMA {
                if let Some(tx) = vaga.lock().ok().and_then(|mut v| v.take()) { let _ = tx.send(pacote(url)); }
                return false;
            }
            matches!(url.scheme(), "http" | "https" | "file" | "about" | "data" | "blob")
        })
        .build()
        .map_err(|_| "Não foi possível abrir o leitor")?;
    let resultado = tokio::select! {
        _ = cancel.cancelled() => Err("interrompida".to_string()),
        _ = tokio::time::sleep(PRAZO) => Err("a página não terminou de carregar".to_string()),
        r = rx => r.ok().flatten().ok_or_else(|| "resposta ilegível".to_string()),
    };
    if let Some(w) = app.get_webview_window(&rotulo) { let _ = w.destroy(); } else { let _ = janela.destroy(); }
    resultado
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacote_so_com_enderecos_da_web() {
        let d = r#"{"bloqueado":false,"itens":[{"titulo":"Perfil","url":"https://www.instagram.com/fulano/","miniatura":"https://x.com/a.jpg"},{"titulo":"x","url":"javascript:alert(1)"},{"titulo":"y","url":"https://a.com","miniatura":"data:image/png;base64,AA"}]}"#;
        let url = tauri::Url::parse(&format!("ayla-leitura://r?d={}", urlencoding(d))).unwrap();
        let p = pacote(&url).unwrap();
        assert!(!p.bloqueado);
        assert_eq!(p.itens.len(), 2);
        assert_eq!(p.itens[0].url, "https://www.instagram.com/fulano/");
        assert_eq!(p.itens[1].miniatura, None);
        assert_eq!(pacote(&tauri::Url::parse("https://exemplo.com/?d=%7B%7D").unwrap()), None);
        assert!(pacote(&tauri::Url::parse("ayla-leitura://r?d=nao-json").unwrap()).is_none());
        assert!(e_do_leitor("odin-leitor-abc") && !e_do_leitor("main"));
    }

    fn urlencoding(s: &str) -> String {
        s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
    }
}
