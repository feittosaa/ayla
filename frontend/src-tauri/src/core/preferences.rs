use super::policy::UsageMode;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Light,
    Moderate,
    Maximum,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub version: u32,
    pub onboarding_complete: bool,
    pub profile: Option<Profile>,
    pub resource_percent: Option<u8>,
    pub usage_mode: UsageMode,
    /// Plataforma de nuvem (id do catálogo; "custom" = endereço compatível próprio; vazio = nenhuma).
    pub cloud_provider: String,
    /// Endereço do provedor compatível próprio ("custom").
    pub cloud_endpoint: String,
    pub cloud_model: String,
    /// A pessoa já escolheu entre 100% local e também usar a nuvem.
    pub cloud_asked: bool,
    /// Plataforma e modelo para criar imagens (só quando a pessoa pede).
    pub image_provider: String,
    pub image_model: String,
    pub personality: String,
    pub history_messages: usize,
    pub history_chars: usize,
    pub context_tokens: u32,
    /// Contexto automático: 32K nos modelos do catálogo com placa de vídeo, `context_tokens` no resto.
    /// Ausente em arquivos antigos: automático se o contexto ainda é o padrão (8192).
    #[serde(default)]
    pub context_auto: Option<bool>,
    pub idle_seconds: u64,
    /// Memória longa automática; desligar pausa novas extrações sem apagar nada.
    pub memory_auto: bool,
    /// Microfone (transcrição local), ligado por padrão desde 20/11/2026 e preparado
    /// na primeira abertura. `None` vem de arquivos antigos e vale como ligado;
    /// só `Some(false)` (escolha da pessoa) desliga. A Ayla responde só em texto.
    pub voice: Option<bool>,
    /// Notificações do sistema; arquivos anteriores recebem o padrão (todas ligadas).
    pub notifications: Notifications,
    pub desktop: DesktopPreferences,
    /// Versões anteriores: uma pasta de notas escolhida. Agora vale como um cofre a mais.
    pub athena_folder: String,
    pub iris_folder: Option<PathBuf>,
    pub iris_folders: Vec<PathBuf>,
    /// Nomes escolhidos para as pastas conectadas na Iris (caminho → nome); só mudam o que aparece.
    pub iris_folder_names: std::collections::BTreeMap<String, String>,
    /// Pastas em que o Hand pode mudar arquivos (mover, renomear, criar, lixeira). `None`: as
    /// padrão (Downloads, Documentos, Imagens, Área de trabalho). A busca vê a pasta pessoal toda.
    pub hand_folders: Option<Vec<PathBuf>>,
    /// Cofres (pastas de notas, ex.: do Obsidian) abertos na Athena, além das notas da Athena.
    pub athena_vaults: Vec<String>,
    /// Pastas de livros e mangás conectadas à Biblioteca da Athena (lidas no lugar, sem cópia).
    pub library_folders: Vec<PathBuf>,
    /// Versionar as notas com Git (seguindo o obsidian-git do cofre), quando a pasta for um repositório.
    pub athena_git: bool,
    /// Modo de resposta escolhido na conversa ("local", "auto" ou "cloud"); vale para as
    /// próximas conversas até ser trocado. Vazio: segue o modo de uso.
    pub response_source: String,
    /// Fontes tiradas da barra de Bases ("imagens:pinterest", "academico:arxiv", "base:<id>"): somem da
    /// barra e não são consultadas, até voltarem pelo "+". Não é um bloqueio permanente.
    #[serde(default)]
    pub hidden_sources: Vec<String>,
    /// Domínios que o Odin consulta automaticamente nas pesquisas de texto.
    pub odin_sources: Vec<String>,
    /// Aparência da Ayla: modo, cores, quinas, transparência e ícones.
    pub appearance: Appearance,
    /// Calendário da Athena: onde a pessoa mora (feriados estaduais e municipais).
    pub calendar: CalendarPreferences,
}

/// Configurações › Athena › Calendários.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct CalendarPreferences {
    /// Mostrar feriados (nacionais, estaduais, municipais e pontos facultativos).
    pub feriados: bool,
    /// Sigla do estado ("SP"); vazio: só os nacionais.
    pub uf: String,
    /// Município (os feriados dele são pesquisados uma vez por ano).
    pub cidade: String,
}
impl Default for CalendarPreferences {
    fn default() -> Self { Self { feriados: true, uf: String::new(), cidade: String::new() } }
}

/// Personalização visual (Configurações › Aparência). Vale para a janela, a visão rápida
/// (quando não segue o tema do sistema) e os órgãos abertos dentro da Ayla.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    /// "escuro", "claro" ou "sistema" (segue o modo do sistema).
    pub mode: String,
    pub accent: String,
    /// Fundo no modo escuro e no claro (a Ayla deriva as superfícies e garante o contraste).
    pub dark_background: String,
    pub light_background: String,
    /// Escala das quinas, em %: 0 (retas) a 150 (arredondadas); 100 é o padrão.
    pub roundness: u8,
    /// Opacidade do fundo da janela, em %: 100 é opaco.
    pub opacity: u8,
    /// Variante do ícone de cada espaço (a Athena tem só as variantes 3 e 4; o Odin, 1 a 3).
    pub icon_ayla: u8,
    pub icon_athena: u8,
    pub icon_odin: u8,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: "escuro".into(), accent: "#ff9f43".into(),
            dark_background: "#111214".into(), light_background: "#f6f6f4".into(),
            roundness: 100, opacity: 100, icon_ayla: 1, icon_athena: 3, icon_odin: 1,
        }
    }
}
impl Appearance {
    pub fn valid(&self) -> bool {
        ["escuro", "claro", "sistema"].contains(&self.mode.as_str())
            && hex_color(&self.accent) && hex_color(&self.dark_background) && hex_color(&self.light_background)
            && self.roundness <= 150 && (40..=100).contains(&self.opacity)
            && (1..=3).contains(&self.icon_ayla) && (3..=4).contains(&self.icon_athena)
            && (1..=3).contains(&self.icon_odin)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopPreferences {
    pub autostart: bool,
    pub background: bool,
    pub system_theme: bool,
    pub panel_color: String,
    pub panel_accent: String,
    pub panel_font: String,
    pub panel_radius: u8,
}
impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            autostart: true, background: true, system_theme: true,
            panel_color: "#202124".into(), panel_accent: "#ff9f43".into(),
            panel_font: "system-ui".into(), panel_radius: 18,
        }
    }
}
pub fn hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Notifications {
    /// Resposta pronta enquanto a janela está fora de foco.
    pub reply: bool,
    /// Preparo de modelos concluído ou com erro.
    pub setup: bool,
    /// Lembretes na hora marcada (com o texto do lembrete, mesmo com a Ayla em foco).
    pub reminders: bool,
}
impl Default for Notifications {
    fn default() -> Self {
        Self { reply: true, setup: true, reminders: true }
    }
}

/// v2: contexto padrão 2048 → 8192 (modelos com raciocínio esgotavam o limite).
const VERSION: u32 = 2;
const V1_DEFAULT_CONTEXT: u32 = 2048;
const DEFAULT_CONTEXT: u32 = 8192;
/// Contexto automático com placa de vídeo: medido em 23/11/2026, custa 0,4–0,8 GB a mais que 8K nos modelos do catálogo.
pub const GPU_CONTEXT: u32 = 32768;

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: VERSION,
            onboarding_complete: false,
            profile: None,
            resource_percent: None,
            usage_mode: UsageMode::LocalOnly,
            cloud_provider: String::new(),
            cloud_endpoint: String::new(),
            cloud_model: String::new(),
            cloud_asked: false,
            image_provider: String::new(),
            image_model: String::new(),
            personality: String::new(),
            history_messages: 10,
            history_chars: 12000,
            context_tokens: 8192,
            context_auto: None,
            idle_seconds: 120,
            memory_auto: true,
            voice: Some(true),
            notifications: Notifications::default(),
            desktop: DesktopPreferences::default(),
            athena_folder: String::new(),
            iris_folder: None,
            iris_folders: Vec::new(),
            iris_folder_names: Default::default(),
            hand_folders: None,
            athena_vaults: Vec::new(),
            library_folders: Vec::new(),
            athena_git: true,
            response_source: String::new(),
            hidden_sources: Vec::new(),
            odin_sources: Vec::new(),
            appearance: Appearance::default(),
            calendar: CalendarPreferences::default(),
        }
    }
}
impl Preferences {
    pub fn initial() -> Self {
        Self::default()
    }
    pub fn source_shown(&self, id: &str) -> bool {
        !self.hidden_sources.iter().any(|h| h == id)
    }
    pub fn context_is_auto(&self) -> bool {
        self.context_auto.unwrap_or(self.context_tokens == DEFAULT_CONTEXT)
    }
    pub fn percent(&self) -> u8 {
        self.resource_percent.unwrap_or(match self.profile {
            Some(Profile::Light) => 25,
            Some(Profile::Maximum) => 75,
            Some(Profile::Moderate) => 50,
            None => Self::automatic_percent(super::hardware::detect().ram_total_bytes),
        })
    }
    /// Plataforma efetiva: a escolhida, ou o endereço próprio de versões anteriores.
    pub fn cloud_platform(&self) -> Option<&str> {
        if !self.cloud_provider.is_empty() {
            Some(self.cloud_provider.as_str())
        } else if !self.cloud_endpoint.is_empty() {
            Some("custom")
        } else {
            None
        }
    }
    pub fn voice_enabled(&self) -> bool {
        self.voice != Some(false)
    }
    pub fn system_prompt(&self) -> &str {
        if self.personality.trim().is_empty() {
            include_str!("persona.txt").trim()
        } else {
            self.personality.trim()
        }
    }
    pub fn automatic_percent(ram: u64) -> u8 {
        if ram < 12 << 30 {
            25
        } else if ram < 32 << 30 {
            50
        } else {
            75
        }
    }
    /// Campos que têm comando próprio (cofres da Athena e modo de resposta): uma tela que salva
    /// as preferências a partir de uma cópia antiga não pode desfazê-los.
    pub fn keep_managed(&mut self, saved: &Preferences) {
        self.iris_folder = saved.iris_folder.clone();
        self.iris_folders = saved.iris_folders.clone();
        self.iris_folder_names = saved.iris_folder_names.clone();
        self.athena_vaults = saved.athena_vaults.clone();
        self.library_folders = saved.library_folders.clone();
        self.athena_folder = saved.athena_folder.clone();
        self.response_source = saved.response_source.clone();
        // Salva à parte (save_appearance); um rascunho antigo da tela não a desfaz.
        self.appearance = saved.appearance.clone();
    }
    pub fn system_folders(&self) -> Vec<PathBuf> {
        let mut folders = self.iris_folders.clone();
        if let Some(old) = &self.iris_folder {
            if !folders.contains(old) { folders.insert(0, old.clone()); }
        }
        folders
    }

    /// Cofres da Athena, incluindo a pasta escolhida em versões anteriores.
    pub fn vaults(&self) -> Vec<String> {
        let mut out = self.athena_vaults.clone();
        if !self.athena_folder.is_empty() && !out.contains(&self.athena_folder) {
            out.insert(0, self.athena_folder.clone());
        }
        out
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.odin_sources.iter().any(|d| super::odin_catalogos::Catalogo::novo(d).is_err()) {
            return Err(io::Error::other("O Odin precisa de domínios públicos válidos"));
        }
        if !hex_color(&self.desktop.panel_color) || !hex_color(&self.desktop.panel_accent)
            || self.desktop.panel_radius > 48 || self.desktop.panel_font.chars().count() > 100
            || self.desktop.panel_font.chars().any(char::is_control)
            || self.personality.chars().count() > 4000
            || self.athena_folder.chars().count() > 4096
            || self.athena_folder.chars().any(char::is_control)
            || (!self.athena_folder.is_empty() && !std::path::Path::new(&self.athena_folder).is_absolute())
            || self.athena_vaults.len() > 50
            || self.library_folders.len() > 50
            || self.library_folders.iter().any(|p| !p.is_absolute())
            || self.athena_vaults.iter().any(|v| v.is_empty() || v.chars().count() > 4096 || v.chars().any(char::is_control) || !std::path::Path::new(v).is_absolute())
            || self.version != VERSION
            || self.percent() < 5
            || self.percent() > 90
            || self.history_messages < 2
            || self.history_messages > 200
            || self.history_chars < 1000
            || self.history_chars > 200000
            || self.context_tokens < 512
            || self.context_tokens > 32768
            || self.idle_seconds > 3600
            || !["", "local", "auto", "cloud"].contains(&self.response_source.as_str())
            || self.hidden_sources.len() > 200
            || self.hidden_sources.iter().any(|s| s.is_empty() || s.len() > 200 || s.chars().any(char::is_control))
            || !self.appearance.valid()
            || (!self.calendar.uf.is_empty() && super::feriados::nome_uf(&self.calendar.uf).is_none())
            || self.calendar.cidade.chars().count() > 80
            || self.calendar.cidade.chars().any(char::is_control)
        {
            return Err(io::Error::other("Configuração fora dos limites suportados"));
        }
        if !self.cloud_provider.is_empty() && self.cloud_provider != "custom" && super::cloud::provider(&self.cloud_provider).is_none() {
            return Err(io::Error::other("Plataforma de nuvem desconhecida"));
        }
        if !self.image_provider.is_empty() && super::cloud::provider(&self.image_provider).is_none_or(|p| p.images.is_none()) {
            return Err(io::Error::other("Esta plataforma não cria imagens"));
        }
        if self.cloud_model.chars().count() > 200 || self.image_model.chars().count() > 200 {
            return Err(io::Error::other("Nome de modelo longo demais"));
        }
        if !self.cloud_endpoint.is_empty() {
            let url = reqwest::Url::parse(&self.cloud_endpoint).map_err(io::Error::other)?;
            if url.scheme() != "https"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(io::Error::other(
                    "Provedor cloud deve usar uma URL HTTPS sem credenciais embutidas",
                ));
            }
        }
        Ok(())
    }
}

pub struct PreferenceStore {
    path: PathBuf,
    /// Última leitura válida e a versão do arquivo (data e tamanho) de onde veio: quase todo
    /// comando lê as preferências, e reler e validar o JSON a cada miniatura ou volta dos
    /// lembretes é trabalho repetido. Uma edição de fora muda a data e invalida.
    cache: std::sync::Mutex<Option<(FileVersion, Preferences)>>,
}

type FileVersion = (std::time::SystemTime, u64);

fn version_of(meta: &fs::Metadata) -> Option<FileVersion> {
    Some((meta.modified().ok()?, meta.len()))
}

impl PreferenceStore {
    pub fn new(directory: &Path) -> Self {
        Self {
            path: directory.join("preferences.json"),
            cache: std::sync::Mutex::new(None),
        }
    }
    pub fn load(&self) -> io::Result<Preferences> {
        let version = match fs::metadata(&self.path) {
            Ok(meta) => version_of(&meta),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Preferences::initial()),
            Err(error) => return Err(error),
        };
        if let (Some(version), Ok(cache)) = (version, self.cache.lock()) {
            if let Some((_, value)) = cache.as_ref().filter(|(cached, _)| *cached == version) {
                return Ok(value.clone());
            }
        }
        let value = self.read()?;
        if let (Some(version), Ok(mut cache)) = (version, self.cache.lock()) {
            *cache = Some((version, value.clone()));
        }
        Ok(value)
    }
    fn read(&self) -> io::Result<Preferences> {
        match fs::read(&self.path) {
            Ok(bytes) => {
                let mut value: Preferences =
                    serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if value.version == 1 {
                    // O padrão antigo não é distinguível de uma escolha igual; demais valores ficam.
                    if value.context_tokens == V1_DEFAULT_CONTEXT {
                        value.context_tokens = Preferences::default().context_tokens;
                    }
                    value.version = VERSION;
                }
                // Os ícones 1 e 2 da Athena saíram (22/11/2026): quem os usava passa ao 3, o padrão.
                if matches!(value.appearance.icon_athena, 1 | 2) {
                    value.appearance.icon_athena = 3;
                }
                value.validate()?;
                Ok(value)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Preferences::initial()),
            Err(error) => Err(error),
        }
    }
    pub fn save(&self, value: &Preferences) -> io::Result<()> {
        value.validate()?;
        fs::create_dir_all(self.path.parent().unwrap())?;
        let temporary = self.path.with_extension("json.tmp");
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(value).map_err(io::Error::other)?)?;
        file.sync_all()?;
        fs::rename(temporary, &self.path)?;
        // A próxima leitura relê do disco (a data mudou), já com o que foi salvo.
        if let Ok(mut cache) = self.cache.lock() { *cache = None; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_load_follows_saves_and_outside_edits() {
        let dir = std::env::temp_dir().join(format!("ayla-prefs-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = PreferenceStore::new(&dir);
        assert_eq!(store.load().unwrap().personality, Preferences::initial().personality, "sem arquivo");
        let mut prefs = store.load().unwrap();
        prefs.personality = "primeira".into();
        store.save(&prefs).unwrap();
        assert_eq!(store.load().unwrap().personality, "primeira");
        assert_eq!(store.load().unwrap().personality, "primeira", "do cache");
        // Edição de fora (outro processo da Ayla, o usuário): a data muda e a leitura acompanha.
        std::thread::sleep(std::time::Duration::from_millis(5));
        prefs.personality = "de fora, mais longa".into();
        fs::write(dir.join("preferences.json"), serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(store.load().unwrap().personality, "de fora, mais longa");
        fs::write(dir.join("preferences.json"), b"{quebrado").unwrap();
        assert!(store.load().is_err(), "arquivo inválido não volta do cache");
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn response_source_is_kept_and_validated() {
        let mut prefs = Preferences::default();
        for source in ["", "local", "auto", "cloud"] {
            prefs.response_source = source.into();
            assert!(prefs.validate().is_ok(), "{source}");
        }
        prefs.response_source = "nuvem".into();
        assert!(prefs.validate().is_err());
        let old: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(old.response_source, "");
    }

    #[test]
    fn saving_an_old_copy_keeps_vaults_and_response_source() {
        let saved = Preferences { athena_vaults: vec!["/home/teste/cofre".into()], response_source: "auto".into(), ..Preferences::default() };
        let mut stale = Preferences { memory_auto: !Preferences::default().memory_auto, ..Preferences::default() };
        stale.keep_managed(&saved);
        assert_eq!(stale.athena_vaults, saved.athena_vaults);
        assert_eq!(stale.response_source, "auto");
        assert_ne!(stale.memory_auto, saved.memory_auto);
    }

    #[test]
    fn desktop_defaults_and_opt_out_survive_reopening() {
        let root = std::env::temp_dir().join(format!("ayla-desktop-prefs-{}", super::super::store::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("preferences.json"), r#"{"version":2}"#).unwrap();
        let store = PreferenceStore::new(&root);
        let mut prefs = store.load().unwrap();
        assert!(prefs.desktop.autostart && prefs.desktop.background && prefs.desktop.system_theme);
        prefs.desktop.autostart = false;
        prefs.desktop.background = false;
        prefs.desktop.system_theme = false;
        prefs.desktop.panel_radius = 0;
        store.save(&prefs).unwrap();
        assert_eq!(store.load().unwrap().desktop, prefs.desktop);
        prefs.desktop.panel_color = "invalid".into();
        assert!(store.save(&prefs).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn appearance_defaults_saves_and_rejects_out_of_range() {
        let root = std::env::temp_dir().join(format!("ayla-appearance-{}", super::super::store::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("preferences.json"), r#"{"version":2}"#).unwrap();
        let store = PreferenceStore::new(&root);
        let mut prefs = store.load().unwrap();
        assert_eq!(prefs.appearance, Appearance::default(), "arquivos antigos recebem o padrão");
        prefs.appearance = Appearance { mode: "claro".into(), accent: "#3a7bd5".into(), light_background: "#ffffff".into(),
            roundness: 0, opacity: 70, icon_ayla: 3, icon_athena: 4, icon_odin: 3, ..Appearance::default() };
        store.save(&prefs).unwrap();
        assert_eq!(store.load().unwrap().appearance, prefs.appearance);
        for broken in [
            Appearance { mode: "neon".into(), ..Appearance::default() },
            Appearance { accent: "laranja".into(), ..Appearance::default() },
            Appearance { roundness: 151, ..Appearance::default() },
            Appearance { opacity: 39, ..Appearance::default() },
            Appearance { icon_ayla: 4, ..Appearance::default() },
            Appearance { icon_athena: 0, ..Appearance::default() },
            Appearance { icon_athena: 2, ..Appearance::default() },
            Appearance { icon_odin: 0, ..Appearance::default() },
            Appearance { icon_odin: 4, ..Appearance::default() },
        ] {
            prefs.appearance = broken;
            assert!(store.save(&prefs).is_err());
        }
        let saved = fs::read_to_string(root.join("preferences.json")).unwrap();
        fs::write(root.join("preferences.json"), saved.replace("\"icon_athena\": 4", "\"icon_athena\": 1").replace("\"icon_athena\":4", "\"icon_athena\":1")).unwrap();
        assert_eq!(store.load().unwrap().appearance.icon_athena, 3, "ícones removidos voltam ao padrão");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn automatic_profile_adapts_to_hardware_without_overriding_manual_choices() {
        assert_eq!(Preferences::automatic_percent(8 << 30), 25);
        assert_eq!(Preferences::automatic_percent(16 << 30), 50);
        assert_eq!(Preferences::automatic_percent(32 << 30), 75);
        let mut prefs = Preferences { profile: Some(Profile::Light), ..Preferences::default() };
        assert_eq!(prefs.percent(), 25);
        prefs.resource_percent = Some(40);
        assert_eq!(prefs.percent(), 40);
    }
    #[test]
    fn personality_defaults_migrates_and_restores_without_affecting_privacy() {
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.system_prompt(), include_str!("persona.txt").trim());
        prefs.personality = "Responda de forma breve e acolhedora.".into();
        let restored: Preferences =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert_eq!(restored.system_prompt(), prefs.personality);
        assert!(matches!(restored.usage_mode, UsageMode::LocalOnly));
        prefs.personality = " ".into();
        assert_eq!(prefs.system_prompt(), include_str!("persona.txt").trim());
        prefs.personality = "x".repeat(4001);
        assert!(prefs.validate().is_err());
    }
    #[test]
    fn first_run_does_not_require_or_write_configuration() {
        let dir = std::env::temp_dir().join(format!("ayla-preferences-{}", std::process::id()));
        let store = PreferenceStore::new(&dir);
        assert_eq!(store.load().unwrap(), Preferences::initial());
        assert!(!dir.exists());
    }
    #[test]
    fn configuration_round_trip_preserves_custom_limits_and_rejects_invalid_values() {
        let dir = std::env::temp_dir().join(format!(
            "ayla-preferences-roundtrip-{}",
            super::super::store::id()
        ));
        let store = PreferenceStore::new(&dir);
        let mut value = Preferences::initial();
        value.profile = Some(Profile::Light);
        value.resource_percent = Some(30);
        store.save(&value).unwrap();
        assert_eq!(store.load().unwrap(), value);
        value.resource_percent = Some(100);
        assert!(store.save(&value).is_err());
        assert_eq!(store.load().unwrap().resource_percent, Some(30));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn version_one_migrates_default_context_and_preserves_custom_values() {
        let dir = std::env::temp_dir().join(format!(
            "ayla-preferences-v1-{}",
            super::super::store::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = PreferenceStore::new(&dir);
        fs::write(
            &store.path,
            r#"{"version":1,"context_tokens":2048,"personality":"breve"}"#,
        )
        .unwrap();
        let migrated = store.load().unwrap();
        assert_eq!((migrated.version, migrated.context_tokens), (2, 8192));
        assert_eq!(migrated.personality, "breve");
        assert_eq!(migrated.notifications, Notifications { reply: true, setup: true, reminders: true });
        fs::write(&store.path, r#"{"version":1,"context_tokens":4096}"#).unwrap();
        assert_eq!(store.load().unwrap().context_tokens, 4096);
        // Carregar não reescreve o arquivo; a migração persiste no próximo salvamento.
        assert!(fs::read_to_string(&store.path).unwrap().contains("4096"));
        fs::write(&store.path, r#"{"version":3}"#).unwrap();
        assert!(store.load().is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn context_is_automatic_unless_someone_chose_a_value() {
        let mut prefs = Preferences::default();
        assert!(prefs.context_is_auto());
        prefs.context_tokens = 4096;
        assert!(!prefs.context_is_auto(), "valor personalizado em arquivo antigo continua valendo");
        let old: Preferences = serde_json::from_str(r#"{"version":2,"context_tokens":8192}"#).unwrap();
        assert!(old.context_is_auto());
        let chosen: Preferences = serde_json::from_str(r#"{"version":2,"context_tokens":8192,"context_auto":false}"#).unwrap();
        assert!(!chosen.context_is_auto(), "8K escolhido à mão");
    }
    #[test]
    fn microphone_is_on_by_default_and_only_an_explicit_choice_turns_it_off() {
        assert!(Preferences::default().voice_enabled());
        let legacy: Preferences = serde_json::from_str(r#"{"version":2,"voice":null}"#).unwrap();
        assert!(legacy.voice_enabled(), "arquivos de antes da decisão ficam com o microfone ligado");
        let declined: Preferences = serde_json::from_str(r#"{"version":2,"voice":false}"#).unwrap();
        assert!(!declined.voice_enabled(), "quem desligou continua com ele desligado");
    }
    #[test]
    fn cloud_platform_is_validated_and_old_endpoints_still_work() {
        let mut prefs = Preferences::default();
        assert_eq!((prefs.cloud_platform(), prefs.cloud_asked), (None, false));
        prefs.cloud_endpoint = "https://exemplo.com/v1".into();
        assert_eq!(prefs.cloud_platform(), Some("custom"));
        prefs.cloud_provider = "anthropic".into();
        assert!(prefs.validate().is_ok());
        assert_eq!(prefs.cloud_platform(), Some("anthropic"));
        prefs.cloud_provider = "inventada".into();
        assert!(prefs.validate().is_err());
    }
    #[test]
    fn notifications_default_on_and_keep_individual_choices() {
        let dir = std::env::temp_dir().join(format!(
            "ayla-preferences-notify-{}",
            super::super::store::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = PreferenceStore::new(&dir);
        // Arquivo salvo antes das notificações existirem.
        fs::write(&store.path, r#"{"version":2,"voice":true}"#).unwrap();
        let mut prefs = store.load().unwrap();
        assert_eq!(prefs.notifications, Notifications::default());
        assert!(prefs.notifications.reply && prefs.notifications.setup);
        prefs.notifications.reply = false;
        store.save(&prefs).unwrap();
        let saved = store.load().unwrap().notifications;
        assert_eq!((saved.reply, saved.setup), (false, true));
        fs::write(&store.path, r#"{"version":2,"notifications":{"reply":true,"desconhecida":true}}"#).unwrap();
        assert!(store.load().is_err(), "campos desconhecidos continuam recusados");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn corrupted_configuration_is_not_silently_overwritten() {
        let dir =
            std::env::temp_dir().join(format!("ayla-preferences-corrupt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let store = PreferenceStore::new(&dir);
        fs::write(&store.path, "invalid").unwrap();
        assert!(store.load().is_err());
        assert_eq!(fs::read_to_string(&store.path).unwrap(), "invalid");
        fs::remove_dir_all(dir).unwrap();
    }
}
