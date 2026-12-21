//! Extensões locais opcionais. Ficam em `frontend/extras/` (fora deste repositório) e são
//! compiladas só quando a pasta existe (`build.rs` liga `ayla_extras`). Sem ela, nada muda: os
//! ganchos abaixo não atendem nenhum pedido.
//!
//! O que uma extensão responde é sempre feito neste computador, em qualquer modo, e a resposta
//! fica com a origem `privado`: não acompanha envios à nuvem nem vira memória, e a conversa ganha
//! o ícone de sensível na lateral.
use super::*;

#[cfg(ayla_extras)]
#[path = "../../../../extras/rust/mod.rs"]
mod privado;

/// Origem gravada nas respostas das extensões.
pub const ORIGEM: &str = "privado";

/// Resposta de uma extensão: o texto, o cartão guardado com ela (`extras.extra`) e o aviso de
/// roteamento mostrado embaixo.
#[derive(Default)]
#[cfg_attr(not(ayla_extras), allow(dead_code))]
pub struct Resposta {
    pub texto: String,
    pub cartao: Option<Value>,
    pub aviso: Option<String>,
}

/// O que as extensões podem usar da Ayla: o cofre de chaves e o cliente de buscas externas.
#[cfg_attr(not(ayla_extras), allow(dead_code))]
pub struct Acesso<'a> {
    core: &'a Core,
}

#[cfg_attr(not(ayla_extras), allow(dead_code))]
impl Acesso<'_> {
    pub fn chave(&self, conta: &str) -> Option<String> { self.core.vault_get(conta) }
    pub fn guardar_chave(&self, conta: &str, chave: Option<&str>) -> Result<(), String> {
        match chave { Some(chave) => self.core.vault_set(conta, chave, true), None => self.core.vault_delete(conta) }
    }
    pub fn cliente(&self) -> Result<reqwest::Client, String> { search_client() }
    /// Guarda uma imagem baixada como as demais (no projeto ou em Arquivos), do mesmo jeito que a Iris lista.
    pub fn guardar_arquivo(&self, nome: &str, bytes: &[u8], projeto: Option<String>) -> Result<FileInfo, String> {
        self.core.store_file(nome, |dest| fs::write(dest, bytes).map(|()| bytes.len() as u64).map_err(|_| "Não foi possível guardar a imagem".to_string()), projeto, true)
    }
    /// Termos semelhantes ao pedido (até 3, em inglês), pelo modelo local; sem ele, nenhum.
    pub async fn variantes(&self, pedido: &str, termos: &str) -> Vec<String> {
        let Ok(prefs) = self.core.prefs() else { return Vec::new() };
        let token = CancellationToken::new();
        let (_, en, variants) = self.core.search_terms(&prefs, crate::core::images::terms_request(pedido, termos), termos, &token).await;
        let mut out: Vec<String> = Vec::new();
        for v in std::iter::once(en).chain(variants) {
            if !v.trim().is_empty() && !v.eq_ignore_ascii_case(termos) && !out.iter().any(|o| o.eq_ignore_ascii_case(&v)) { out.push(v); }
        }
        out.truncate(3);
        out
    }
}

/// O pedido fica neste computador em qualquer modo (o Automático não pergunta).
pub fn local(message: &str) -> bool {
    #[cfg(ayla_extras)] { privado::local(message) }
    #[cfg(not(ayla_extras))] { let _ = message; false }
}

/// Atende o pedido, se for de uma extensão (`None`: segue o caminho normal).
pub async fn atender(core: &Core, message: &str, status: &(dyn Fn(&str) + Sync)) -> Option<Result<Resposta, String>> {
    #[cfg(ayla_extras)] { privado::atender(&Acesso { core }, message, status).await }
    #[cfg(not(ayla_extras))] { let _ = (core, message, status); None }
}

/// Busca interna de um site cadastrado nas fontes do Odin: o endereço de busca do próprio site
/// e o seletor CSS dos links de resultado. Os leitores de sites específicos ficam só nas
/// extensões; sem elas, nenhum site tem busca interna.
pub fn busca_interna(dominio: &str, termo: &str) -> Option<(String, &'static str)> {
    #[cfg(ayla_extras)] { privado::busca_interna(dominio, termo) }
    #[cfg(not(ayla_extras))] { let _ = (dominio, termo); None }
}

/// Chamadas da interface às extensões (configuração e conferências). Sem extensão: indisponível.
#[tauri::command]
pub async fn extras_call(state: tauri::State<'_, Core>, nome: String, args: Value) -> Result<Value, String> {
    #[cfg(ayla_extras)] { privado::chamar(&Acesso { core: &state }, &nome, &args).await }
    #[cfg(not(ayla_extras))] { let _ = (state, nome, args); Err("Indisponível".into()) }
}

/// Abre um link numa janela privada do navegador padrão (aba nova se já houver uma). Usa a ação
/// "new-private-window" do .desktop do navegador ou a opção conhecida da família dele.
#[tauri::command]
pub fn open_private(url: String, background: Option<bool>) -> Result<(), String> {
    let parsed = reqwest::Url::parse(&url).map_err(|_| "Link inválido")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() { return Err("Só links da web podem ser abertos".into()); }
    let id = std::process::Command::new("xdg-mime").args(["query", "default", "x-scheme-handler/https"]).output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|id| id.ends_with(".desktop") && !id.contains('/'))
        .ok_or("Não achei o navegador padrão")?;
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    let mut dirs = vec![data_home.join("applications"), data_home.join("flatpak/exports/share/applications")];
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(|d| std::path::Path::new(d).join("applications")));
    dirs.push("/var/lib/flatpak/exports/share/applications".into());
    let desktop = dirs.iter().find_map(|d| fs::read_to_string(d.join(&id)).ok()).ok_or("Não achei o navegador padrão")?;
    let name = id.trim_end_matches(".desktop");
    let args = private_command(&id, &desktop, parsed.as_str()).ok_or_else(|| format!("Não sei abrir o {name} em janela privada"))?;
    super::super::cloud::quiet_focus(background.unwrap_or(false));
    use std::os::unix::process::CommandExt;
    std::process::Command::new(&args[0]).args(&args[1..]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .process_group(0).spawn().map(|_| ()).map_err(|_| format!("Não consegui abrir o {name}"))
}

/// Linha `Exec=` de uma seção do arquivo .desktop (`[Desktop Entry]` ou `[Desktop Action …]`).
fn desktop_exec(text: &str, section: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { inside = line == section; continue; }
        if inside { if let Some(exec) = line.strip_prefix("Exec=") { return Some(exec.to_string()); } }
    }
    None
}

/// Opção de janela privada de cada família de navegadores (sem a ação no .desktop).
fn private_flag(id: &str) -> Option<&'static str> {
    let id = id.to_lowercase();
    if ["firefox", "zen", "librewolf", "waterfox", "floorp", "mullvad", "icecat", "torbrowser", "mercury"].iter().any(|f| id.contains(f)) { return Some("--private-window"); }
    if ["chrom", "brave", "vivaldi", "edge", "thorium", "helium", "cromite", "yandex"].iter().any(|f| id.contains(f)) { return Some("--incognito"); }
    if id.contains("opera") { return Some("--private"); }
    if id.contains("epiphany") { return Some("--incognito-mode"); }
    None
}

/// Comando para abrir `url` numa janela privada do navegador (`id` do .desktop e seu conteúdo).
/// Sem jeito conhecido, `None`: nunca abre numa janela comum no lugar.
fn private_command(id: &str, desktop: &str, url: &str) -> Option<Vec<String>> {
    let exec = desktop_exec(desktop, "[Desktop Action new-private-window]").or_else(|| {
        let flag = private_flag(id)?;
        Some(desktop_exec(desktop, "[Desktop Entry]")?.replacen("%u", &format!("{flag} %u"), 1).replacen("%U", &format!("{flag} %U"), 1))
    })?;
    if !exec.contains("%u") && !exec.contains("%U") { return None; }
    let mut args = Vec::new();
    let (mut current, mut quoted, mut any) = (String::new(), false, false);
    for c in exec.chars() {
        match c {
            '"' => { quoted = !quoted; any = true; }
            c if c.is_whitespace() && !quoted => { if any || !current.is_empty() { args.push(std::mem::take(&mut current)); } any = false; }
            c => current.push(c),
        }
    }
    if any || !current.is_empty() { args.push(current); }
    let args: Vec<String> = args.into_iter().filter_map(|a| match a.as_str() {
        "%u" | "%U" => Some(url.to_string()),
        a if a.starts_with('%') && a.len() == 2 => None,
        _ => Some(a),
    }).collect();
    (!args.is_empty()).then_some(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abre_em_janela_privada_pela_acao_do_navegador_ou_pela_opcao_da_familia() {
        let zen = "[Desktop Entry]\nExec=/usr/bin/flatpak run --file-forwarding app.zen_browser.zen @@u %u @@\n[Desktop Action new-private-window]\nExec=/usr/bin/flatpak run --file-forwarding app.zen_browser.zen --private-window @@u %u @@\n";
        assert_eq!(private_command("app.zen_browser.zen.desktop", zen, "https://x.com/a").unwrap(),
            ["/usr/bin/flatpak", "run", "--file-forwarding", "app.zen_browser.zen", "--private-window", "@@u", "https://x.com/a", "@@"]);
        let chrome = "[Desktop Entry]\nName=Chrome\nExec=\"/opt/google/chrome/chrome\" %U\n";
        assert_eq!(private_command("google-chrome.desktop", chrome, "https://x.com").unwrap(), ["/opt/google/chrome/chrome", "--incognito", "https://x.com"]);
        let firefox = "[Desktop Entry]\nExec=firefox %u\n[Desktop Action new-window]\nExec=firefox --new-window %u\n";
        assert_eq!(private_command("firefox.desktop", firefox, "https://x.com").unwrap(), ["firefox", "--private-window", "https://x.com"]);
        assert_eq!(private_command("estranho.desktop", "[Desktop Entry]\nExec=estranho %u\n", "https://x.com"), None, "sem jeito conhecido: não abre fora do privado");
    }

    #[test]
    fn sem_extensao_nada_e_atendido() {
        #[cfg(not(ayla_extras))]
        assert!(!local("qualquer pedido"));
    }
}
