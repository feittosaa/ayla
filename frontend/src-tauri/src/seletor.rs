//! Seletor de arquivos: pelo portal do sistema (xdg-desktop-portal), o mesmo que os outros
//! programas usam; no Hyprland do usuário abre o seletor do KDE, com ícones e miniaturas
//! (decisão do usuário, 09/12/2026). Sem portal, ou se ele falhar, abre o do GTK3 (Tauri).
use std::collections::HashMap;
use std::path::PathBuf;
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

/// O que pedir: abrir um ou vários arquivos, uma pasta, ou salvar com um nome sugerido.
#[derive(Clone, Debug, Default)]
pub struct Pedido {
    pub titulo: Option<String>,
    /// (nome, extensões sem ponto).
    pub filtros: Vec<(String, Vec<String>)>,
    pub varios: bool,
    pub pasta: bool,
    /// Salvar: o nome sugerido.
    pub salvar: Option<String>,
    /// Pasta em que o seletor abre.
    pub em: Option<PathBuf>,
}

impl Pedido {
    pub fn arquivo() -> Self { Self::default() }
    pub fn arquivos() -> Self { Self { varios: true, ..Default::default() } }
    pub fn pasta() -> Self { Self { pasta: true, ..Default::default() } }
    pub fn salvar(nome: &str) -> Self { Self { salvar: Some(nome.to_string()), ..Default::default() } }
    pub fn titulo(mut self, titulo: &str) -> Self { self.titulo = Some(titulo.to_string()); self }
    pub fn em(mut self, pasta: PathBuf) -> Self { self.em = Some(pasta); self }
    pub fn filtro(mut self, nome: &str, extensoes: &[&str]) -> Self {
        self.filtros.push((nome.to_string(), extensoes.iter().map(|e| e.to_string()).collect()));
        self
    }
}

/// Abre o seletor e devolve o que a pessoa escolheu (vazio se cancelou).
pub async fn escolher(app: &AppHandle, pedido: Pedido) -> Result<Vec<PathBuf>, String> {
    crate::desktop::dialog_focus(app, true).await?;
    let resposta = match portal(&pedido).await {
        Ok(caminhos) => Ok(caminhos),
        Err(_) => gtk(app, pedido).await,
    };
    crate::desktop::dialog_focus(app, false).await?;
    resposta
}

/// Um caminho só (o primeiro escolhido).
pub async fn um(app: &AppHandle, pedido: Pedido) -> Result<Option<PathBuf>, String> {
    Ok(escolher(app, pedido).await?.into_iter().next())
}

/// "*.png" e "*.PNG": o padrão do portal diferencia maiúsculas.
fn padroes(extensoes: &[String]) -> Vec<(u32, String)> {
    extensoes.iter().flat_map(|e| { let e = e.trim_start_matches('.'); [e.to_lowercase(), e.to_uppercase()] })
        .fold(Vec::new(), |mut v, e| { let p = (0u32, format!("*.{e}")); if !v.contains(&p) { v.push(p); } v })
}

/// Pedido ao portal: `OpenFile`/`SaveFile` e a resposta pelo sinal `Response` do pedido.
/// Erro quando não há portal (ou ele falhou): aí vale o seletor do GTK.
#[cfg(not(target_os = "linux"))]
async fn portal(_: &Pedido) -> Result<Vec<PathBuf>, String> { Err("sem portal".into()) }

#[cfg(target_os = "linux")]
async fn portal(pedido: &Pedido) -> Result<Vec<PathBuf>, String> {
    use futures_util::StreamExt;
    use zbus::zvariant::{OwnedValue, Value};
    let falha = |e: zbus::Error| e.to_string();
    let conexao = zbus::Connection::session().await.map_err(falha)?;
    let unico = conexao.unique_name().ok_or("sem nome no barramento")?.trim_start_matches(':').replace('.', "_");
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let token = format!("ayla{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let caminho = format!("/org/freedesktop/portal/desktop/request/{unico}/{token}");
    // Assina a resposta antes de pedir (ela pode chegar antes da volta da chamada).
    let regra = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.freedesktop.portal.Request").map_err(falha)?
        .member("Response").map_err(falha)?.build();
    let mut respostas = zbus::MessageStream::for_match_rule(regra, &conexao, None).await.map_err(falha)?;

    let mut opcoes: HashMap<&str, Value<'_>> = HashMap::new();
    opcoes.insert("handle_token", Value::from(token.as_str()));
    opcoes.insert("modal", Value::from(true));
    let filtros: Vec<(String, Vec<(u32, String)>)> = pedido.filtros.iter().map(|(nome, ext)| (nome.clone(), padroes(ext))).collect();
    if !filtros.is_empty() {
        opcoes.insert("current_filter", Value::from(filtros[0].clone()));
        opcoes.insert("filters", Value::from(filtros));
    }
    if let Some(pasta) = &pedido.em {
        // Caminho em bytes terminados em zero (`ay`), como o portal pede.
        let mut b = pasta.as_os_str().as_encoded_bytes().to_vec(); b.push(0);
        opcoes.insert("current_folder", Value::from(b));
    }
    let (metodo, titulo) = match &pedido.salvar {
        Some(nome) => { opcoes.insert("current_name", Value::from(nome.as_str())); ("SaveFile", "Salvar") }
        None => {
            opcoes.insert("multiple", Value::from(pedido.varios && !pedido.pasta));
            opcoes.insert("directory", Value::from(pedido.pasta));
            ("OpenFile", if pedido.pasta { "Escolher pasta" } else { "Abrir" })
        }
    };
    let titulo = pedido.titulo.as_deref().unwrap_or(titulo);
    let volta = conexao.call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.FileChooser"), metodo, &("", titulo, opcoes)).await.map_err(falha)?;
    let alca: zbus::zvariant::OwnedObjectPath = volta.body().deserialize().map_err(falha)?;
    // Portais antigos devolvem outro caminho para o pedido: vale o que voltou.
    let esperado = if alca.as_str() == caminho { caminho } else { alca.as_str().to_string() };
    while let Some(msg) = respostas.next().await {
        let msg = msg.map_err(falha)?;
        if msg.header().path().map(|p| p.as_str()) != Some(esperado.as_str()) { continue; }
        let (codigo, resultados): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().map_err(falha)?;
        return match codigo {
            0 => {
                let uris: Vec<String> = resultados.get("uris").and_then(|v| v.try_clone().ok()).and_then(|v| Vec::<String>::try_from(v).ok()).unwrap_or_default();
                Ok(uris.iter().filter_map(|u| reqwest::Url::parse(u).ok()?.to_file_path().ok()).collect())
            }
            1 => Ok(Vec::new()), // cancelado
            _ => Err("o portal não abriu o seletor".into()),
        };
    }
    Err("o portal parou de responder".into())
}

async fn gtk(app: &AppHandle, pedido: Pedido) -> Result<Vec<PathBuf>, String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut d = app.dialog().file();
        if let Some(t) = &pedido.titulo { d = d.set_title(t); }
        if let Some(p) = &pedido.em { d = d.set_directory(p); }
        for (nome, ext) in &pedido.filtros { let ext: Vec<&str> = ext.iter().map(String::as_str).collect(); d = d.add_filter(nome, &ext); }
        let caminhos = if let Some(nome) = &pedido.salvar { d.set_file_name(nome).blocking_save_file().into_iter().collect() }
            else if pedido.pasta { d.blocking_pick_folder().into_iter().collect() }
            else if pedido.varios { d.blocking_pick_files().unwrap_or_default() }
            else { d.blocking_pick_file().into_iter().collect::<Vec<_>>() };
        caminhos.into_iter().filter_map(|c| c.into_path().ok()).collect()
    }).await.map_err(|_| "Não foi possível abrir o seletor de arquivos".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padroes_nas_duas_caixas_sem_repetir() {
        assert_eq!(padroes(&["png".into(), ".JPG".into()]), [(0, "*.png".into()), (0, "*.PNG".into()), (0, "*.jpg".into()), (0, "*.JPG".into())]);
    }

    /// Abre o seletor real pelo portal (`AYLA_TESTE_PORTAL=1`) e imprime o que foi escolhido.
    #[tokio::test]
    #[ignore = "abre o seletor de arquivos do sistema"]
    async fn portal_real() {
        let r = portal(&Pedido::arquivos().titulo("Teste da Ayla").filtro("Imagens", &["png", "jpg"])).await;
        println!("PORTAL {r:?}");
    }
}

#[cfg(test)]
mod real {
    use super::*;

    /// "Salvar" real pelo portal numa pasta (`AYLA_TESTE_PASTA`) com o nome `teste-ayla.txt`.
    #[tokio::test]
    #[ignore = "abre o seletor de arquivos do sistema"]
    async fn portal_salvar_real() {
        let pasta = PathBuf::from(std::env::var("AYLA_TESTE_PASTA").unwrap());
        let r = portal(&Pedido::salvar("teste-ayla.txt").titulo("Teste da Ayla").em(pasta)).await;
        println!("PORTAL {r:?}");
    }
}
