//! Comandos do Hand (página do órgão e conversa): os serviços de `core::hand` com as pastas
//! liberadas, o histórico e os dados da Ayla fora da busca.
use super::*;
use crate::core::hand_abas;
use crate::core::hand::{self, Busca, Captura, Lote, Passo, Tipo};

fn allowed(state: &Core) -> Result<Vec<PathBuf>, String> {
    Ok(state.prefs()?.hand_folders.unwrap_or_else(hand::default_folders))
}

fn history_path(state: &Core) -> PathBuf {
    state.root.join("hand").join("historico.json")
}

fn tool(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

/// Pastas liberadas, onde as capturas ficam e as ferramentas do sistema que o Hand usa.
#[tauri::command]
pub fn hand_estado(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let folders = prefs.hand_folders.clone().unwrap_or_else(hand::default_folders);
    let tools: serde_json::Map<String, Value> = ["grim", "slurp", "hyprctl", "plocate", "gio", "gtk-launch", "xdg-open", "wtype", "ydotool"]
        .iter().map(|t| (t.to_string(), json!(tool(t)))).collect();
    Ok(json!({"pastas": folders, "padrao": prefs.hand_folders.is_none(), "capturas": hand::screenshots_dir(), "home": hand::home(), "ferramentas": tools}))
}

/// Troca as pastas liberadas (`None` volta às padrão). Só pastas existentes da pasta pessoal,
/// fora de ocultas e dos dados da Ayla.
#[tauri::command]
pub fn hand_pastas(state: tauri::State<'_, Core>, pastas: Option<Vec<String>>) -> Result<(), String> {
    let home = hand::home();
    let folders = match pastas {
        None => None,
        Some(list) => {
            let mut out: Vec<PathBuf> = Vec::new();
            for folder in list {
                let path = PathBuf::from(&folder);
                if !path.is_dir() { return Err(format!("{folder} não é uma pasta")); }
                if path == home || !hand::inside(&path, std::slice::from_ref(&home)) { return Err(format!("{folder}: escolha uma pasta dentro da pasta pessoal (não ela inteira nem uma oculta)")); }
                if path.starts_with(&state.root) || state.root.starts_with(&path) { return Err("Os dados da Ayla ficam fora do Hand".into()); }
                if !out.contains(&path) { out.push(path); }
            }
            Some(out)
        }
    };
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    prefs.hand_folders = folders;
    store.save(&prefs).map_err(|_| "Não foi possível salvar as pastas".into())
}

/// Captura de tela (inteira, região ou janela), salva em Imagens/Capturas de tela.
/// `None` quando a pessoa cancela a escolha.
#[tauri::command]
pub async fn hand_capturar(tipo: Captura, espera: Option<u64>) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || hand::capture(tipo, &hand::screenshots_dir(), espera.unwrap_or(0)))
        .await.map_err(|_| "A captura parou".to_string())?
        .map(|path| path.map(|p| p.to_string_lossy().into_owned()))
}

/// Busca pelo nome na pasta pessoal ou em todo o computador (`tudo`), com ou sem ocultos, por
/// tipos e data. Os dados da Ayla nunca entram.
#[tauri::command]
pub async fn hand_buscar(state: tauri::State<'_, Core>, busca: String, tipos: Option<Vec<Tipo>>, dias: Option<u32>, ocultos: Option<bool>, tudo: Option<bool>) -> Result<Vec<hand::Achado>, String> {
    let exclude = vec![state.root.clone()];
    tauri::async_runtime::spawn_blocking(move || {
        let fresh = hand::default_folders();
        let tipos = tipos.unwrap_or_default();
        let root = if tudo.unwrap_or(false) { PathBuf::from("/") } else { hand::home() };
        hand::search(&Busca { query: &busca, tipos: &tipos, ocultos: ocultos.unwrap_or(false), dias, limit: 150 }, &root, &exclude, &fresh)
    }).await.map_err(|_| "A busca parou".into())
}

/// Plano para arrumar uma pasta liberada: por tipo ou por data. Nada muda até Aplicar.
#[tauri::command]
pub fn hand_planejar(state: tauri::State<'_, Core>, pasta: String, modo: String) -> Result<Vec<Passo>, String> {
    let folder = PathBuf::from(&pasta);
    let folders = allowed(&state)?;
    if !folder.is_dir() || !(folders.contains(&folder) || hand::inside(&folder, &folders)) { return Err("Essa pasta não está liberada para o Hand".into()); }
    let plan = match modo.as_str() { "data" => hand::plan_by_date(&folder), _ => hand::plan_by_type(&folder) };
    if plan.is_empty() { return Err("Nada para arrumar: não há arquivos soltos com tipo conhecido".into()); }
    Ok(plan)
}

/// Arquivos guardados na Iris (`files/<id>/<nome>` nos dados da Ayla) para os passos do Hand.
struct IrisDaAyla<'a>(&'a Core);

impl hand::IrisOrigem for IrisDaAyla<'_> {
    fn tirar(&self, id: &str) -> Result<(PathBuf, hand::IrisRegistro), String> {
        let file = self.0.store.lock().map_err(|_| "Dados ocupados")?.file(id).map_err(|_| "Falha ao ler a Iris")?.ok_or("Não está mais na Iris")?;
        if !matches!(file.kind, Kind::Image | Kind::Gif | Kind::Video | Kind::Pdf) { return Err("Só imagens, vídeos e PDFs da Iris".into()); }
        let dir = self.0.root.join("files").join(&file.id);
        let path = dir.join(&file.name);
        if file.path != format!("files/{}/{}", file.id, file.name) || !path.is_file() { return Err("O arquivo não está mais na Iris".into()); }
        let creditos = fs::read_to_string(dir.join("creditos.json")).ok();
        Ok((path, hand::IrisRegistro { id: file.id, name: file.name, kind: file.kind.as_str().to_string(), bytes: file.bytes, created_at: file.created_at,
            conversation_id: file.conversation_id, project_id: file.project_id, message_id: file.message_id, creditos }))
    }

    fn esquecer(&self, registro: &hand::IrisRegistro, para: &std::path::Path) -> Result<(), String> {
        // O registro fica, apontando para o novo lugar: o anexo da conversa continua abrindo e a
        // Iris passa a mostrar só o arquivo do sistema (sem cópia nos dados da Ayla).
        if !para.is_absolute() { return Err("Destino inválido".into()); }
        self.0.store.lock().map_err(|_| "Dados ocupados")?.set_file_path(&registro.id, &para.to_string_lossy()).map_err(|_| "Não foi possível atualizar a Iris")?;
        let dir = self.0.root.join("files").join(&registro.id);
        let _ = fs::remove_file(dir.join("creditos.json"));
        let _ = fs::remove_dir(&dir);
        Ok(())
    }

    fn devolver(&self, de: &std::path::Path, registro: &hand::IrisRegistro) -> Result<(), String> {
        let kind = Kind::parse(&registro.kind).ok_or("Tipo inválido")?;
        let name = files::safe_name(&registro.name);
        if registro.id.is_empty() || registro.id.contains(['/', '.']) || name != registro.name { return Err("Registro inválido".into()); }
        let dir = self.0.root.join("files").join(&registro.id);
        let dest = dir.join(&name);
        if dest.exists() { return Err("Já existe na Iris".into()); }
        // Registro que só mudou de lugar (ao mover): o arquivo volta e o registro aponta para cá de novo.
        let still = self.0.store.lock().map_err(|_| "Dados ocupados")?.file(&registro.id).ok().flatten();
        if let Some(file) = still {
            fs::create_dir_all(&dir).map_err(|_| "Não foi possível devolver à Iris")?;
            hand::move_path(de, &dest).map_err(|e| e.to_string())?;
            let relative = format!("files/{}/{name}", registro.id);
            if self.0.store.lock().map_err(|_| "Dados ocupados".to_string()).and_then(|db| db.set_file_path(&file.id, &relative).map_err(|_| "Não foi possível atualizar a Iris".to_string())).is_err() {
                let _ = hand::move_path(&dest, de);
                return Err("Não foi possível devolver à Iris".into());
            }
            if let Some(creditos) = &registro.creditos { let _ = fs::write(dir.join("creditos.json"), creditos); }
            return Ok(());
        }
        fs::create_dir_all(&dir).map_err(|_| "Não foi possível devolver à Iris")?;
        hand::move_path(de, &dest).map_err(|e| e.to_string())?;
        let back = || { let _ = hand::move_path(&dest, de); let _ = fs::remove_dir_all(&dir); };
        let sha = match models::hash(&dest) { Ok(sha) => sha, Err(_) => { back(); return Err("Não foi possível ler o arquivo".into()); } };
        let info = FileInfo { id: registro.id.clone(), name: name.clone(), kind, bytes: registro.bytes, created_at: registro.created_at, conversation_id: registro.conversation_id.clone(),
            project_id: registro.project_id.clone(), message_id: registro.message_id, path: format!("files/{}/{name}", registro.id), extracted: None };
        let inserted = self.0.store.lock().map_err(|_| "Dados ocupados".to_string()).and_then(|db| db.insert_file(&info, &sha, true).map_err(|_| "Não foi possível registrar na Iris".to_string()));
        if let Err(error) = inserted { back(); return Err(error); }
        if let Some(creditos) = &registro.creditos { let _ = fs::write(dir.join("creditos.json"), creditos); }
        Ok(())
    }
}

static HAND_GATE: Mutex<()> = Mutex::new(());

/// Executa um plano mostrado à pessoa (só depois do clique em Aplicar) e guarda no histórico.
#[tauri::command]
pub async fn hand_aplicar(app: tauri::AppHandle, state: tauri::State<'_, Core>, plano: Vec<Passo>, titulo: String, origem: Option<String>) -> Result<hand::Resultado, String> {
    use tauri::Manager;
    let folders = allowed(&state)?;
    let history = history_path(&state);
    // O registro para desfazer é sempre o da Ayla, nunca o que veio da página.
    let plano: Vec<Passo> = plano.into_iter().map(|p| match p { Passo::Iris { arquivo, nome, para, .. } => Passo::Iris { arquivo, nome, para, registro: None }, p => p }).collect();
    tauri::async_runtime::spawn_blocking(move || aplicar(&app.state::<Core>(), &plano, &folders, &titulo, origem, &history))
        .await.map_err(|_| "O Hand parou".to_string())?
}

/// Aplica um plano conferido e guarda no histórico (para o Desfazer). Pelo clique em Aplicar ou
/// direto, quando o pedido é simples (ver `hand::plano_direto`).
fn aplicar(core: &Core, plano: &[Passo], folders: &[PathBuf], titulo: &str, origem: Option<String>, history: &std::path::Path) -> Result<hand::Resultado, String> {
    let _gate = HAND_GATE.lock().map_err(|_| "O Hand está ocupado")?;
    let mut result = hand::apply(plano, folders, titulo, Some(&IrisDaAyla(core)))?;
    result.lote.origem = origem;
    if !result.lote.feitos.is_empty() {
        let mut lotes = hand::history_load(history);
        lotes.push(result.lote.clone());
        hand::history_save(history, &lotes)?;
    }
    Ok(result)
}

/// Plano simples aplicado sem pedir: o cartão volta como feito (com Desfazer) e a resposta diz o que mudou.
fn aplicar_direto(state: &Core, home: &std::path::Path, plano: Vec<Passo>, titulo: &str, folders: &[PathBuf]) -> Result<(Value, String), String> {
    let id = random_id();
    let result = aplicar(state, &plano, folders, titulo, Some(id.clone()), &history_path(state))?;
    let feitos = result.lote.feitos.iter().filter(|p| !matches!(p, Passo::Pasta { .. })).count();
    let pastas = result.lote.feitos.len() - feitos;
    let mut partes = Vec::new();
    if feitos > 0 { partes.push(format!("{feitos} {}", if feitos == 1 { "item movido" } else { "itens movidos" })); }
    if pastas > 0 { partes.push(format!("{pastas} {}", if pastas == 1 { "pasta criada" } else { "pastas criadas" })); }
    let falhas = if result.falhas.is_empty() { String::new() } else { format!(" {} não {} certo (veja no cartão).", result.falhas.len(), if result.falhas.len() == 1 { "deu" } else { "deram" }) };
    let reply = if partes.is_empty() { format!("Nada mudou.{falhas}") } else { format!("Feito: {}.{falhas} Dá para desfazer no cartão ou no Hand › Histórico.", partes.join(" e ")) };
    Ok((json!({"home": home, "tipo":"plano","id": id, "titulo": titulo, "passos": plano, "aplicado": true}), reply))
}

/// Comando: simples (ler, abrir, copiar sem sobrescrever, mover ou criar pasta nas liberadas)
/// roda direto; o resto vira cartão com Rodar.
async fn comando(state: &Core, home: &std::path::Path, comando: &str, intro: &str) -> Result<(Value, String), String> {
    let folders = allowed(state)?;
    // Arquivo guardado na Iris: vai pelo passo da Iris (o registro acompanha; dá para desfazer).
    if let Some((ids, pasta)) = hand::mv_da_iris(comando, home, &state.root) {
        let arquivos = {
            let db = state.store.lock().map_err(|_| "Dados ocupados")?;
            ids.iter().map(|id| db.file(id).ok().flatten().filter(|f| f.path == format!("files/{}/{}", f.id, f.name)).map(|f| (f.id, f.name))).collect::<Option<Vec<_>>>()
        };
        if let Some(arquivos) = arquivos {
            let plano = hand::plan_from_iris(&arquivos, &pasta);
            if hand::plano_direto(&plano, &folders) {
                let titulo = format!("Iris → {}", pasta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                return aplicar_direto(state, home, plano, &titulo, &folders);
            }
        }
    }
    match hand::comando_direto(comando, &folders, home, &state.root) {
        Some(hand::Direto::Plano(plano)) => {
            let titulo = if plano.iter().all(|p| matches!(p, Passo::Pasta { .. })) { "Criar pasta" } else { "Mover" };
            aplicar_direto(state, home, plano, titulo, &folders)
        }
        Some(hand::Direto::Rodar) => {
            let saida = hand::run(comando, home, std::time::Duration::from_secs(60)).await?;
            let ok = saida.code == Some(0) && !saida.tempo_esgotado;
            let card = json!({"home": home, "tipo":"comando","id": random_id(), "comando": comando, "saida": {"code": saida.code, "stdout": saida.stdout.chars().take(4000).collect::<String>(), "stderr": saida.stderr.chars().take(2000).collect::<String>(), "cortado": saida.cortado, "tempo_esgotado": saida.tempo_esgotado}});
            Ok((card, if ok { "Feito (um comando simples, rodado direto). A saída está abaixo.".to_string() } else { "Rodei o comando, mas ele não terminou bem. Veja a saída abaixo.".to_string() }))
        }
        None => Ok((json!({"home": home, "tipo":"comando","id": random_id(), "comando": comando}), intro.to_string())),
    }
}

#[tauri::command]
pub fn hand_historico(state: tauri::State<'_, Core>) -> Vec<Lote> {
    let mut lotes = hand::history_load(&history_path(&state));
    lotes.reverse();
    lotes
}

/// Desfaz um lote do histórico (uma vez).
#[tauri::command]
pub async fn hand_desfazer(app: tauri::AppHandle, state: tauri::State<'_, Core>, id: String) -> Result<Value, String> {
    use tauri::Manager;
    let history = history_path(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let _gate = HAND_GATE.lock().map_err(|_| "O Hand está ocupado")?;
        let core = app.state::<Core>();
        let mut lotes = hand::history_load(&history);
        let lote = lotes.iter_mut().find(|l| l.id == id).ok_or("Esse lote não está mais no histórico")?;
        if lote.desfeito { return Err("Esse lote já foi desfeito".into()); }
        let (voltaram, problemas) = hand::undo(lote, Some(&IrisDaAyla(&core)));
        lote.desfeito = true;
        hand::history_save(&history, &lotes)?;
        Ok(json!({"voltaram": voltaram, "problemas": problemas}))
    }).await.map_err(|_| "O Hand parou".to_string())?
}

#[tauri::command]
pub async fn hand_programas() -> Result<Vec<hand::Programa>, String> {
    tauri::async_runtime::spawn_blocking(hand::programs).await.map_err(|_| "Falha ao listar os programas".into())
}

#[tauri::command]
pub fn hand_abrir_programa(id: String) -> Result<(), String> {
    hand::launch(&id)
}

/// Abre um arquivo ou pasta achado pela busca (ou mostra o arquivo na pasta dele).
#[tauri::command]
pub fn hand_abrir(state: tauri::State<'_, Core>, caminho: String, mostrar: Option<bool>) -> Result<(), String> {
    let path = PathBuf::from(&caminho);
    // Qualquer arquivo que a busca mostra (inclusive ocultos e fora da pasta pessoal), menos os
    // dados da Ayla e as pastas virtuais do sistema.
    let ok = path.is_absolute() && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
        && !path.starts_with(&state.root) && !hand::VIRTUAIS.iter().any(|v| path.starts_with(v));
    if !ok { return Err("Esse caminho não pode ser aberto pelo Hand".into()); }
    hand::open_path(&path, mostrar.unwrap_or(false))
}

/// Roda um comando no shell, na pasta pessoal (até 60 s). A interface mostra o comando e só
/// chama depois da confirmação da pessoa.
#[tauri::command]
pub async fn hand_comando(comando: String) -> Result<hand::Saida, String> {
    hand::run(&comando, &hand::home(), std::time::Duration::from_secs(60)).await
}

/// Imagem que os cartões podem mostrar e usar: na pasta pessoal ou numa pasta liberada, sem `..`.
fn visivel(state: &Core, imagem: &std::path::Path) -> bool {
    imagem.is_absolute() && !imagem.components().any(|c| c == std::path::Component::ParentDir) && matches!(hand::tipo_de(imagem), Some(Tipo::Imagem | Tipo::Video))
        && (imagem.starts_with(hand::home()) || allowed(state).is_ok_and(|pastas| pastas.iter().any(|p| imagem.starts_with(p))))
}

/// Põe a imagem como papel de parede (cartão da conversa: "Definir" e "Voltar ao anterior").
#[tauri::command]
pub async fn hand_papel_de_parede(state: tauri::State<'_, Core>, caminho: String) -> Result<Value, String> {
    let imagem = PathBuf::from(&caminho);
    if !visivel(&state, &imagem) { return Err("Só imagens da sua pasta pessoal ou das pastas liberadas".into()); }
    tauri::async_runtime::spawn_blocking(move || {
        let fundo = hand::fundo_do_sistema().ok_or("Não sei trocar o papel de parede neste sistema")?;
        let anterior = hand::fundo_atual(&fundo);
        hand::definir_fundo(&fundo, &imagem)?;
        Ok(json!({"anterior": anterior, "programa": fundo.nome()}))
    }).await.map_err(|_| "O Hand parou")?
}

/// Miniatura de uma imagem da pasta pessoal (para os cartões do Hand), em JPEG.
#[tauri::command]
pub async fn hand_miniatura(state: tauri::State<'_, Core>, caminho: String) -> Result<tauri::ipc::Response, String> {
    let imagem = PathBuf::from(&caminho);
    if !visivel(&state, &imagem) { return Err("Só imagens da sua pasta pessoal ou das pastas liberadas".into()); }
    let cache = super::thumbnails(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let thumb = crate::core::media::thumbnail(&cache, &imagem, false).ok_or("Sem miniatura")?;
        fs::read(thumb).map(tauri::ipc::Response::new).map_err(|_| "Sem miniatura".to_string())
    }).await.map_err(|_| "O Hand parou")?
}

fn random_id() -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// O que as respostas anteriores do Hand nesta conversa deixaram: os arquivos movidos, achados
/// ou capturados (para "um deles", "esses") e a pergunta que ficou esperando resposta.
#[derive(Default, Debug)]
pub(super) struct Contexto {
    pub arquivos: Vec<PathBuf>,
    pub pergunta: Option<String>,
    /// O que o plano perguntou à pessoa (sem ele, a pergunta era "pela Ayla ou pelo navegador?").
    pub precisa: Option<String>,
    /// Tipo do último cartão ("papel_de_parede", "plano"…).
    pub tipo: String,
    /// Cartão das abas: o id (guarda o que foi baixado) e, se foi para a Iris, os nomes dos vídeos.
    pub abas: Option<String>,
    pub iris_nomes: Vec<String>,
    /// Do que a conversa tratava (o cartão das abas: os wallpapers do Zen), para "os arquivos".
    pub assunto: String,
    /// As abas do cartão (para achar o que a pessoa baixou delas pelo navegador).
    pub abas_lista: Vec<hand_abas::Aba>,
}

impl Contexto {
    /// Depois do download das abas: o que foi baixado, para "move esses…". Na pasta, os caminhos;
    /// na Iris, os nomes dos vídeos.
    fn com_abas(mut self, state: &Core) -> Self {
        let Some(id) = self.abas.clone().filter(|i| i.chars().all(|c| c.is_ascii_alphanumeric())) else { return self };
        let feito = std::fs::read_to_string(state.root.join("hand").join("abas").join(format!("{id}.json"))).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .filter(|f| f["nomes"].as_array().is_some_and(|n| !n.is_empty()));
        // Nada baixado pela Ayla: a pessoa baixou pelo navegador. São os baixados recentes que
        // vêm das mesmas páginas (pelo site ou pelo nome do wallpaper).
        let Some(feito) = feito else {
            let recentes = hand::recentes_na_pasta(&pasta_de_downloads(), std::time::Duration::from_secs(48 * 3600), 200);
            self.arquivos = hand_abas::baixados_das_abas(&self.abas_lista, &recentes);
            return self;
        };
        let nomes: Vec<String> = feito["nomes"].as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_string)).collect();
        match feito["pasta"].as_str() {
            Some(pasta) => self.arquivos = nomes.iter().map(|n| PathBuf::from(pasta).join(n)).filter(|p| p.exists()).collect(),
            None => self.iris_nomes = nomes,
        }
        self
    }

    /// `anteriores`: extras das respostas, da mais recente para a mais antiga. Vale o último
    /// cartão do Hand.
    pub fn de(anteriores: &[Value]) -> Self {
        let Some(card) = anteriores.iter().map(|e| &e["hand"]).find(|c| c.is_object()) else { return Self::default() };
        let caminho = |v: &Value| v.as_str().map(PathBuf::from);
        let mut arquivos: Vec<PathBuf> = match card["tipo"].as_str() {
            Some("plano") => serde_json::from_value::<Vec<Passo>>(card["passos"].clone()).unwrap_or_default().into_iter().filter_map(|p| match p {
                // Aplicado: está no destino; senão, ainda na origem.
                Passo::Mover { de, para } => Some(if std::path::Path::new(&para).exists() { PathBuf::from(para) } else { PathBuf::from(de) }),
                Passo::Iris { para, .. } => Some(PathBuf::from(para)),
                _ => None,
            }).collect(),
            Some("busca") => card["achados"].as_array().into_iter().flatten().filter_map(|a| caminho(&a["path"])).collect(),
            Some("captura") => caminho(&card["caminho"]).into_iter().collect(),
            Some("papel_de_parede") => card["opcoes"].as_array().into_iter().flatten().filter_map(caminho).collect(),
            // A pergunta do plano guarda o que já se sabia (a resposta continua com isso).
            Some("pergunta") => card["arquivos"].as_array().into_iter().flatten().filter_map(caminho).collect(),
            _ => Vec::new(),
        };
        arquivos.retain(|p| p.exists());
        arquivos.truncate(30);
        let pergunta = (card["tipo"] == "pergunta").then(|| card["objetivo"].as_str().map(str::to_string)).flatten();
        let precisa = (card["tipo"] == "pergunta").then(|| card["precisa"].as_str().map(str::to_string)).flatten();
        let abas = (card["tipo"] == "abas").then(|| card["id"].as_str().map(str::to_string)).flatten();
        let assunto = if card["tipo"] == "pergunta" { card["assunto"].as_str().unwrap_or_default().to_string() } else if card["tipo"] == "abas" {
            let titulos: Vec<&str> = card["abas"].as_array().into_iter().flatten().filter_map(|a| a["titulo"].as_str()).take(15).collect();
            format!("a conversa era sobre baixar pelo navegador os vídeos das abas de {} abertas no Zen ({}), que vão para \"{}\"",
                card["site"].as_str().unwrap_or("wallpaper"), titulos.join("; "), card["pasta"].as_str().unwrap_or("a Iris"))
        } else { String::new() };
        let abas_lista: Vec<hand_abas::Aba> = if card["tipo"] == "abas" { serde_json::from_value(card["abas"].clone()).unwrap_or_default() } else { Vec::new() };
        Self { arquivos, pergunta, precisa, tipo: card["tipo"].as_str().unwrap_or_default().to_string(), abas, iris_nomes: Vec::new(), assunto, abas_lista }
    }
    fn texto(&self) -> String {
        let arquivos = (!self.arquivos.is_empty()).then(|| format!("arquivos: {}", self.arquivos.iter().map(|p| format!("\"{}\"", p.display())).collect::<Vec<_>>().join(", ")));
        [arquivos, (!self.assunto.is_empty()).then(|| self.assunto.clone())].into_iter().flatten().collect::<Vec<_>>().join("; ")
    }
}

/// Resposta curta à pergunta "pela Ayla ou pelo navegador?" ("pela ayla", "foi no navegador").
pub(super) fn responde_origem(message: &str) -> bool {
    hand::pedido(message).is_none() && message.split_whitespace().count() <= 6 && !hand::origem_ambigua(&format!("baixei {message}"))
}

/// Resposta à pergunta do Hand logo depois dela: fica neste computador (o Automático não classifica).
/// Também "usa a noite" logo depois do cartão do papel de parede.
pub(crate) fn segue_hand(state: &Core, conversation: Option<&str>, edit_of: Option<i64>, regenerate: Option<i64>, message: &str) -> bool {
    let Some(conversation) = conversation.filter(|_| message.split_whitespace().count() <= 40) else { return false };
    let Ok(db) = state.store.lock() else { return false };
    let Ok((placement, _)) = db.placement(conversation, edit_of, regenerate) else { return false };
    let Some(ultimo) = db.recent_extras(conversation, placement.parent, 1).ok().and_then(|l| l.into_iter().next()) else { return false };
    drop(db);
    let contexto = Contexto::de(&[ultimo]);
    let curta = message.split_whitespace().count() <= 6;
    // A resposta à pergunta do plano ("eles estão em Downloads, são os que eu baixei") continua o pedido.
    (contexto.precisa.is_some() && contexto.pergunta.is_some() && hand::pedido(message).is_none())
        || (curta && contexto.pergunta.is_some() && responde_origem(message))
        || (curta && contexto.abas.is_some() && hand::pede_mover_esses(message).is_some())
        || (curta && contexto.tipo == "papel_de_parede" && hand::pista_de_imagem(message, &contexto.arquivos).is_some())
}

/// Pedido ao Hand na conversa, sem modelo e sempre neste computador. `None`: não era pedido ao
/// Hand (ou o programa pedido não existe), e a conversa segue normal.
/// `forcar`: a pessoa marcou "Usar o computador" ou o entendimento reconheceu um pedido ao
/// computador; o que não for um pedido claro vira tarefa (plano para aprovar).
/// `anteriores`: extras das respostas anteriores desta conversa (mais recente primeiro).
/// `anexos`: imagens anexadas ao pedido; com elas, o Hand age só nelas.
/// `palavras`: sem entendimento do pedido (nenhum modelo), as palavras reconhecem um pedido claro.
pub(super) async fn hand_conversa(state: &Core, message: &str, forcar: bool, palavras: bool, anteriores: &[Value], anexos: &[PathBuf], events: &Channel<Value>, extras: &std::sync::Mutex<Value>, token: &CancellationToken) -> Result<Option<String>, String> {
    let status = |text: &str| { let _ = events.send(json!({"type":"status","text":text})); };
    let mut contexto = Contexto::de(anteriores).com_abas(state);
    if !anexos.is_empty() { contexto = Contexto { arquivos: anexos.to_vec(), ..Default::default() }; }
    // Resposta curta à pergunta do Hand ("pela Ayla", "pelo navegador"): junta com o pedido.
    let (message, forcar) = match (&contexto.pergunta, &contexto.precisa) {
        // Resposta à pergunta do plano: o pedido de antes com a resposta, como uma tarefa só.
        (Some(objetivo), Some(precisa)) if hand::pedido(message).is_none() => (format!("{objetivo}\n(A Ayla perguntou: {precisa} A pessoa respondeu: {})", message.trim()), true),
        (Some(objetivo), None) if responde_origem(message) => (format!("{}, {objetivo}", message.trim().trim_end_matches(['.', '!'])), true),
        _ => (message.to_string(), forcar),
    };
    // "usa a noite" logo depois do cartão do papel de parede: escolhe entre as mesmas opções.
    // Logo depois do download das abas: "move esses wallpapers pra pasta X" leva o que foi baixado.
    let esses = contexto.abas.as_ref().and_then(|_| hand::pede_mover_esses(&message)).map(|destino| hand::Pedido::MoverEsses { destino });
    let claro = esses.or_else(|| (forcar || palavras).then(|| hand::pedido(&message)).flatten()).or_else(|| (contexto.tipo == "papel_de_parede" && message.split_whitespace().count() <= 6
        && hand::pista_de_imagem(&message, &contexto.arquivos).is_some()).then(|| hand::Pedido::PapelDeParede(message.clone())));
    let resolvido = match claro { Some(pedido) => resolver(state, pedido, &contexto, &status, token).await?, None => None };
    let resolvido = match resolvido {
        Some(found) => Some(found),
        None if forcar => resolver(state, hand::Pedido::Tarefa(message.trim().to_string()), &contexto, &status, token).await?,
        None => None,
    };
    let Some((card, reply)) = resolvido else { return Ok(None) };
    if let Some(card) = card { send_kept(events, extras, json!({"type":"hand","item":card})); }
    let _ = events.send(json!({"type":"routing","text":"Hand · feito neste computador"}));
    Ok(Some(reply))
}

/// Faz o pedido (o mesmo na conversa e em Hand › Pedir uma tarefa): o cartão a mostrar, se houver,
/// e o texto da resposta. `None`: não dá para atender (programa que não existe).
/// `token`: interromper (o botão da conversa), para o que demora (ajustar o vídeo do papel de parede).
pub(super) async fn resolver(state: &Core, pedido: hand::Pedido, contexto: &Contexto, status: &(dyn Fn(&str) + Sync), token: &CancellationToken) -> Result<Option<(Option<Value>, String)>, String> {
    use hand::Pedido;
    let home = hand::home();
    let mut card: Option<Value> = None;
    let short = |p: &std::path::Path| { let text = p.to_string_lossy().into_owned(); match text.strip_prefix(&*home.to_string_lossy()) { Some(rest) => format!("~{rest}"), None => text } };
    let reply = match pedido {
        Pedido::Captura(tipo) => {
            status("Capturando a tela…");
            let shot = tauri::async_runtime::spawn_blocking(move || hand::capture(tipo, &hand::screenshots_dir(), 0)).await.map_err(|_| "A captura parou")??;
            match shot {
                None => "Captura cancelada.".to_string(),
                Some(path) => {
                    card = Some(json!({"home": home, "tipo":"captura","caminho": path}));
                    format!("Salvei a captura em `{}`.", short(&path))
                }
            }
        }
        Pedido::Busca { consulta, tipo, dias } => {
            status("Procurando nos seus arquivos…");
            let exclude = vec![state.root.clone()];
            let query = consulta.clone();
            let found = tauri::async_runtime::spawn_blocking(move || hand::search(&Busca { query: &query, tipos: tipo.as_slice(), ocultos: false, dias, limit: 30 }, &hand::home(), &exclude, &hand::default_folders()))
                .await.map_err(|_| "A busca parou")?;
            let what = if consulta.is_empty() { "isso".to_string() } else { format!("“{consulta}”") };
            if found.is_empty() { format!("Não achei {what} na sua pasta pessoal (sem contar pastas ocultas).") } else {
                card = Some(json!({"home": home, "tipo":"busca","consulta": consulta, "achados": found}));
                let n = found.len();
                format!("Achei {} {} para {what}{}. Os mais prováveis estão abaixo.", n, if n == 1 { "resultado" } else { "resultados" }, if n >= 30 { " (mostro os 30 primeiros)" } else { "" })
            }
        }
        Pedido::Organizar { pasta, por_data } => {
            let folders = allowed(state)?;
            match hand::pasta_pelo_nome(&pasta, &folders) {
                None => format!("A pasta “{pasta}” não está entre as liberadas para o Hand. Libere-a em Hand › Pastas liberadas e peça de novo."),
                Some(folder) => {
                    let plan = if por_data { hand::plan_by_date(&folder) } else { hand::plan_by_type(&folder) };
                    if plan.is_empty() { format!("`{}` já está arrumada: não há arquivos soltos com tipo conhecido.", short(&folder)) } else {
                        let title = format!("{} por {}", folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), if por_data { "data" } else { "tipo" });
                        let moves = plan.iter().filter(|p| !matches!(p, Passo::Pasta { .. })).count();
                        if hand::plano_direto(&plan, &folders) {
                            let (c, reply) = aplicar_direto(state, &home, plan, &title, &folders)?;
                            card = Some(c); reply
                        } else {
                        card = Some(json!({"home": home, "tipo":"plano","id": random_id(), "titulo": title, "passos": plan}));
                        format!("Montei o plano para arrumar `{}`: {moves} {} para mover. Nada muda até você clicar em **Aplicar**; depois dá para desfazer no Hand › Histórico.", short(&folder), if moves == 1 { "arquivo" } else { "arquivos" })
                        }
                    }
                }
            }
        }
        Pedido::Programa(nome) => {
            let programas = tauri::async_runtime::spawn_blocking(hand::programs).await.map_err(|_| "Falha ao listar os programas")?;
            let Some(programa) = hand::programa_pelo_nome(&nome, &programas) else { return Ok(None) };
            hand::launch(&programa.id)?;
            card = Some(json!({"home": home, "tipo":"programa","nome": programa.name, "id": programa.id}));
            format!("Abri o **{}**.", programa.name)
        }
        Pedido::DaIris { pasta, quantos, tipo } => {
            let folders = allowed(state)?;
            match hand::pasta_com_subpasta(&pasta, &folders) {
                None => format!("Não achei a pasta “{pasta}” nas pastas liberadas para o Hand ({}). Libere-a em Hand › Pastas liberadas ou diga o nome dela como aparece no computador.",
                    folders.iter().map(|f| format!("`{}`", short(f))).collect::<Vec<_>>().join(", ")),
                Some(folder) => {
                    let kinds: &[Kind] = match tipo { Tipo::Video => &[Kind::Video], Tipo::Pdf => &[Kind::Pdf], _ => &[Kind::Image, Kind::Gif] };
                    let media = state.store.lock().map_err(|_| "Dados ocupados")?.media_files().map_err(|_| "Falha ao ler a Iris")?;
                    let guardados: Vec<FileInfo> = media.into_iter().map(|(file, ..)| file).filter(|f| kinds.contains(&f.kind) && f.path == format!("files/{}/{}", f.id, f.name)).collect();
                    let ids = hand::recentes(&guardados.iter().map(|f| (f.id.clone(), f.created_at)).collect::<Vec<_>>(), quantos);
                    let escolhidos: Vec<&FileInfo> = ids.iter().filter_map(|id| guardados.iter().find(|f| &f.id == id)).collect();
                    let (um, varios) = match tipo { Tipo::Video => ("vídeo", "vídeos"), Tipo::Pdf => ("PDF", "PDFs"), _ => ("imagem", "imagens") };
                    if escolhidos.is_empty() { format!("Não há {varios} guardadas na Iris.") } else {
                        let plan = hand::plan_from_iris(&escolhidos.iter().map(|f| (f.id.clone(), f.name.clone())).collect::<Vec<_>>(), &folder);
                        let n = escolhidos.len();
                        let desde = escolhidos.last().map(|f| chrono::DateTime::from_timestamp(f.created_at, 0).map(|d| d.with_timezone(&chrono::Local).format("%d/%m às %H:%M").to_string()).unwrap_or_default()).unwrap_or_default();
                        let title = format!("Iris → {}", folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                        if hand::plano_direto(&plan, &folders) {
                            let (c, reply) = aplicar_direto(state, &home, plan, &title, &folders)?;
                            card = Some(c); reply
                        } else {
                        card = Some(json!({"home": home, "tipo":"plano","id": random_id(), "titulo": title, "passos": plan}));
                        format!("Montei o plano para mover {} {} da Iris para `{}` ({}salvas desde {desde}). Elas saem da Iris. Nada muda até você clicar em **Aplicar**; o Hand › Histórico desfaz e devolve tudo para a Iris.",
                            if quantos.is_some() { format!("as {n} últimas") } else { format!("{n}") }, if n == 1 { um } else { varios }, short(&folder), if quantos.is_some() { "" } else { "a última leva, " })
                        }
                    }
                }
            }
        }
        Pedido::AbasBaixar { site, pasta } => {
            let folders = allowed(state)?;
            let destino = pasta.as_deref().map(|nome| hand::pasta_destino(nome, &folders).ok_or(nome.to_string()));
            if let Some(Err(nome)) = &destino {
                format!("Não achei a pasta “{nome}” nas pastas liberadas para o Hand ({}). Libere-a em Hand › Pastas liberadas ou diga o nome dela como aparece no computador.",
                    folders.iter().map(|f| format!("`{}`", short(f))).collect::<Vec<_>>().join(", "))
            } else {
                // Sem site: as abas de wallpaper (pelo endereço ou título); nenhuma, pergunta o site.
                let sem_site = site.is_empty();
                status("Lendo as abas do Zen…");
                let abas = tauri::async_runtime::spawn_blocking(move || hand_abas::abas_do_zen(&hand::home()).map(|a| {
                    let (achadas, rotulo) = if site.is_empty() { (hand_abas::de_wallpaper(a), "wallpaper".to_string()) } else { (hand_abas::do_site(a, &site), site.clone()) };
                    achadas.into_iter().map(|a| (a, rotulo.clone())).collect::<Vec<_>>()
                })).await.map_err(|_| "O Hand parou")?;
                match abas {
                    Err(erro) => erro,
                    Ok(achadas) if achadas.is_empty() && sem_site => "Não achei abas de wallpaper abertas no Zen. De qual site são? Diga, por exemplo: “baixa os vídeos das abas do site desktophut”.".to_string(),
                    Ok(achadas) if achadas.is_empty() => "Não achei abas desse site abertas no Zen. Confira o nome do site; o Zen grava a lista de abas a cada poucos segundos.".to_string(),
                    Ok(achadas) => {
                        let n = achadas.len();
                        let site = achadas[0].1.clone();
                        let pasta = destino.and_then(Result::ok);
                        let onde = pasta.as_ref().map(|p| format!("a pasta `{}`", short(p))).unwrap_or_else(|| "a Iris".to_string());
                        card = Some(json!({"home": home, "tipo":"abas","id": random_id(), "site": site, "pasta": pasta, "abas": achadas.into_iter().map(|(a, _)| a).collect::<Vec<_>>()}));
                        format!("Achei {n} {} de **{site}** abertas no Zen. Nada é baixado até você clicar em **Baixar**; os vídeos vão para {onde}.", if n == 1 { "aba" } else { "abas" })
                    }
                }
            }
        }
        Pedido::MoverEsses { destino } => {
            let folders = allowed(state)?;
            let Some(pasta) = hand::pasta_com_subpasta(&destino, &folders) else {
                return Ok(Some((None, format!("Não achei a pasta “{destino}” nas pastas liberadas para o Hand. Libere-a em Hand › Pastas liberadas ou diga o nome dela como aparece no computador."))));
            };
            let plan = if !contexto.iris_nomes.is_empty() {
                let media = state.store.lock().map_err(|_| "Dados ocupados")?.media_files().map_err(|_| "Falha ao ler a Iris")?;
                let mut pares: Vec<(i64, String, String)> = media.into_iter().map(|(f, ..)| f).filter(|f| f.kind == Kind::Video && contexto.iris_nomes.contains(&f.name) && f.path == format!("files/{}/{}", f.id, f.name))
                    .map(|f| (f.created_at, f.id, f.name)).collect();
                pares.sort_by_key(|x| std::cmp::Reverse(x.0));
                pares.dedup_by(|a, b| a.2 == b.2);
                hand::plan_from_iris(&pares.into_iter().map(|(_, id, nome)| (id, nome)).collect::<Vec<_>>(), &pasta)
            } else {
                hand::plan_mover(&contexto.arquivos, &pasta)
            };
            if !plan.iter().any(|p| !matches!(p, Passo::Pasta { .. })) {
                "Não achei os arquivos que baixei (talvez já tenham sido movidos). Diga quais são ou de onde estão.".to_string()
            } else {
                let n = plan.iter().filter(|p| !matches!(p, Passo::Pasta { .. })).count();
                let title = format!("→ {}", pasta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                if hand::plano_direto(&plan, &folders) {
                    let (c, reply) = aplicar_direto(state, &home, plan, &title, &folders)?;
                    card = Some(c); reply
                } else {
                    card = Some(json!({"home": home, "tipo":"plano","id": random_id(), "titulo": title, "passos": plan}));
                    format!("Montei o plano para mover {n} {} para `{}`. Nada muda até você clicar em **Aplicar**.", if n == 1 { "arquivo" } else { "arquivos" }, short(&pasta))
                }
            }
        }
        Pedido::AjustarFundo => {
            let (c, reply) = ajustar_fundo(state, &home, status, token).await?;
            card = c; reply
        }
        Pedido::Tarefa(objetivo) if hand::origem_ambigua(&objetivo) => {
            card = Some(json!({"home": home, "tipo":"pergunta","objetivo": objetivo}));
            "Antes de mexer nos arquivos: você baixou **pela Ayla** (eles ficam na Iris) ou **pelo navegador** (ficam em Downloads)? Pode responder só isso.".to_string()
        }
        Pedido::PapelDeParede(texto) => {
            let Some(fundo) = tauri::async_runtime::spawn_blocking(hand::fundo_do_sistema).await.map_err(|_| "O Hand parou")? else {
                return Ok(Some((None, "Não sei trocar o papel de parede neste sistema: não achei swww, hyprpaper, o Quickshell (illogical-impulse), o Plasma nem o GNOME.".to_string())));
            };
            // As opções: a pasta citada, senão o que a conversa acabou de mover ou achar.
            let folders = allowed(state)?;
            let citada = hand::pasta_citada(&texto);
            let pasta = citada.as_deref().and_then(|nome| hand::pasta_destino(nome, &folders).or_else(|| hand::pasta_destino(nome, &hand::default_folders())));
            let opcoes: Vec<PathBuf> = match &pasta {
                Some(dir) => { let dir = dir.clone(); tauri::async_runtime::spawn_blocking(move || hand::imagens_da_pasta(&dir, 24)).await.unwrap_or_default() }
                None => contexto.arquivos.iter().filter(|p| hand::tipo_de(p) == Some(Tipo::Imagem)).take(24).cloned().collect(),
            };
            if opcoes.is_empty() {
                return Ok(Some((None, match (citada, pasta) {
                    (Some(nome), None) => format!("Não achei a pasta “{nome}”. Diga o nome dela como aparece no computador."),
                    (_, Some(dir)) => format!("Não há imagens em `{}`.", short(&dir)),
                    _ => "Qual imagem? Diga a pasta (“a mais recente da pasta Wallpapers”) ou peça logo depois de mover ou achar as imagens.".to_string(),
                })));
            }
            let escolhida = hand::escolher_imagem(&texto, &opcoes);
            let anterior = { let fundo = fundo.clone(); tauri::async_runtime::spawn_blocking(move || hand::fundo_atual(&fundo)).await.ok().flatten() };
            // Imagem clara (uma só, ou apontada no pedido): troca direto; "Voltar ao anterior" desfaz.
            if opcoes.len() == 1 || hand::pista_de_imagem(&texto, &opcoes).is_some() {
                let imagem = opcoes[escolhida].clone();
                if !visivel(state, &imagem) { return Ok(Some((None, "Só imagens da sua pasta pessoal ou das pastas liberadas".to_string()))); }
                { let (fundo, imagem) = (fundo.clone(), imagem.clone()); tauri::async_runtime::spawn_blocking(move || hand::definir_fundo(&fundo, &imagem)).await.map_err(|_| "O Hand parou")??; }
                card = Some(json!({"home": home, "tipo":"papel_de_parede","id": random_id(), "opcoes": [imagem], "escolhida": 0, "programa": fundo.nome(), "anterior": anterior, "feito": imagem}));
                return Ok(Some((card, format!("Pronto: {} é o novo papel de parede. Dá para voltar ao anterior no cartão.",
                    imagem.file_name().map(|n| format!("**{}**", n.to_string_lossy())).unwrap_or_default()))));
            }
            card = Some(json!({"home": home, "tipo":"papel_de_parede","id": random_id(), "opcoes": opcoes, "escolhida": escolhida, "programa": fundo.nome(), "anterior": anterior}));
            format!("Escolhi {} para o papel de parede. Confira{} e clique em **Definir**; dá para voltar ao anterior depois.",
                opcoes[escolhida].file_name().map(|n| format!("**{}**", n.to_string_lossy())).unwrap_or_default(), if opcoes.len() > 1 { " (ou troque por outra das opções)" } else { "" })
        }
        // Os arquivos já são conhecidos (cartão anterior, baixados das abas) e a pasta foi dita:
        // move e, se pedido, tira dos .zip aqui mesmo, sem depender do modelo.
        Pedido::Tarefa(objetivo) if !contexto.arquivos.is_empty() && hand::pede_mover_para_pasta(&objetivo).is_some() => {
            let (nome, extrair) = hand::pede_mover_para_pasta(&objetivo).unwrap_or_default();
            let folders = allowed(state)?;
            let Some(pasta) = hand::pasta_com_subpasta(&format!("pasta {nome}"), &folders) else {
                return Ok(Some((None, format!("Não achei a pasta “{nome}” nas pastas liberadas para o Hand. Diga o nome dela como aparece no computador."))));
            };
            status("Movendo os arquivos…");
            let (c, reply) = mover_e_extrair(state, &home, &contexto.arquivos, &pasta, extrair, &folders).await?;
            card = c; reply
        }
        Pedido::Tarefa(objetivo) => {
            status("Montando o plano…");
            let (id, mut plano) = planejar_tarefa(state, &objetivo, &contexto.texto()).await?;
            // Programa inventado pelo modelo: não oferece o comando; pergunta como a pessoa faz.
            if let Some(falta) = hand_agent::programa_inexistente(&plano.comando, hand_agent::no_path) {
                if plano.passos.is_empty() {
                    if let Ok(mut tarefas) = TAREFAS.lock() { if let Some(map) = tarefas.as_mut() { map.remove(&id); } }
                    return Ok(Some((None, format!("O jeito que encontrei usa o programa `{falta}`, que não está instalado neste computador. Qual programa você usa para isso? Diga o nome dele, ou o comando, e eu monto de novo."))));
                }
                plano.comando.clear();
            }
            // Dá para fazer sem a tela: um comando, mostrado antes e só rodado com a confirmação.
            if !plano.comando.trim().is_empty() {
                let (c, reply) = comando(state, &home, plano.comando.trim(), "Dá para fazer isso sem usar a tela. Confira o comando abaixo e clique em **Rodar** para ele rodar no seu computador (na pasta pessoal, por até 60 s).").await?;
                return Ok(Some((Some(c), reply)));
            }
            // Falta saber algo antes de qualquer passo: pergunta, sem cartão.
            if plano.passos.is_empty() {
                if let Ok(mut tarefas) = TAREFAS.lock() { if let Some(map) = tarefas.as_mut() { map.remove(&id); } }
                // A resposta da pessoa volta junto com este pedido (cartão invisível "pergunta").
                let card = json!({"tipo":"pergunta","objetivo": objetivo, "precisa": plano.precisa, "arquivos": contexto.arquivos, "assunto": contexto.assunto});
                return Ok(Some((Some(card), format!("Antes de mexer no computador, preciso saber: {}", plano.precisa))));
            }
            let n = plano.passos.len();
            card = Some(json!({"home": home, "tipo":"tarefa","id": id, "objetivo": objetivo, "passos": plano.passos, "precisa": plano.precisa}));
            format!("Montei um plano de {n} {} para fazer isso no computador. Confira e clique em **Aprovar e começar**: eu sigo sozinha e paro para perguntar antes de algo que não dá para desfazer.", if n == 1 { "passo" } else { "passos" })
        }
        Pedido::Comando(texto) => {
            let (c, reply) = comando(state, &home, texto.trim(), "Confira o comando abaixo e clique em **Rodar** para ele rodar no seu computador (na pasta pessoal, por até 60 s).").await?;
            card = Some(c); reply
        }
    };
    Ok(Some((card, reply)))
}

/// O que tirar de um .zip: o conteúdo de verdade, sem o leia-me e as imagens de instrução que os
/// sites colocam junto (se só houver isso, tudo).
fn conteudo_do_zip(zip: &std::path::Path) -> Result<Vec<String>, String> {
    let saida = std::process::Command::new("unzip").arg("-Z1").arg(zip).output().map_err(|_| "O unzip não está instalado")?;
    if !saida.status.success() { return Err("Não consegui ler o .zip".into()); }
    let nomes: Vec<String> = String::from_utf8_lossy(&saida.stdout).lines().map(str::to_string).filter(|n| !n.ends_with('/')).collect();
    let extra = |n: &str| { let base = hand::fold(std::path::Path::new(n).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default().as_str());
        base.ends_with(".txt") || base.starts_with("read") || base.contains("leia") || base.contains("instruc") || base.contains("license") || base.starts_with("__macosx") };
    let principais: Vec<String> = nomes.iter().filter(|n| !extra(n) && !n.starts_with("__MACOSX")).cloned().collect();
    Ok(if principais.is_empty() { nomes } else { principais })
}

/// Leva os arquivos para a pasta (com histórico e Desfazer) e, com `extrair`, tira os vídeos
/// dos .zip para lá (sem sobrescrever; o .zip fica onde estava). Zip sem vídeo: avisa o que tem.
async fn mover_e_extrair(state: &Core, home: &std::path::Path, arquivos: &[PathBuf], pasta: &std::path::Path, extrair: bool, folders: &[PathBuf]) -> Result<(Option<Value>, String), String> {
    let e_zip = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    let (zips, soltos): (Vec<PathBuf>, Vec<PathBuf>) = arquivos.iter().filter(|p| p.is_file()).cloned().partition(|p| extrair && e_zip(p));
    let mut partes: Vec<String> = Vec::new();
    let mut card = None;
    if !soltos.is_empty() {
        let plano = hand::plan_mover(&soltos, pasta);
        let titulo = format!("→ {}", pasta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let (c, texto) = aplicar_direto(state, home, plano, &titulo, folders)?;
        card = Some(c);
        partes.push(texto);
    }
    let (mut extraidos, mut falhas) = (Vec::<String>::new(), Vec::new());
    for zip in &zips {
        let nome = zip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match conteudo_do_zip(zip) {
            Err(e) => falhas.push(format!("{nome}: {e}")),
            Ok(entradas) => {
                fs::create_dir_all(pasta).map_err(|_| "Não consegui criar a pasta")?;
                let ok = std::process::Command::new("unzip").args(["-n", "-j", "-q"]).arg(zip).args(&entradas).arg("-d").arg(pasta)
                    .stdin(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
                if ok { extraidos.extend(entradas.iter().filter_map(|v| std::path::Path::new(v).file_name().map(|n| n.to_string_lossy().into_owned()))); } else { falhas.push(format!("{nome}: o unzip falhou")); }
            }
        }
    }
    if !extraidos.is_empty() {
        partes.push(format!("Tirei {} {} de {} .zip para `{}` (os .zip ficaram em Downloads).", extraidos.len(), if extraidos.len() == 1 { "arquivo" } else { "arquivos" }, zips.len(), pasta.display()));
        // Conteúdo que não é vídeo nem imagem: avisa se não vai servir de wallpaper aqui.
        let mlw = extraidos.iter().filter(|n| n.to_lowercase().ends_with(".mlw")).count();
        if mlw > 0 { partes.push(format!("Atenção: {} {} .mlw, o formato do programa do MyLiveWallpapers para Windows; ele não toca no Linux nem funciona como papel de parede aqui. Para usar, baixe a versão em MP4 na página de cada wallpaper.", mlw, if mlw == 1 { "é um" } else { "são" })); }
    }
    if !falhas.is_empty() { partes.push(format!("Não deu certo: {}.", falhas.join("; "))); }
    if partes.is_empty() { partes.push("Não achei esses arquivos (talvez já tenham sido movidos).".into()); }
    Ok((card, partes.join(" ")))
}

/// Ajusta o vídeo do papel de parede atual à maior tela: cópia "nome-1080p.mp4" ao lado do
/// original (que fica intacto), aplicada no lugar dele; o cartão volta ao original.
async fn ajustar_fundo(state: &Core, home: &std::path::Path, status: &(dyn Fn(&str) + Sync), token: &CancellationToken) -> Result<(Option<Value>, String), String> {
    let Some(fundo) = tauri::async_runtime::spawn_blocking(hand::fundo_do_sistema).await.map_err(|_| "O Hand parou")? else {
        return Ok((None, "Não sei mexer no papel de parede deste sistema.".into()));
    };
    let atual = { let fundo = fundo.clone(); tauri::async_runtime::spawn_blocking(move || hand::fundo_atual(&fundo)).await.ok().flatten() };
    let Some(atual) = atual else { return Ok((None, format!("Não consegui descobrir qual é o papel de parede atual pelo {}.", fundo.nome()))) };
    let nome = atual.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if hand::tipo_de(&atual) != Some(Tipo::Video) {
        return Ok((None, format!("O papel de parede atual (**{nome}**) é uma imagem: depois de carregada, ela quase não pesa. O ajuste de resolução vale para vídeos.")));
    }
    if !visivel(state, &atual) { return Ok((None, format!("O vídeo atual (`{}`) fica fora da sua pasta pessoal; não mexo nele.", atual.display()))); }
    let monitores = tokio::process::Command::new("hyprctl").args(["monitors", "-j"]).output().await.ok().filter(|o| o.status.success());
    let Some(tela) = monitores.and_then(|o| hand::maior_tela(&String::from_utf8_lossy(&o.stdout))) else {
        return Ok((None, "Não consegui ler a resolução da tela (uso o `hyprctl`, do Hyprland).".into()));
    };
    status("Conferindo o vídeo…");
    let ffmpeg = state.ffmpeg(token, &mut |e| { if let Some(t) = e["text"].as_str() { status(t); } }).await?;
    let sonda = tokio::process::Command::new(&ffmpeg).args(["-hide_banner", "-nostdin", "-i"]).arg(&atual).output().await.map_err(|_| "Não consegui ler o vídeo")?;
    let Some((w, h, duracao)) = hand::sonda_video(&String::from_utf8_lossy(&sonda.stderr)) else { return Err("Não consegui ler a resolução do vídeo".into()) };
    let Some(tamanho) = hand::tamanho_ajustado((w, h), tela) else {
        return Ok((None, format!("O papel de parede (**{nome}**, {w}×{h}) já está no tamanho da sua tela ({}×{}): não precisa ajustar.", tela.0, tela.1)));
    };
    let saida = hand::copia_ajustada(&atual, tela.1.min(tamanho.1)).ok_or("Nome de arquivo inválido")?;
    let curto = |p: &std::path::Path| { let t = p.to_string_lossy().into_owned(); match t.strip_prefix(&*home.to_string_lossy()) { Some(r) => format!("~{r}"), None => t } };
    let novo = !saida.exists();
    if novo {
        let parcial = saida.with_extension("mp4.parcial");
        let mut child = tokio::process::Command::new(&ffmpeg).args(hand::args_ajuste(&atual, &parcial, tamanho))
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true)
            .spawn().map_err(|_| "Não consegui iniciar o ffmpeg")?;
        let mut linhas = tokio::io::BufReader::new(child.stdout.take().ok_or("ffmpeg sem saída")?);
        let mut ultimo = -1i64;
        status(&format!("Ajustando o papel de parede para {}×{}…", tamanho.0, tamanho.1));
        let resultado = loop {
            use tokio::io::AsyncBufReadExt;
            let mut linha = String::new();
            tokio::select! {
                _ = token.cancelled() => { let _ = child.kill().await; break Err("Interrompido: o papel de parede não mudou.".to_string()); }
                lida = linhas.read_line(&mut linha) => match lida {
                    Ok(0) | Err(_) => break match child.wait().await { Ok(s) if s.success() => Ok(()), _ => Err("O ffmpeg não conseguiu converter o vídeo.".to_string()) },
                    Ok(_) => if let Some(us) = linha.trim().strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
                        let pct = if duracao > 0.0 { ((us / 1e6 / duracao) * 100.0).clamp(0.0, 99.0) as i64 } else { 0 };
                        if pct != ultimo { ultimo = pct; status(&format!("Ajustando o papel de parede para {}×{} · {pct}%", tamanho.0, tamanho.1)); }
                    },
                },
            }
        };
        if let Err(erro) = resultado { let _ = fs::remove_file(&parcial); return Err(erro); }
        if saida.exists() { let _ = fs::remove_file(&parcial); return Err(format!("{} apareceu enquanto eu convertia; nada foi sobrescrito.", curto(&saida))); }
        fs::rename(&parcial, &saida).map_err(|_| "Não consegui guardar o vídeo ajustado")?;
    }
    { let (fundo, saida) = (fundo.clone(), saida.clone()); tauri::async_runtime::spawn_blocking(move || hand::definir_fundo(&fundo, &saida)).await.map_err(|_| "O Hand parou")??; }
    let mb = |p: &std::path::Path| fs::metadata(p).map(|m| m.len() as f64 / 1048576.0).unwrap_or(0.0);
    let card = json!({"home": home, "tipo":"papel_de_parede","id": random_id(), "opcoes": [saida], "escolhida": 0, "programa": fundo.nome(), "anterior": atual, "feito": saida});
    let reply = if novo {
        format!("Pronto: ajustei **{nome}** de {w}×{h} para {}×{} (sua tela é {}×{}) e apliquei. A cópia ficou em `{}` ({:.1} MB; o original tem {:.1} MB e continua lá). Dá para voltar ao original no cartão.",
            tamanho.0, tamanho.1, tela.0, tela.1, curto(&saida), mb(&saida), mb(&atual))
    } else {
        format!("Já havia uma cópia ajustada em `{}`; apliquei ela (nada foi sobrescrito). Dá para voltar ao original no cartão.", curto(&saida))
    };
    Ok((Some(card), reply))
}

// ---------------------------------------------------------------------------------------------
// Controle: janelas, teclado e mouse (página do Hand; cada ação é um clique da pessoa).
use crate::core::hand_input::{self, Botao};

fn input_dir(state: &Core) -> PathBuf { state.root.join("hand") }

#[tauri::command]
pub fn hand_janelas() -> Result<Vec<hand_input::Janela>, String> { hand_input::janelas() }

#[tauri::command]
pub fn hand_focar(janela: String) -> Result<(), String> { hand_input::focar(&janela) }

#[tauri::command]
pub fn hand_fechar(janela: String) -> Result<(), String> { hand_input::fechar(&janela) }

/// Traz a janela (se dada) e espera ela receber o foco antes de digitar ou clicar.
fn preparar(janela: &Option<String>, espera: Option<u64>) -> Result<(), String> {
    if let Some(address) = janela { hand_input::focar(address)?; std::thread::sleep(std::time::Duration::from_millis(250)); }
    if let Some(seconds) = espera.filter(|s| *s > 0) { std::thread::sleep(std::time::Duration::from_secs(seconds.min(10))); }
    Ok(())
}

#[tauri::command]
pub async fn hand_digitar(texto: String, janela: Option<String>, espera: Option<u64>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || { preparar(&janela, espera)?; hand_input::digitar(&texto) }).await.map_err(|_| "O teclado parou".to_string())?
}

#[tauri::command]
pub async fn hand_teclas(atalho: String, janela: Option<String>, espera: Option<u64>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || { preparar(&janela, espera)?; hand_input::teclas(&atalho) }).await.map_err(|_| "O teclado parou".to_string())?
}

#[tauri::command]
pub async fn hand_clicar(state: tauri::State<'_, Core>, botao: Botao, x: Option<i64>, y: Option<i64>, vezes: Option<u8>, espera: Option<u64>) -> Result<(), String> {
    let dir = input_dir(&state);
    let ponto = x.zip(y);
    tauri::async_runtime::spawn_blocking(move || { preparar(&None, espera)?; hand_input::clicar(&dir, botao, ponto, vezes.unwrap_or(1)) }).await.map_err(|_| "O mouse parou".to_string())?
}

#[tauri::command]
pub async fn hand_rolar(state: tauri::State<'_, Core>, dentes: i32, espera: Option<u64>) -> Result<(), String> {
    let dir = input_dir(&state);
    tauri::async_runtime::spawn_blocking(move || { preparar(&None, espera)?; hand_input::rolar(&dir, dentes) }).await.map_err(|_| "O mouse parou".to_string())?
}

/// Posição do cursor (depois de `espera` segundos, para a pessoa apontar o lugar).
#[tauri::command]
pub async fn hand_cursor(espera: Option<u64>) -> Result<[i64; 2], String> {
    tauri::async_runtime::spawn_blocking(move || { preparar(&None, espera)?; hand_input::cursor().map(|(x, y)| [x, y]) }).await.map_err(|_| "O Hand parou".to_string())?
}

/// Ao fechar a Ayla: encerra o mouse virtual dela.
pub fn hand_encerrar(state: &Core) { hand_input::parar_mouse(&input_dir(state)); }

// ---------------------------------------------------------------------------------------------
// Tarefas: a Ayla opera o computador olhando a tela (plano aprovado → segue sozinha → pergunta
// antes de algo irreversível). Uma por vez; parar pelo atalho global ou pelo botão.
use crate::core::hand_agent::{self, Acao, Plano, Tipo as Ato};

struct Tarefa { objetivo: String, plano: Vec<String>, feitos: Vec<String>, pendente: Option<Acao>, passos: usize }

static TAREFAS: Mutex<Option<HashMap<String, Tarefa>>> = Mutex::new(None);

fn with_tarefa<T>(id: &str, f: impl FnOnce(&mut Tarefa) -> T) -> Result<T, String> {
    let mut all = TAREFAS.lock().map_err(|_| "Tarefas ocupadas")?;
    all.get_or_insert_with(HashMap::new).get_mut(id).map(f).ok_or_else(|| "Essa tarefa não está mais na memória; peça de novo".to_string())
}

/// Janelas abertas: (título, programa).
fn janelas_lista() -> Vec<(String, String)> {
    hand_input::janelas().map(|list| list.iter().take(12).map(|j| (j.title.clone(), j.class.clone())).collect()).unwrap_or_default()
}

fn janelas_texto(lista: &[(String, String)]) -> String {
    lista.iter().map(|(t, c)| format!("{t} ({c})")).collect::<Vec<_>>().join("; ")
}

/// Plano na nuvem (decisão do usuário, 03/12/2026): só quando o Automático já usou a nuvem neste
/// pedido; a tarefa, as janelas, as pastas e a conversa vão anonimizados no computador e o plano
/// volta com os dados antes de chegar à pessoa. A execução e as capturas de tela ficam aqui.
/// `None`: o modelo local planeja.
#[allow(clippy::too_many_arguments)]
async fn plano_pela_nuvem(state: &Core, prefs: &Preferences, model: &models::Model, objetivo: &str, janelas: &[(String, String)], pastas: &str, contexto: &str, token: &CancellationToken) -> Option<Plano> {
    if !super::nuvem_liberada(state) { return None; }
    let home = hand::home().to_string_lossy().into_owned();
    let amb = crate::core::anonimizar::preparar_ambiente(state, model, prefs, &home, objetivo, janelas, pastas, contexto, false, token).await?;
    let (api, base, secret, modelo) = state.nuvem_do_entendimento(prefs).await?;
    let pedido = hand_agent::plano_pedido(&amb.objetivo, &amb.janelas, &amb.pastas, &amb.contexto);
    let sistema = format!("{}{}", pedido[0]["content"].as_str()?, crate::core::anonimizar::USAR_MARCADORES_HAND);
    let requisicao = cloud::chat_request(api, &base, &secret, &modelo, None, &sistema, &[], pedido[1]["content"].as_str()?).ok()?;
    let raw = cloud::stream(requisicao, api, token, |_| {}).await.ok()?;
    let (a, b) = (raw.find('{')?, raw.rfind('}')?);
    let mut plano = hand_agent::ler_plano(raw.get(a..=b)?)?;
    plano.comando = amb.anonimo.restaurar(&plano.comando);
    plano.passos = plano.passos.iter().map(|p| amb.anonimo.restaurar(p)).collect();
    plano.precisa = amb.anonimo.restaurar(&plano.precisa);
    // Um marcador que sobrou (inventado ou deformado) iria parar num caminho: planeja aqui.
    let sobrou = |t: &str| t.contains("[PESSOA_") || t.contains("[LUGAR_") || t.contains("[JANELA_") || t.contains("[USUARIO]");
    if sobrou(&plano.comando) || plano.passos.iter().any(|p| sobrou(p)) { return None; }
    Some(plano)
}

/// Pastas liberadas para o Hand com as subpastas (e as de dentro delas: "Wallpapers/Animated"),
/// para o plano usar caminhos reais, e o que chegou em Downloads nas últimas 48 h ("os que eu
/// baixei"). Antes saíam sempre as pastas padrão: uma pasta liberada à parte fazia o modelo
/// inventar o caminho (achado em 17/12/2026).
fn pastas_texto(liberadas: &[PathBuf]) -> String {
    let subpastas = |dir: &std::path::Path, limite: usize| -> Vec<(String, PathBuf)> {
        let mut subs: Vec<(String, PathBuf)> = fs::read_dir(dir).into_iter().flatten().flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).filter(|(n, _)| !n.starts_with('.')).collect();
        subs.sort();
        subs.truncate(limite);
        subs
    };
    let mut texto = liberadas.iter().map(|folder| {
        let subs: Vec<String> = subpastas(folder, 30).into_iter().map(|(nome, caminho)| {
            let dentro: Vec<String> = subpastas(&caminho, 8).into_iter().map(|(n, _)| n).collect();
            if dentro.is_empty() { nome } else { format!("{nome} [{}]", dentro.join(", ")) }
        }).collect();
        format!("{} (subpastas: {})", folder.display(), if subs.is_empty() { "nenhuma".to_string() } else { subs.join(", ") })
    }).collect::<Vec<_>>().join("; ");
    let downloads = pasta_de_downloads();
    let recentes = hand::recentes_na_pasta(&downloads, std::time::Duration::from_secs(48 * 3600), 30);
    if !recentes.is_empty() {
        texto.push_str(&format!("\nBaixados nas últimas 48 h em {} (do mais novo ao mais antigo): {}", downloads.display(),
            recentes.iter().filter_map(|p| p.file_name().map(|n| format!("\"{}\"", n.to_string_lossy()))).collect::<Vec<_>>().join(", ")));
    }
    texto
}

/// Monta o plano (modelo local de texto). Nada acontece na tela até a pessoa aprovar.
pub(super) async fn planejar_tarefa(state: &Core, objetivo: &str, contexto: &str) -> Result<(String, Plano), String> {
    let prefs = state.prefs()?;
    let model = models::choose(&state.models()?, Capability::Text, state.budget(&prefs), prefs.context_tokens, None)
        .map_err(|_| "Para operar o computador, prepare um modelo local em Configurações")?;
    let janelas = tauri::async_runtime::spawn_blocking(janelas_lista).await.unwrap_or_default();
    let liberadas = allowed(state)?;
    let pastas = tauri::async_runtime::spawn_blocking(move || pastas_texto(&liberadas)).await.unwrap_or_default();
    // A pasta dita pelo nome ("minha pasta de wallpapers animados"): o caminho real, achado aqui.
    let citada = hand::pasta_citada(objetivo).and_then(|nome| allowed(state).ok().and_then(|f| hand::pasta_com_subpasta(&format!("pasta {nome}"), &f)).map(|p| (nome, p)));
    let contexto = match citada {
        Some((nome, p)) => format!("{contexto}{}a pasta “{nome}” é \"{}\"", if contexto.is_empty() { "" } else { "; " }, p.display()),
        None => contexto.to_string(),
    };
    let contexto = contexto.as_str();
    let token = CancellationToken::new();
    let plano = match plano_pela_nuvem(state, &prefs, &model, objetivo, &janelas, &pastas, contexto, &token).await {
        Some(plano) => plano,
        None => {
            let raw = state.runtime.complete_json_sized(&model, &prefs, hand_agent::plano_pedido(objetivo, &janelas_texto(&janelas), &pastas, contexto), hand_agent::plano_schema(), 600, 0.2, &token).await?;
            hand_agent::ler_plano(&raw).ok_or("Não consegui montar um plano para isso")?
        }
    };
    let id = random_id();
    TAREFAS.lock().map_err(|_| "Tarefas ocupadas")?.get_or_insert_with(HashMap::new)
        .insert(id.clone(), Tarefa { objetivo: objetivo.to_string(), plano: plano.passos.clone(), feitos: Vec::new(), pendente: None, passos: 0 });
    Ok((id, plano))
}

/// Hand › Pedir uma tarefa: o que dá sem a tela (Iris, organizar, buscar, comando) sai direto com
/// prévia; o resto vira um plano para aprovar. Devolve o texto e o cartão, como na conversa.
#[tauri::command]
pub async fn hand_tarefa_planejar(state: tauri::State<'_, Core>, objetivo: String) -> Result<Value, String> {
    let objetivo = objetivo.trim();
    if objetivo.is_empty() { return Err("Diga o que a Ayla deve fazer".into()); }
    let direto = hand::pedido(objetivo).filter(|p| !matches!(p, hand::Pedido::Tarefa(_)));
    if let Some(pedido) = direto {
        if let Some((card, texto)) = resolver(&state, pedido, &Contexto::default(), &|_| {}, &CancellationToken::new()).await? { return Ok(json!({"texto": texto, "card": card})); }
    }
    let (card, texto) = resolver(&state, hand::Pedido::Tarefa(objetivo.to_string()), &Contexto::default(), &|_| {}, &CancellationToken::new()).await?.ok_or("Não consegui montar um plano para isso")?;
    Ok(json!({"texto": texto, "card": card}))
}

/// Faz uma ação na tela.
fn agir(dir: &std::path::Path, monitor: &hand_agent::Monitor, acao: &Acao) -> Result<(), String> {
    let ponto = || Some(hand_agent::para_tela(monitor, acao.x, acao.y));
    match acao.acao {
        Ato::Clicar => hand_input::clicar(dir, Botao::Esquerdo, ponto(), 1),
        Ato::CliqueDuplo => hand_input::clicar(dir, Botao::Esquerdo, ponto(), 2),
        Ato::CliqueDireito => hand_input::clicar(dir, Botao::Direito, ponto(), 1),
        Ato::Digitar => hand_input::digitar(&acao.texto),
        Ato::Teclas => hand_input::teclas(&acao.texto),
        Ato::Rolar => hand_input::rolar(dir, if hand::fold(&acao.texto).contains("cima") { -5 } else { 5 }),
        Ato::AbrirPrograma => {
            let programas = hand::programs();
            let programa = hand::programa_pelo_nome(&acao.texto, &programas).ok_or_else(|| format!("Não achei o programa “{}”", acao.texto))?;
            hand::launch(&programa.id)?;
            std::thread::sleep(std::time::Duration::from_millis(1500));
            Ok(())
        }
        Ato::Esperar => { std::thread::sleep(std::time::Duration::from_millis(1500)); Ok(()) }
        Ato::Concluido | Ato::Perguntar => Ok(()),
    }
}

/// O ciclo: olhar → decidir → agir, até concluir, precisar da pessoa, parar ou chegar ao limite.
async fn ciclo(state: &Core, id: &str, events: &Channel<Value>, token: &CancellationToken) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let model = models::choose(&state.models()?, Capability::Vision, state.budget(&prefs), prefs.context_tokens, None)
        .map_err(|_| "Para olhar a tela, prepare um modelo local com visão em Configurações")?;
    let dir = input_dir(state);
    fs::create_dir_all(&dir).map_err(|_| "Não foi possível preparar o Hand")?;
    let tela = dir.join("tela.jpg");
    // Primeiro os passos que não precisam olhar a tela (abrir, digitar), em ordem, só no começo.
    let (plano_inicial, ja_feitos) = with_tarefa(id, |t| (t.plano.clone(), t.passos))?;
    if ja_feitos == 0 {
        let mut todos = true;
        for passo in &plano_inicial {
            let Some(acoes) = hand_agent::passo_direto(passo) else { todos = false; break };
            for acao in acoes {
                if token.is_cancelled() { return Ok(json!({"estado":"parada","mensagem":"Parei."})); }
                let texto = hand_agent::descrever(&acao);
                let abrir = acao.acao == Ato::AbrirPrograma;
                let feito = { let (dir, acao) = (dir.clone(), acao.clone()); tauri::async_runtime::spawn_blocking(move || {
                    let monitor = hand_agent::monitor_em_foco()?;
                    agir(&dir, &monitor, &acao)
                }).await.map_err(|_| "O Hand parou")? };
                let linha = match &feito { Ok(()) => texto.clone(), Err(e) => format!("{texto} (falhou: {e})") };
                with_tarefa(id, |t| { t.feitos.push(linha.clone()); t.passos += 1; })?;
                let _ = events.send(json!({"type":"passo","texto": linha}));
                if feito.is_err() { todos = false; break; }
                // O programa recém-aberto precisa de um instante para receber o teclado.
                tokio::time::sleep(std::time::Duration::from_millis(if abrir { 1500 } else { 300 })).await;
            }
            if !todos { break; }
        }
        if todos && !plano_inicial.is_empty() { return Ok(json!({"estado":"concluida","mensagem":"Pronto."})); }
    }
    loop {
        if token.is_cancelled() { return Ok(json!({"estado":"parada","mensagem":"Parei."})); }
        let (objetivo, plano, feitos, passos) = with_tarefa(id, |t| (t.objetivo.clone(), t.plano.clone(), t.feitos.clone(), t.passos))?;
        if passos >= hand_agent::MAX_PASSOS { return Ok(json!({"estado":"limite","mensagem":format!("Parei depois de {passos} ações (o limite por tarefa).")})); }
        let _ = events.send(json!({"type":"olhando"}));
        let monitor = { let tela = tela.clone(); tauri::async_runtime::spawn_blocking(move || { let m = hand_agent::monitor_em_foco()?; hand_agent::olhar(&m, &tela)?; Ok::<_, String>(m) }).await.map_err(|_| "A captura parou")?? };
        let factor = (1280.0 / monitor.width).min(1.0);
        let (largura, altura) = ((monitor.width * factor).round() as u32, (monitor.height * factor).round() as u32);
        let prompt = hand_agent::acao_pedido(&objetivo, &plano, &feitos, largura, altura);
        let messages = vec![
            json!({"role":"system","content":"Você é a Ayla operando o computador da pessoa com teclado e mouse, uma ação por vez, olhando a tela. Responda só com o JSON pedido."}),
            json!({"role":"user","content": with_images(&prompt, std::slice::from_ref(&tela))?}),
        ];
        let raw = state.runtime.complete_json_sized(&model, &prefs, messages, hand_agent::acao_schema(), 400, 0.1, token).await
            .map_err(|e| if token.is_cancelled() { "Parei.".to_string() } else { e })?;
        let _ = fs::remove_file(&tela);
        if token.is_cancelled() { return Ok(json!({"estado":"parada","mensagem":"Parei."})); }
        let acao = hand_agent::ler_acao(&raw).ok_or("O modelo não respondeu com uma ação válida")?;
        let texto = hand_agent::descrever(&acao);
        if acao.acao != Ato::Concluido && hand_agent::repetindo(&feitos, &texto) {
            return Ok(json!({"estado":"limite","mensagem":format!("A tela não respondeu como eu esperava: ia repetir “{texto}” pela terceira vez, então parei.")}));
        }
        if acao.acao == Ato::Concluido {
            return Ok(json!({"estado":"concluida","mensagem": if acao.motivo.trim().is_empty() { "Pronto.".to_string() } else { acao.motivo.trim().to_string() }}));
        }
        if hand_agent::precisa_aprovar(&acao) {
            with_tarefa(id, |t| t.pendente = Some(acao.clone()))?;
            let pergunta = if acao.acao == Ato::Perguntar { acao.motivo.clone() } else { format!("Posso fazer isto? {texto}") };
            return Ok(json!({"estado":"pergunta","mensagem": pergunta, "acao": texto, "so_pergunta": acao.acao == Ato::Perguntar}));
        }
        let feito = { let (dir, monitor, acao) = (dir.clone(), monitor.clone(), acao.clone()); tauri::async_runtime::spawn_blocking(move || agir(&dir, &monitor, &acao)).await.map_err(|_| "O Hand parou")? };
        let linha = match &feito { Ok(()) => texto.clone(), Err(e) => format!("{texto} (falhou: {e})") };
        with_tarefa(id, |t| { t.feitos.push(linha.clone()); t.passos += 1; })?;
        let _ = events.send(json!({"type":"passo","texto": linha}));
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    }
}

/// Em volta do ciclo: uma tarefa por vez, atalho global para parar e aviso do sistema.
async fn rodar(state: &Core, id: &str, events: &Channel<Value>) -> Result<Value, String> {
    let (numero, token) = hand_agent::comecar();
    let binario = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ayla"));
    let atalho = tauri::async_runtime::spawn_blocking(move || hand_agent::registrar_atalho(&binario)).await.ok().flatten();
    let aviso = atalho.as_ref().map(|(_, label)| format!("{label} para parar")).unwrap_or_else(|| "Use o botão Parar na Ayla".into());
    let _ = events.send(json!({"type":"comecou","atalho": atalho.as_ref().map(|(_, l)| l.clone())}));
    #[cfg(target_os = "linux")]
    { let _ = notify_rust::Notification::new().appname("Ayla").summary("A Ayla está usando o computador").body(&aviso).icon(&crate::desktop::notification_icon()).timeout(5000).show(); }
    let _ = &aviso;
    let result = ciclo(state, id, events, &token).await;
    hand_agent::terminar(numero);
    if let Some((mods, _)) = atalho { let _ = tauri::async_runtime::spawn_blocking(move || hand_agent::tirar_atalho(&mods)).await; }
    result
}

/// Aprovado o plano: a Ayla começa a operar. Devolve como terminou (concluída, pergunta, parada…).
#[tauri::command]
pub async fn hand_tarefa_executar(state: tauri::State<'_, Core>, id: String, events: Channel<Value>) -> Result<Value, String> {
    rodar(&state, &id, &events).await
}

/// Resposta à pergunta da Ayla: `aprovar` faz a ação pendente e segue; senão, para.
#[tauri::command]
pub async fn hand_tarefa_responder(state: tauri::State<'_, Core>, id: String, aprovar: bool, events: Channel<Value>) -> Result<Value, String> {
    let pendente = with_tarefa(&id, |t| t.pendente.take())?;
    if !aprovar { return Ok(json!({"estado":"parada","mensagem":"Ok, parei sem fazer."})); }
    if let Some(acao) = pendente.filter(|a| a.acao != Ato::Perguntar) {
        let dir = input_dir(&state);
        let monitor = tauri::async_runtime::spawn_blocking(hand_agent::monitor_em_foco).await.map_err(|_| "O Hand parou")??;
        let texto = hand_agent::descrever(&acao);
        let feito = tauri::async_runtime::spawn_blocking({ let dir = dir.clone(); move || agir(&dir, &monitor, &acao) }).await.map_err(|_| "O Hand parou")?;
        let linha = match &feito { Ok(()) => texto, Err(e) => format!("{texto} (falhou: {e})") };
        with_tarefa(&id, |t| { t.feitos.push(linha.clone()); t.passos += 1; })?;
        let _ = events.send(json!({"type":"passo","texto": linha}));
    } else {
        with_tarefa(&id, |t| t.feitos.push("A pessoa respondeu e pediu para seguir".into()))?;
    }
    rodar(&state, &id, &events).await
}

#[tauri::command]
pub fn hand_tarefa_parar() -> bool { hand_agent::parar() }

// ---------------------------------------------------------------------------------------------
// Abas que o site bloqueia para downloads automáticos: pelo Zen da pessoa, com o mouse e o
// teclado dela (decisão do usuário, 04/12/2026: botão no cartão; depois, mover sozinho). O
// navegador dela já passou pelo teste do site; a Ayla só clica como ela clicaria.

/// Pasta de downloads do sistema (onde o Zen salva).
fn pasta_de_downloads() -> PathBuf {
    std::process::Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok()
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim())).filter(|p| p.is_absolute() && p.is_dir())
        .unwrap_or_else(|| hand::home().join("Downloads"))
}

/// Vídeos da pasta, com o tamanho (para achar o que chegou depois).
fn videos_em(pasta: &std::path::Path) -> HashMap<PathBuf, u64> {
    fs::read_dir(pasta).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.is_file() && hand::tipo_de(p) == Some(Tipo::Video))
        .map(|p| { let n = fs::metadata(&p).map(|m| m.len()).unwrap_or(0); (p, n) }).collect()
}

/// O vídeo novo que terminou de baixar: não estava antes, sem `.part` ao lado e com o tamanho
/// parado entre duas olhadas. Espera até `limite`.
async fn esperar_download(pasta: &std::path::Path, antes: &HashMap<PathBuf, u64>, limite: std::time::Duration, token: &CancellationToken) -> Option<PathBuf> {
    let fim = tokio::time::Instant::now() + limite;
    let mut visto: HashMap<PathBuf, u64> = HashMap::new();
    while tokio::time::Instant::now() < fim && !token.is_cancelled() {
        let agora = { let pasta = pasta.to_path_buf(); tauri::async_runtime::spawn_blocking(move || videos_em(&pasta)).await.unwrap_or_default() };
        for (arquivo, tamanho) in &agora {
            if antes.contains_key(arquivo) || *tamanho == 0 { continue; }
            let parcial = arquivo.with_file_name(format!("{}.part", arquivo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            if parcial.exists() { continue; }
            if visto.get(arquivo) == Some(tamanho) { return Some(arquivo.clone()); }
        }
        visto = agora;
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    None
}

/// Objetivo de uma aba para o Hand (o que ele olha e faz na tela).
pub(super) fn objetivo_da_aba(titulo: &str) -> String {
    format!("No Zen, na página do wallpaper “{titulo}” (já aberta e em foco), baixe o vídeo na MAIOR resolução disponível \
(4K/2160p antes de 1440p, 1440p antes de 1080p). Clique no botão ou link de download dessa resolução; se abrir outra página \
ou uma contagem regressiva, espere e clique no download de novo; se o Zen perguntar onde salvar, aceite salvar. Prefira o arquivo de vídeo (MP4 ou WEBM); \
um pacote .zip com .mlw é para um programa do Windows e não serve. Feche anúncios que cobrirem a página. Baixar esse arquivo é o pedido da pessoa e não é irreversível; não faça compras nem cadastros. \
Conclua assim que o download começar.")
}

/// Baixa pelo Zen as abas bloqueadas, uma por vez, e leva os vídeos para a pasta (ou a Iris).
#[tauri::command]
pub async fn hand_abas_pelo_zen(state: tauri::State<'_, Core>, id: String, abas: Vec<hand_abas::Aba>, pasta: Option<String>, events: Channel<Value>) -> Result<Value, String> {
    let destino = pasta_liberada(&state, pasta)?;
    let downloads = pasta_de_downloads();
    let (numero, token) = hand_agent::comecar();
    let binario = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ayla"));
    let atalho = tauri::async_runtime::spawn_blocking(move || hand_agent::registrar_atalho(&binario)).await.ok().flatten();
    let _ = events.send(json!({"type":"comecou","atalho": atalho.as_ref().map(|(_, l)| l.clone())}));
    #[cfg(target_os = "linux")]
    { let _ = notify_rust::Notification::new().appname("Ayla").summary("A Ayla está usando o computador").body(&atalho.as_ref().map(|(_, l)| format!("{l} para parar")).unwrap_or_else(|| "Use o botão Parar na Ayla".into())).icon(&crate::desktop::notification_icon()).timeout(5000).show(); }
    let mut resultados: Vec<Value> = Vec::new();
    let mut baixados: Vec<(String, PathBuf)> = Vec::new();
    let mut fim: Option<Value> = None;
    for aba in abas.into_iter().take(60) {
        if token.is_cancelled() { fim = Some(json!({"estado":"parada","mensagem":"Parei."})); break; }
        if !hand_abas::endereco_publico(&aba.url) { resultados.push(json!({"url": aba.url, "ok": false, "erro": "Só endereços públicos da internet"})); continue; }
        let _ = events.send(json!({"type":"aba","url": aba.url}));
        let antes = { let d = downloads.clone(); tauri::async_runtime::spawn_blocking(move || videos_em(&d)).await.unwrap_or_default() };
        if let Err(erro) = cloud::open_url(&aba.url) { resultados.push(json!({"url": aba.url, "ok": false, "erro": erro})); continue; }
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let tarefa = random_id();
        // "Nome Live Wallpaper – Site": só o nome da página.
        let titulo = aba.titulo.split(" – ").next().and_then(|t| t.split(" - ").next()).and_then(|t| t.split(" | ").next()).unwrap_or_default().to_string();
        TAREFAS.lock().map_err(|_| "Tarefas ocupadas")?.get_or_insert_with(HashMap::new).insert(tarefa.clone(), Tarefa {
            objetivo: objetivo_da_aba(titulo.trim()),
            plano: vec!["Achar o download na maior resolução".into(), "Clicar e esperar o download começar".into()],
            feitos: Vec::new(), pendente: None, passos: 0 });
        let saida = ciclo(&state, &tarefa, &events, &token).await;
        if let Ok(mut all) = TAREFAS.lock() { if let Some(map) = all.as_mut() { map.remove(&tarefa); } }
        let estado = saida.as_ref().ok().and_then(|v| v["estado"].as_str().map(str::to_string)).unwrap_or_default();
        // Parou ou precisa da pessoa: não segue para as próximas abas.
        if estado == "parada" || estado == "pergunta" {
            resultados.push(json!({"url": aba.url, "ok": false, "erro": if estado == "parada" { "Parado".to_string() } else { format!("Precisou de você: {}", saida.as_ref().ok().and_then(|v| v["mensagem"].as_str()).unwrap_or("")) }}));
            fim = saida.ok(); break;
        }
        let espera = if estado == "concluida" { 900 } else { 20 };
        match esperar_download(&downloads, &antes, std::time::Duration::from_secs(espera), &token).await {
            Some(arquivo) => { baixados.push((aba.url.clone(), arquivo)); }
            None => resultados.push(json!({"url": aba.url, "ok": false, "erro": match saida { Err(e) => e, Ok(v) if estado != "concluida" => v["mensagem"].as_str().unwrap_or("Não consegui baixar").to_string(), _ => "O download não apareceu em Downloads".to_string() }})),
        }
    }
    hand_agent::terminar(numero);
    if let Some((mods, _)) = atalho { let _ = tauri::async_runtime::spawn_blocking(move || hand_agent::tirar_atalho(&mods)).await; }
    // Depois: leva os vídeos para a pasta pedida (com histórico) ou para a Iris.
    let mut mensagem_mover = String::new();
    match &destino {
        Some(pasta) if !baixados.is_empty() => {
            let arquivos: Vec<PathBuf> = baixados.iter().map(|(_, a)| a.clone()).collect();
            let plano = hand::plan_mover(&arquivos, pasta);
            let titulo = format!("Zen → {}", pasta.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            let folders = allowed(&state)?;
            match aplicar_direto(&state, &hand::home(), plano.clone(), &titulo, &folders) {
                Ok((_, texto)) => {
                    mensagem_mover = texto;
                    for (url, arquivo) in &baixados {
                        let para = plano.iter().find_map(|p| match p { Passo::Mover { de, para } if std::path::Path::new(de) == arquivo.as_path() => Some(PathBuf::from(para)), _ => None });
                        let final_ = para.filter(|p| p.exists()).unwrap_or_else(|| arquivo.clone());
                        resultados.push(json!({"url": url, "ok": true, "nome": final_.file_name().map(|n| n.to_string_lossy().into_owned()), "bytes": fs::metadata(&final_).map(|m| m.len()).unwrap_or(0)}));
                    }
                }
                Err(erro) => {
                    mensagem_mover = format!("Os vídeos ficaram em {}: {erro}", downloads.display());
                    for (url, arquivo) in &baixados { resultados.push(json!({"url": url, "ok": true, "nome": arquivo.file_name().map(|n| n.to_string_lossy().into_owned())})); }
                }
            }
        }
        None => for (url, arquivo) in &baixados {
            let nome = arquivo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "video.mp4".into());
            let guardado = state.store_file(&nome, |dest| fs::rename(arquivo, dest).or_else(|_| fs::copy(arquivo, dest).map(|_| ()).and_then(|_| fs::remove_file(arquivo))).and_then(|_| fs::metadata(dest)).map(|m| m.len()).map_err(|_| "Não consegui guardar o vídeo".to_string()), None, true);
            resultados.push(match guardado { Ok(f) => json!({"url": url, "ok": true, "nome": f.name, "bytes": f.bytes}), Err(e) => json!({"url": url, "ok": false, "erro": e}) });
        },
        _ => {}
    }
    // Para o "move esses…" seguinte, como no download direto.
    if id.chars().all(|c| c.is_ascii_alphanumeric()) && !id.is_empty() {
        // Junta com o que o download direto do mesmo cartão já guardou.
        let dir = state.root.join("hand").join("abas");
        let anteriores: Vec<String> = fs::read_to_string(dir.join(format!("{id}.json"))).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["nomes"].as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect())).unwrap_or_default();
        let mut nomes = anteriores;
        for nome in resultados.iter().filter(|r| r["ok"] == true).filter_map(|r| r["nome"].as_str()) { if !nomes.iter().any(|n| n == nome) { nomes.push(nome.to_string()); } }
        if fs::create_dir_all(&dir).is_ok() { let _ = fs::write(dir.join(format!("{id}.json")), json!({"pasta": destino, "nomes": nomes}).to_string()); }
    }
    Ok(json!({"resultados": resultados, "fim": fim, "mover": mensagem_mover}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plano_recebe_as_pastas_liberadas_com_subpastas() {
        let dir = std::env::temp_dir().join(format!("ayla-hand-pastas-{}", store::id()));
        fs::create_dir_all(dir.join("liberada/sub/dentro")).unwrap();
        fs::create_dir_all(dir.join("liberada/.oculta")).unwrap();
        let texto = pastas_texto(&[dir.join("liberada")]);
        assert!(texto.starts_with(&format!("{} (subpastas: sub [dentro])", dir.join("liberada").display())), "{texto}");
        assert!(!texto.contains(".oculta"));
        assert!(pastas_texto(&[]).is_empty() || pastas_texto(&[]).starts_with("\nBaixados"), "sem pastas liberadas, nenhuma inventada");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn contexto_da_conversa_para_o_proximo_pedido() {
        let dir = std::env::temp_dir().join(format!("ayla-hand-ctx-{}", store::id()));
        fs::create_dir_all(&dir).unwrap();
        let (movida, parada) = (dir.join("a.png"), dir.join("b.jpg"));
        fs::write(&movida, b"x").unwrap(); fs::write(&parada, b"x").unwrap();
        let plano = json!({"hand": {"tipo": "plano", "passos": [
            {"acao": "iris", "arquivo": "1", "nome": "a.png", "para": movida},
            {"acao": "mover", "de": parada, "para": dir.join("sub/b.jpg")},
            {"acao": "mover", "de": dir.join("sumiu.png"), "para": dir.join("x/sumiu.png")}]}});
        let ctx = Contexto::de(&[json!({"ficha": {}}), plano]);
        assert_eq!(ctx.arquivos, vec![movida.clone(), parada.clone()], "movido no destino, não aplicado na origem, sumido fora");
        assert!(ctx.pergunta.is_none() && ctx.texto().contains("a.png"));
        let pergunta = Contexto::de(&[json!({"hand": {"tipo": "pergunta", "objetivo": "move os wallpapers que eu baixei para a pasta wallpapers"}})]);
        assert!(pergunta.arquivos.is_empty() && pergunta.pergunta.is_some());
        assert!(responde_origem("pela ayla") && responde_origem("foi pelo navegador") && !responde_origem("obrigado") && !responde_origem("oi tudo bem?"));
        // "pela ayla" + o pedido anterior = Iris.
        assert!(matches!(hand::pedido(&format!("pela ayla, {}", pergunta.pergunta.unwrap())), Some(hand::Pedido::DaIris { .. })));
        assert!(Contexto::de(&[]).arquivos.is_empty());
        // Pergunta do plano: guarda o pedido, o que perguntou e o que já se sabia.
        let geral = Contexto::de(&[json!({"hand": {"tipo": "pergunta", "objetivo": "move os arquivos pra pasta X", "precisa": "Quais arquivos?", "arquivos": [movida], "assunto": "wallpapers do Zen"}})]);
        assert_eq!((geral.pergunta.as_deref(), geral.precisa.as_deref(), geral.arquivos.len()), (Some("move os arquivos pra pasta X"), Some("Quais arquivos?"), 1));
        assert!(geral.texto().contains("wallpapers do Zen") && geral.texto().contains("a.png"));
        let fundo = Contexto::de(&[json!({"hand": {"tipo": "papel_de_parede", "opcoes": [movida, parada]}})]);
        assert_eq!((fundo.tipo.as_str(), fundo.arquivos.len()), ("papel_de_parede", 2));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn iris_da_ayla_sai_do_registro_e_volta_ao_desfazer() {
        let root = std::env::temp_dir().join(format!("ayla-hand-iris-{}", store::id()));
        let core = Core::open(root.join("dados")).unwrap();
        let add = |name: &str| { let mut png = b"\x89PNG\r\n\x1a\n".to_vec(); png.extend_from_slice(name.as_bytes());
            core.store_file(name, |dest| fs::write(dest, &png).map(|_| png.len() as u64).map_err(|e| e.to_string()), None, true).unwrap() };
        let (a, b) = (add("praia.png"), add("montanha.png"));
        // Mesmo conteúdo de novo: o registro que já existe, sem outra cópia.
        assert_eq!(add("praia.png").id, a.id);
        fs::write(core.root.join("files").join(&a.id).join("creditos.json"), r#"{"autor":"x"}"#).unwrap();
        let destino = root.join("Pictures/Wallpapers");
        fs::create_dir_all(&destino).unwrap();
        let plan = hand::plan_from_iris(&[(a.id.clone(), a.name.clone()), (b.id.clone(), b.name.clone())], &destino);
        let iris = IrisDaAyla(&core);
        let feito = hand::apply(&plan, &[root.join("Pictures")], "Iris → Wallpapers", Some(&iris)).unwrap();
        assert!(feito.falhas.is_empty(), "{:?}", feito.falhas);
        assert!(destino.join("praia.png").is_file() && destino.join("montanha.png").is_file());
        let movida = core.store.lock().unwrap().file(&a.id).unwrap().unwrap();
        assert_eq!(movida.path, destino.join("praia.png").to_string_lossy(), "o registro aponta para a pasta do sistema");
        assert!(!core.root.join("files").join(&a.id).exists(), "e da pasta de dados, com os créditos");
        assert!(core.store.lock().unwrap().media_files().unwrap().is_empty(), "a Iris não mostra mais");
        let (voltaram, problemas) = hand::undo(&feito.lote, Some(&iris));
        assert_eq!((voltaram, problemas.len()), (2, 0), "{problemas:?}");
        let de_volta = core.store.lock().unwrap().file(&a.id).unwrap().unwrap();
        assert_eq!((de_volta.name.as_str(), de_volta.path.clone()), ("praia.png", format!("files/{}/praia.png", a.id)));
        assert_eq!(fs::read_to_string(core.root.join("files").join(&a.id).join("creditos.json")).unwrap(), r#"{"autor":"x"}"#);
        assert_eq!(core.store.lock().unwrap().media_files().unwrap().len(), 2, "voltou para a Iris");
        assert!(!destino.join("praia.png").exists());
        let _ = fs::remove_dir_all(&root);
    }
}


// ---------------------------------------------------------------------------------------------
// Vídeos das abas do Zen: só depois do clique em Baixar no cartão.

/// O site pede um teste que só um navegador passa (proteção contra robôs): a Ayla não contorna.
const BLOQUEIO: &str = "O site bloqueia downloads automáticos (pede um teste de navegador)";
const NAVEGADOR: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:130.0) Gecko/20100101 Firefox/130.0";

fn cliente_abas() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(NAVEGADOR).connect_timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::custom(|a| if a.previous().len() < 5 && hand_abas::endereco_publico(a.url().as_str()) { a.follow() } else { a.stop() }))
        .dns_resolver(hand_abas::SoPublico)
        .build().map_err(|_| "Não consegui preparar o download".to_string())
}

/// Página da aba: o texto (até 5 MB), para achar o vídeo.
async fn pagina_da_aba(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let resposta = client.get(url).timeout(std::time::Duration::from_secs(25)).send().await.map_err(|_| "A página não respondeu")?;
    if !resposta.status().is_success() {
        let codigo = resposta.status().as_u16();
        let bytes = crate::core::http_body::prefix(resposta, 5 << 20).await.unwrap_or_default();
        let corpo = String::from_utf8_lossy(&bytes);
        return Err(if hand_abas::teste_de_navegador(codigo, &corpo) { BLOQUEIO.to_string() } else { format!("A página respondeu {codigo}") });
    }
    let bytes = crate::core::http_body::prefix(resposta, 5 << 20).await.map_err(|_| "A página parou de responder")?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// O maior vídeo entre os da página (a prévia é pequena; o arquivo de verdade é o maior).
async fn melhor_video(client: &reqwest::Client, pagina: &str, html: &str) -> Option<String> {
    let mut melhor: Option<(u64, String)> = None;
    for video in hand_abas::videos_da_pagina(html, pagina).into_iter().take(12) {
        let cabecalho = client.head(&video).header("Referer", pagina).timeout(std::time::Duration::from_secs(12)).send().await.ok().filter(|r| r.status().is_success());
        let Some(cabecalho) = cabecalho else { continue };
        if cabecalho.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/")) { continue; }
        let tamanho = cabecalho.content_length().unwrap_or(1);
        if tamanho > files::MAX_BYTES { continue; }
        if melhor.as_ref().is_none_or(|(t, _)| tamanho > *t) { melhor = Some((tamanho, video)); }
    }
    melhor.map(|(_, v)| v)
}

async fn baixar_arquivo(client: &reqwest::Client, video: &str, pagina: &str, destino: &std::path::Path) -> Result<(), String> {
    let mut resposta = client.get(video).header("Referer", pagina).send().await.map_err(|_| "O vídeo não respondeu")?;
    if !resposta.status().is_success() { return Err(format!("O vídeo respondeu {}", resposta.status().as_u16())); }
    let mut arquivo = tokio::fs::File::create(destino).await.map_err(|_| "Não consegui criar o arquivo")?;
    let mut total = 0u64;
    let limite = tokio::time::Instant::now() + std::time::Duration::from_secs(900);
    while let Some(parte) = tokio::time::timeout_at(limite, resposta.chunk()).await.map_err(|_| "O download demorou demais")?.map_err(|_| "O download foi interrompido")? {
        total += parte.len() as u64;
        if total > files::MAX_BYTES { return Err("O vídeo passa de 1 GB".into()); }
        tokio::io::AsyncWriteExt::write_all(&mut arquivo, &parte).await.map_err(|_| "Não consegui gravar o arquivo")?;
    }
    if total == 0 { return Err("O vídeo veio vazio".into()); }
    Ok(())
}

/// Sites de vídeo (YouTube etc.), onde o endereço da aba não é um arquivo: o yt-dlp resolve.
async fn baixar_com_ytdlp(url: &str, pasta: &std::path::Path) -> Result<std::path::PathBuf, String> {
    if !tool("yt-dlp") { return Err("Não achei o vídeo na página e o yt-dlp não está instalado".into()); }
    let saida = tokio::time::timeout(std::time::Duration::from_secs(900), tokio::process::Command::new("yt-dlp")
        .args(["--no-playlist", "--no-progress", "--socket-timeout", "20", "--max-filesize", "1G", "-f", "bv*[height<=2160]+ba/b", "--merge-output-format", "mp4", "-o"])
        .arg(pasta.join("%(title).80B.%(ext)s")).arg("--").arg(url)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true).status())
        .await.map_err(|_| "O download demorou demais")?.map_err(|_| "Não consegui rodar o yt-dlp")?;
    if !saida.success() { return Err("Não achei um vídeo para baixar nessa aba".into()); }
    std::fs::read_dir(pasta).ok().into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.is_file()).ok_or_else(|| "Nada foi baixado".into())
}

/// Guarda na Iris (sem `pasta`) ou na pasta liberada, sem sobrescrever nada: devolve nome e tamanho.
async fn baixar_aba(state: &Core, client: &reqwest::Client, url: &str, guardar_em: Option<&std::path::Path>) -> Result<(String, u64), String> {
    if !hand_abas::endereco_publico(url) { return Err("Só endereços públicos da internet".into()); }
    let pasta = std::env::temp_dir().join(format!("ayla-abas-{}", store::id()));
    std::fs::create_dir_all(&pasta).map_err(|_| "Não consegui preparar a pasta temporária")?;
    let resultado = async {
        let html = pagina_da_aba(client, url).await;
        let video = match &html { Ok(html) => melhor_video(client, url, html).await, Err(_) => None };
        let (arquivo, nome) = match video {
            Some(video) => {
                let nome = hand_abas::nome_do_arquivo(url, &video);
                let arquivo = pasta.join("video.tmp");
                baixar_arquivo(client, &video, url, &arquivo).await?;
                (arquivo, nome)
            }
            None => {
                let arquivo = baixar_com_ytdlp(url, &pasta).await.map_err(|e| html.as_ref().err().cloned().unwrap_or(e))?;
                let nome = arquivo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "video.mp4".into());
                (arquivo, nome)
            }
        };
        match guardar_em {
            None => state.store_file(&nome, |dest| std::fs::rename(&arquivo, dest).or_else(|_| std::fs::copy(&arquivo, dest).map(|_| ())).and_then(|_| std::fs::metadata(dest)).map(|m| m.len()).map_err(|_| "Não consegui guardar o vídeo".to_string()), None, true).map(|f| (f.name, f.bytes as u64)),
            Some(destino_pasta) => {
                let nome = files::safe_name(&nome);
                let (base, ext) = nome.rsplit_once('.').map(|(b, e)| (b.to_string(), format!(".{e}"))).unwrap_or((nome.clone(), String::new()));
                let destino = (0..1000).map(|i| if i == 0 { destino_pasta.join(&nome) } else { destino_pasta.join(format!("{base}-{i}{ext}")) }).find(|p| !p.exists()).ok_or("A pasta já tem arquivos demais com esse nome")?;
                std::fs::rename(&arquivo, &destino).or_else(|_| std::fs::copy(&arquivo, &destino).map(|_| ())).map_err(|_| "Não consegui salvar na pasta")?;
                Ok((destino.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(nome), std::fs::metadata(&destino).map(|m| m.len()).unwrap_or(0)))
            }
        }
    }.await;
    let _ = std::fs::remove_dir_all(&pasta);
    resultado
}

/// A pasta tem que estar entre as liberadas (o cartão só leva uma que já passou por aqui).
fn pasta_liberada(state: &Core, pasta: Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(p) = pasta else { return Ok(None) };
    let p = PathBuf::from(p).canonicalize().map_err(|_| "A pasta não existe mais")?;
    let liberada = allowed(state)?.iter().filter_map(|l| l.canonicalize().ok()).any(|l| p.starts_with(l));
    if !p.is_dir() || !liberada { return Err("Essa pasta não está liberada para o Hand".into()); }
    Ok(Some(p))
}

/// Baixa o vídeo de cada aba aprovada no cartão e guarda na Iris. Um resultado por endereço:
/// um que falha não derruba os outros.
#[tauri::command]
pub async fn hand_abas_baixar(state: tauri::State<'_, Core>, id: String, urls: Vec<String>, pasta: Option<String>) -> Result<Vec<Value>, String> {
    let client = cliente_abas()?;
    let pasta = pasta_liberada(&state, pasta)?;
    let mut resultados = Vec::new();
    for url in urls.into_iter().take(60) {
        resultados.push(match baixar_aba(&state, &client, &url, pasta.as_deref()).await {
            Ok((nome, bytes)) => json!({"url": url, "ok": true, "nome": nome, "bytes": bytes}),
            Err(erro) => json!({"url": url, "ok": false, "bloqueado": erro == BLOQUEIO, "erro": erro}),
        });
    }
    // O que foi baixado fica guardado para a conversa seguinte ("move esses wallpapers…").
    if id.chars().all(|c| c.is_ascii_alphanumeric()) && !id.is_empty() {
        let nomes: Vec<&str> = resultados.iter().filter(|r| r["ok"] == true).filter_map(|r| r["nome"].as_str()).collect();
        let dir = state.root.join("hand").join("abas");
        if std::fs::create_dir_all(&dir).is_ok() { let _ = std::fs::write(dir.join(format!("{id}.json")), json!({"pasta": pasta, "nomes": nomes}).to_string()); }
    }
    Ok(resultados)
}

#[cfg(test)]
mod abas_testes {
    use super::*;

    #[test]
    fn move_esses_usa_o_que_o_download_das_abas_guardou() {
        let root = std::env::temp_dir().join(format!("ayla-abas-ctx-{}", store::id()));
        let core = Core::open(root.clone()).unwrap();
        let pasta = root.join("baixados");
        std::fs::create_dir_all(&pasta).unwrap();
        std::fs::write(pasta.join("a.mp4"), b"x").unwrap();
        std::fs::create_dir_all(root.join("hand").join("abas")).unwrap();
        std::fs::write(root.join("hand").join("abas").join("abc123.json"), json!({"pasta": pasta, "nomes": ["a.mp4", "sumiu.mp4"]}).to_string()).unwrap();
        let cartao = json!({"hand": {"tipo": "abas", "id": "abc123", "site": "x", "abas": []}});
        let contexto = Contexto::de(std::slice::from_ref(&cartao)).com_abas(&core);
        assert_eq!(contexto.arquivos, [pasta.join("a.mp4")], "só o que ainda existe");
        assert!(segue_hand_texto(&contexto, "move esses wallpapers pra pasta Wallpapers/animated"));
        // Na Iris: guarda os nomes, não caminhos.
        std::fs::write(root.join("hand").join("abas").join("abc123.json"), json!({"pasta": null, "nomes": ["a.mp4"]}).to_string()).unwrap();
        assert_eq!(Contexto::de(&[cartao]).com_abas(&core).iris_nomes, ["a.mp4"]);
        let plano = hand::plan_mover(&[pasta.join("a.mp4")], &root.join("novo"));
        assert!(matches!(plano[0], Passo::Pasta { .. }) && matches!(plano[1], Passo::Mover { .. }));
        let _ = std::fs::remove_dir_all(root);
    }
    fn segue_hand_texto(contexto: &Contexto, texto: &str) -> bool { contexto.abas.is_some() && hand::pede_mover_esses(texto).is_some() }

    #[tokio::test]
    async fn move_os_baixados_e_tira_so_os_videos_dos_zips() {
        let pedido = "move os arquivos pra minha pasta de wallpapers animados e tira do zip os que estiverem.";
        assert!(!matches!(hand::pedido(pedido), Some(p) if !matches!(p, hand::Pedido::Tarefa(_))), "vira tarefa: {:?}", hand::pedido(pedido));
        let root = std::env::temp_dir().join(format!("ayla-zip-{}", store::id()));
        let core = Core::open(root.join("dados")).unwrap();
        let (dl, destino) = (root.join("Downloads"), root.join("Pictures/Wallpapers/Animated"));
        fs::create_dir_all(&dl).unwrap(); fs::create_dir_all(&destino).unwrap();
        fs::write(dl.join("goth.mp4"), b"video").unwrap();
        let zip = |nome: &str, entradas: &[(&str, &str)]| {
            let script = format!("import zipfile,sys\nz=zipfile.ZipFile(sys.argv[1],'w')\n{}z.close()", entradas.iter().map(|(n, c)| format!("z.writestr({n:?},{c:?})\n")).collect::<String>());
            assert!(std::process::Command::new("python3").arg("-c").arg(script).arg(dl.join(nome)).status().unwrap().success());
        };
        zip("com-video.zip", &[("pasta/nami.mp4", "v"), ("Read-Me.txt", "x")]);
        zip("so-mlw.zip", &[("mihawk.mlw", "MLW.VIDEO"), ("Read-Me.txt", "x")]);
        let arquivos = vec![dl.join("goth.mp4"), dl.join("com-video.zip"), dl.join("so-mlw.zip")];
        let folders = vec![root.clone()];
        let (_, texto) = mover_e_extrair(&core, &root, &arquivos, &destino, true, &folders).await.unwrap();
        assert!(destino.join("goth.mp4").is_file() && !dl.join("goth.mp4").exists(), "movido: {texto}");
        assert!(destino.join("nami.mp4").is_file() && !destino.join("Read-Me.txt").exists(), "o conteúdo, sem o leia-me: {texto}");
        assert!(destino.join("mihawk.mlw").is_file(), "faz o que foi pedido mesmo sem vídeo: {texto}");
        assert!(dl.join("com-video.zip").is_file() && dl.join("so-mlw.zip").is_file(), "os zips ficam");
        assert!(texto.contains(".mlw") && texto.contains("não toca no Linux"), "avisa: {texto}");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn espera_o_video_novo_terminar_de_baixar() {
        let pasta = std::env::temp_dir().join(format!("ayla-zen-dl-{}", store::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        std::fs::write(pasta.join("antigo.mp4"), b"x").unwrap();
        std::fs::write(pasta.join("nota.txt"), b"x").unwrap();
        let antes = videos_em(&pasta);
        assert_eq!(antes.len(), 1, "só vídeos");
        let token = CancellationToken::new();
        // Ainda baixando (o Zen grava `.part` ao lado): não conta.
        std::fs::write(pasta.join("novo.mp4"), b"abc").unwrap();
        std::fs::write(pasta.join("novo.mp4.part"), b"").unwrap();
        assert_eq!(esperar_download(&pasta, &antes, std::time::Duration::from_secs(3), &token).await, None);
        std::fs::remove_file(pasta.join("novo.mp4.part")).unwrap();
        assert_eq!(esperar_download(&pasta, &antes, std::time::Duration::from_secs(6), &token).await, Some(pasta.join("novo.mp4")));
        assert!(objetivo_da_aba("Nami One Piece Live Wallpaper").contains("MAIOR resolução"));
        let _ = std::fs::remove_dir_all(pasta);
    }

    /// Baixa de verdade uma página pública (sem conta, sem custo) para um banco temporário.
    #[tokio::test]
    #[ignore = "usa a internet: página pública do desktophut"]
    async fn baixa_o_video_inteiro_e_nao_a_previa() {
        let root = std::env::temp_dir().join(format!("ayla-abas-real-{}", store::id()));
        let core = Core::open(root.clone()).unwrap();
        let cliente = cliente_abas().unwrap();
        let url = "https://www.desktophut.com/cyberpunk-edgerunners-lucy-sunlit";
        let (nome, bytes) = baixar_aba(&core, &cliente, url, None).await.unwrap();
        assert!(bytes > 5_000_000, "veio a prévia (pequena): {bytes} bytes");
        assert!(core.store.lock().unwrap().media_files().unwrap().iter().any(|(f, ..)| f.name == nome && f.kind == files::Kind::Video), "tem que aparecer na Iris");
        // Numa pasta: o arquivo cai lá, e um segundo igual não sobrescreve o primeiro.
        let pasta = root.join("destino");
        std::fs::create_dir_all(&pasta).unwrap();
        let (um, _) = baixar_aba(&core, &cliente, url, Some(&pasta)).await.unwrap();
        let (dois, _) = baixar_aba(&core, &cliente, url, Some(&pasta)).await.unwrap();
        assert_eq!((um.as_str(), dois.as_str()), ("cyberpunk-edgerunners-lucy-sunlit.mp4", "cyberpunk-edgerunners-lucy-sunlit-1.mp4"));
        assert!(pasta.join(&um).metadata().unwrap().len() > 5_000_000);
        assert!(baixar_aba(&core, &cliente, "http://127.0.0.1/x.mp4", None).await.is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
