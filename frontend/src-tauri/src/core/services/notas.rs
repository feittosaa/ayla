//! Athena: árvore, leitura e gravação das notas, importação, lixeira, renomear, busca, Git e pastas protegidas.
use super::*;

/// Árvore da Athena: cada raiz com as pastas e as notas, e os cofres do Obsidian ainda não abertos.
#[tauri::command]
pub async fn athena_tree(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let roots = state.athena_roots(&prefs);
    let open: Vec<String> = prefs.vaults();
    let listed = tauri::async_runtime::spawn_blocking(move || {
        roots.into_iter().map(|root| {
            let (mut folders, mut notes, mut files) = if root.path.is_dir() { (athena::folders(&root.path), athena::list(&root.path), athena::attachments(&root.path)) } else { (Vec::new(), Vec::new(), Vec::new()) };
            let mut texts = if root.path.is_dir() { athena::texts(&root.path) } else { Vec::new() };
            let mut locks = Vec::new();
            for folder in athena_lock::protected_folders(&root.path) {
                let dir = root.path.join(&folder);
                let session = athena_lock::session(&dir);
                locks.push(json!({"folder": folder, "unlocked": session.is_some(), "since": session.as_ref().map(|s| s.1), "recovery": athena_lock::has_recovery(&athena_lock::Target::Folder(dir.clone()))}));
                // Desbloqueada: o conteúdo aparece na árvore da Athena (e só nela).
                let Some((key, _)) = session else { continue };
                for entry in athena_lock::entries(&dir, &key) {
                    let path = format!("{folder}/{}", entry.path);
                    let title = std::path::Path::new(&entry.path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let note = athena::Note { path: path.clone(), title, modified: entry.modified, bytes: entry.bytes };
                    if entry.kind == "folder" {
                        folders.push(path);
                    } else if path.to_lowercase().ends_with(".md") {
                        notes.push(note);
                    } else if athena::is_txt(std::path::Path::new(&path)) {
                        texts.push(note);
                    } else if athena::attachment_mime(std::path::Path::new(&path)).is_some() {
                        files.push(note);
                    }
                }
            }
            // Arquivos protegidos sozinhos: aparecem com o nome e um cadeado; abertos, como notas.
            let files_locked: Vec<Value> = athena_lock::protected_files(&root.path).into_iter().filter_map(|path| {
                let target = athena_lock::protected_file_of(&root.path, &path)?;
                let session = athena_lock::session(target.path());
                Some(json!({"path": path, "unlocked": session.is_some(), "since": session.map(|s| s.1), "recovery": athena_lock::has_recovery(&target)}))
            }).collect();
            json!({
                "lockedFiles": files_locked,
                "id": root.id, "kind": root.kind, "name": root.name, "path": root.path.to_string_lossy(), "available": root.available,
                "obsidian": root.path.join(".obsidian").is_dir(), "git": athena_git::is_repo(&root.path),
                "folders": folders, "notes": notes, "files": files, "texts": texts, "protected": locks, "bannerHeight": athena::make_md_banner_height(&root.path),
            })
        }).collect::<Vec<_>>()
    }).await.map_err(|_| "Falha ao ler as notas")?;
    let suggested: Vec<String> = athena::obsidian_vaults().into_iter().filter(|v| !open.contains(v)).collect();
    Ok(json!({"roots": listed, "suggested": suggested, "git_enabled": prefs.athena_git}))
}

/// Abre um cofre na Athena (pasta existente, ex.: do Obsidian).
#[tauri::command]
pub fn athena_add_vault(state: tauri::State<'_, Core>, path: String) -> Result<(), String> {
    let folder = PathBuf::from(&path);
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("Escolha uma pasta que exista neste computador".into());
    }
    if folder.starts_with(&state.root) {
        return Err("Essa pasta já é da Ayla".into());
    }
    let mut prefs = state.prefs()?;
    let mut vaults = prefs.vaults();
    if !vaults.contains(&path) {
        vaults.push(path);
    }
    prefs.athena_vaults = vaults;
    prefs.athena_folder.clear();
    state.preferences.lock().map_err(|_| "Configuração ocupada")?.save(&prefs).map_err(|_| "Não foi possível salvar o cofre".into())
}

/// Tira o cofre da Athena (os arquivos continuam onde estão).
#[tauri::command]
pub fn athena_remove_vault(state: tauri::State<'_, Core>, path: String) -> Result<(), String> {
    let mut prefs = state.prefs()?;
    prefs.athena_vaults = prefs.vaults().into_iter().filter(|v| *v != path).collect();
    prefs.athena_folder.clear();
    state.preferences.lock().map_err(|_| "Configuração ocupada")?.save(&prefs).map_err(|_| "Não foi possível salvar".into())
}

/// Escolher uma pasta (para abrir como cofre). Só devolve o caminho.
#[tauri::command]
pub async fn athena_pick_folder(app: tauri::AppHandle) -> Result<Option<String>, String> {
    Ok(crate::seletor::um(&app, crate::seletor::Pedido::pasta()).await?.map(|p| p.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn athena_read(state: tauri::State<'_, Core>, root: String, path: String) -> Result<Value, String> {
    if let Some(dir) = external_text(&state, &root, &path)? {
        let (content, modified) = athena::read(&dir, &path)?;
        return Ok(json!({"content": content, "modified": modified}));
    }
    let dir = state.athena_path(&state.prefs()?, &root)?;
    if let Some(opened) = open_file(&dir, &path) {
        let (target, key) = opened?;
        let bytes = tauri::async_runtime::spawn_blocking(move || athena_lock::file_read(&target, &key).map(|b| (b, athena_lock::file_version(&target))))
            .await.map_err(|_| "Falha ao ler a nota")??;
        return Ok(json!({"content": String::from_utf8_lossy(&bytes.0), "modified": bytes.1}));
    }
    if let Some(place) = protected(&dir, &path) {
        let key = unlocked(&place)?;
        let (bytes, entry) = tauri::async_runtime::spawn_blocking(move || athena_lock::read(&place.dir, &key, &place.inner))
            .await.map_err(|_| "Falha ao ler a nota")??;
        return Ok(json!({"content": String::from_utf8_lossy(&bytes), "modified": entry.stamp()}));
    }
    let (content, modified) = athena::read(&dir, &path)?;
    Ok(json!({"content": content, "modified": modified}))
}

/// Grava a nota; recusa se ela mudou fora da Ayla desde `expected`. Devolve a nova data.
#[tauri::command]
pub async fn athena_write(window: tauri::WebviewWindow, state: tauri::State<'_, Core>, root: String, path: String, content: String, expected: Option<i64>) -> Result<i64, String> {
    use tauri::Emitter;
    let modified = athena_write_to(&state, &root, &path, content, expected).await?;
    // A mesma nota pode estar aberta na Athena da Ayla e na Athena separada: a outra janela relê.
    let _ = window.emit("note-saved", json!({"root": root, "path": path, "modified": modified, "from": window.label()}));
    Ok(modified)
}
pub(super) async fn athena_write_to(state: &Core, root: &str, path: &str, content: String, expected: Option<i64>) -> Result<i64, String> {
    let (root, path) = (root.to_string(), path.to_string());
    if let Some(dir) = external_text(state, &root, &path)? {
        return athena::write(&dir, &path, &content, expected);
    }
    let dir = state.athena_path(&state.prefs()?, &root)?;
    if let Some(opened) = open_file(&dir, &path) {
        let (target, key) = opened?;
        return tauri::async_runtime::spawn_blocking(move || athena_lock::file_write(&target, &key, content.as_bytes(), expected))
            .await.map_err(|_| "Falha ao salvar a nota")?;
    }
    if let Some(place) = protected(&dir, &path) {
        let key = unlocked(&place)?;
        protected_note(&place.inner)?;
        return tauri::async_runtime::spawn_blocking(move || athena_lock::write(&place.dir, &key, &place.inner, content.as_bytes(), expected).map(|e| e.stamp()))
            .await.map_err(|_| "Falha ao salvar a nota")?;
    }
    athena::write(&dir, &path, &content, expected)
}

#[tauri::command]
pub async fn athena_paste_image(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String, before: String, after: String, expected: i64, data: String) -> Result<Value, String> {
    use tauri::Emitter;
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        if data.len() > (athena::MAX_ATTACHMENT as usize).div_ceil(3) * 4 {
            return Err("A imagem passa de 15 MB".into());
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "Imagem inválida")?;
        if let Some(place) = protected(&dir, &path) {
            return protected_paste(&place, &before, &after, expected, &bytes);
        }
        athena::paste_image(&dir, &path, &before, &after, expected, &bytes)
    }).await.map_err(|_| "Falha ao colar a imagem")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(json!({"embed": result.0, "modified": result.1}))
}

#[tauri::command]
pub async fn athena_set_banner(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String, content: String, expected: i64, image: String) -> Result<Value, String> {
    use tauri::Emitter;
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let (content, modified) = tauri::async_runtime::spawn_blocking(move || match protected(&dir, &path) {
        Some(place) => protected_banner(&dir, &place, &content, expected, &image),
        None => athena::set_banner(&dir, &path, &content, expected, &image),
    })
        .await.map_err(|_| "Falha ao definir o banner")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(json!({"content": content, "modified": modified}))
}

/// Nota citada com clareza no pedido: título, começo, onde fica (pasta e vizinhas) e se o pedido
/// cita o nome e a pasta juntos (aí não há o que desempatar).
pub(in crate::core) struct NotaCitada { pub titulo: String, pub caminho: String, pub inicio: String, pub contexto: String, pub certa: bool }

/// Notas indexadas das raízes como candidatas (título, apelidos, pastas) e o primeiro trecho de
/// cada uma. Um cofre citado pelo nome ("as ideias do antaris"), no pedido ou na conversa recente,
/// deixa só as notas dele.
/// Também devolve as raízes citadas pelo nome (duas ou mais: "compara os deuses do X com as religiões do Y").
pub(super) fn candidatas_das_notas(db: &store::Store, roots: &[(String, String)], pedido: &str, recente: &str) -> (Vec<crate::core::recuperacao::Candidata>, Vec<i64>, Vec<usize>) {
    use crate::core::recuperacao::{apelidos, palavras, Candidata};
    let citada = |texto: &str| -> Vec<usize> {
        let ditas = palavras(texto);
        roots.iter().enumerate().filter(|(_, (_, nome))| {
            let nome = palavras(nome);
            !nome.is_empty() && nome.iter().any(|n| n.len() >= 5 && ditas.iter().any(|d| d == n || (d.len() >= 5 && n.starts_with(d.as_str()))))
        }).map(|(i, _)| i).collect()
    };
    let mut so = citada(pedido);
    if so.is_empty() { so = citada(recente); }
    let (mut candidatas, mut primeiro) = (Vec::new(), Vec::new());
    for (i, (key, _)) in roots.iter().enumerate() {
        if so.len() == 1 && so[0] != i { continue; }
        for (nota, trecho, texto) in db.note_first_chunks(key).unwrap_or_default() {
            let relativo = nota.strip_prefix(key.as_str()).unwrap_or(&nota).to_string();
            let arquivo = relativo.rsplit('/').next().unwrap_or(&relativo);
            let titulo = arquivo.rsplit_once('.').map_or(arquivo, |(t, _)| t).to_string();
            let pastas = relativo.split('/').rev().skip(1).map(str::to_string).collect();
            candidatas.push(Candidata { nota, raiz: i, titulo, apelidos: apelidos(&texto), pastas });
            primeiro.push(trecho);
        }
    }
    (candidatas, primeiro, so)
}

/// Citação de cada candidata: o pedido vale inteiro; a conversa recente ("e as armas dele?" depois
/// de falar do Barth) e as palavras-chave do entendimento (que o modelo pode inventar), pela metade.
pub(super) fn citacoes_do_pedido(db: &store::Store, candidatas: &[crate::core::recuperacao::Candidata], pedido: &str, recente: &str, busca: &str) -> Vec<f64> {
    use crate::core::recuperacao::citacoes;
    // O mais favorável de dois sinais: palavra rara no texto das notas, ou escrita como nome.
    let corpo = |w: &str| {
        let rara = 1.0 - (db.note_word_fraction(w) / 0.05).min(1.0) * 0.67;
        rara.max(crate::core::recuperacao::peso_de_nome(crate::core::recuperacao::proporcao_maiuscula(&db.note_texts_with_word(w, 60), w)))
    };
    let agora = citacoes(pedido, candidatas, &corpo);
    let metade = |texto: &str| if texto.trim().is_empty() || texto.trim() == pedido.trim() { vec![0.0; candidatas.len()] } else { citacoes(texto, candidatas, &corpo) };
    let (antes, chave) = (metade(recente), metade(busca));
    agora.into_iter().zip(antes).zip(chave).map(|((a, b), c)| a.max(b * 0.5).max(c * 0.5)).collect()
}

/// Miniatura (JPEG em data URL) de uma imagem de fora da Athena, para a revisão da importação.
pub(super) fn import_thumb(cache: &std::path::Path, source: &std::path::Path) -> Option<String> {
    let thumb = media::thumbnail(cache, source, false)?;
    fs::read(thumb).ok().map(|bytes| format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Até quantas imagens ganham miniatura na revisão (as outras aparecem com o ícone).
pub(super) const IMPORT_THUMBS: usize = 60;

/// Primeiro passo da importação: escolhe arquivos ou uma pasta e devolve o que entraria (nome,
/// tipo, tamanho, miniatura), sem copiar nada. A cópia só acontece em `athena_import`, depois da
/// confirmação na revisão.
#[tauri::command]
pub async fn athena_import_pick(app: tauri::AppHandle, state: tauri::State<'_, Core>, whole_folder: bool, images: bool) -> Result<Value, String> {
    let pedido = if whole_folder { crate::seletor::Pedido::pasta() }
        else if images { crate::seletor::Pedido::arquivos().titulo("Importar imagens").filtro("Imagens", &["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "svg", "avif"]) }
        else { crate::seletor::Pedido::arquivos().filtro("Notas, imagens, PDFs e vídeos", &["md", "txt", "png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "svg", "avif", "pdf", "mp4", "m4v", "webm", "mov", "ogv", "mkv"]) };
    let chosen: Vec<PathBuf> = crate::seletor::escolher(&app, pedido).await?;
    if chosen.is_empty() {
        return Ok(json!({"cancelled": true}));
    }
    let cache = thumbnails(&state);
    tauri::async_runtime::spawn_blocking(move || {
        let (notes, mut skipped) = athena::collect_imports(&chosen);
        let (files, big) = athena::collect_files(&chosen);
        skipped += big;
        let mut items: Vec<Value> = notes.iter().map(|(relative, content)| json!({"name": format!("{relative}.md"), "kind": "note", "size": content.len()})).collect();
        let mut thumbs = 0;
        for (relative, source) in &files {
            let mime = athena::attachment_mime(source).unwrap_or_default();
            let kind = if mime.starts_with("image/") { "image" } else if mime == "application/pdf" { "pdf" } else { "video" };
            let thumb = if kind == "image" && thumbs < IMPORT_THUMBS { thumbs += 1; import_thumb(&cache, source) } else { None };
            items.push(json!({"name": relative, "kind": kind, "size": fs::metadata(source).map(|m| m.len()).unwrap_or(0), "thumb": thumb}));
        }
        json!({"paths": chosen, "items": items, "skipped": skipped})
    }).await.map_err(|_| "Falha ao ler os arquivos escolhidos".into())
}

/// Importa para a pasta da raiz o que foi escolhido e revisado em `athena_import_pick`: notas
/// `.txt`/`.md` (viram `.md`), imagens, PDFs e vídeos, com as subpastas. Os originais ficam onde estão.
#[tauri::command]
pub async fn athena_import(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, folder: String, paths: Vec<String>) -> Result<Value, String> {
    use tauri::Emitter;
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let chosen: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| p.is_absolute()).collect();
    if chosen.is_empty() {
        return Err("Nada para importar".into());
    }
    let (imported, skipped) = tauri::async_runtime::spawn_blocking(move || {
        let (notes, mut skipped) = athena::collect_imports(&chosen);
        // Imagens, PDFs e vídeos vão como estão, ao lado das notas (como no Obsidian).
        let (files, big) = athena::collect_files(&chosen);
        skipped += big;
        let imported = match protected(&dir, &folder) {
            None => athena::import_into(&dir, &folder, &notes)? + athena::import_files(&dir, &folder, &files)?,
            Some(place) => {
                let key = unlocked(&place)?;
                let mut taken: std::collections::HashSet<String> = athena_lock::entries(&place.dir, &key).into_iter().map(|e| e.path.to_lowercase()).collect();
                for (relative, content) in &notes {
                    let base = if place.inner.is_empty() { relative.clone() } else { format!("{}/{relative}", place.inner) };
                    let mut target = format!("{base}.md");
                    let mut n = 2;
                    while taken.contains(&target.to_lowercase()) {
                        target = format!("{base} {n}.md");
                        n += 1;
                    }
                    athena_lock::write(&place.dir, &key, &target, content.as_bytes(), None)?;
                    taken.insert(target.to_lowercase());
                }
                // Pasta protegida: os anexos entram cifrados (até 15 MB cada, lidos inteiros).
                let mut copied = 0;
                for (relative, source) in &files {
                    let Ok(bytes) = fs::metadata(source).ok().filter(|m| m.len() <= athena::MAX_ATTACHMENT).ok_or(()).and_then(|_| fs::read(source).map_err(|_| ())) else { skipped += 1; continue };
                    let base = if place.inner.is_empty() { relative.clone() } else { format!("{}/{relative}", place.inner) };
                    let (stem, ext) = base.rsplit_once('.').map_or((base.clone(), String::new()), |(s, e)| (s.to_string(), e.to_string()));
                    let mut target = base.clone();
                    let mut n = 2;
                    while taken.contains(&target.to_lowercase()) { target = format!("{stem} {n}.{ext}"); n += 1; }
                    athena_lock::write(&place.dir, &key, &target, &bytes, None)?;
                    taken.insert(target.to_lowercase());
                    copied += 1;
                }
                notes.len() + copied
            }
        };
        Ok::<_, String>((imported, skipped))
    }).await.map_err(|_| "Falha ao importar")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(json!({"imported": imported, "skipped": skipped}))
}

// ---- Biblioteca da Athena (livros e mangás) ----

/// Fonte da Biblioteca: a pasta de importados da Ayla ou uma pasta conectada (lida no lugar).
pub(super) struct LibrarySource {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) imported: bool,
}

impl Core {
    pub(super) fn library_sources(&self, prefs: &Preferences) -> Vec<LibrarySource> {
        use sha2::{Digest, Sha256};
        let mut out = vec![LibrarySource { id: "ayla".into(), name: "Importados".into(), path: self.root.join(library::IMPORTED), imported: true }];
        for folder in &prefs.library_folders {
            let digest = format!("{:x}", Sha256::digest(folder.as_os_str().as_encoded_bytes()));
            let name = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| folder.to_string_lossy().to_string());
            out.push(LibrarySource { id: format!("pasta:{}", &digest[..16]), name, path: folder.clone(), imported: false });
        }
        out
    }
    pub(super) fn reading_file(&self) -> PathBuf {
        self.root.join("leitura.json")
    }
}

/// Nota nova numa pasta da raiz (vazia = raiz).
#[tauri::command]
pub async fn athena_create(state: tauri::State<'_, Core>, root: String, folder: Option<String>, title: String, empty: Option<bool>) -> Result<String, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let title = athena::file_name(&title);
    // Nota nova pelo botão: vazia, como no Obsidian (o título é o nome do arquivo).
    let content = if empty.unwrap_or(false) { String::new() } else { format!("# {title}\n\n") };
    let folder = folder.unwrap_or_default();
    if let Some(place) = protected(&dir, &folder) {
        let key = unlocked(&place)?;
        let taken: Vec<String> = athena_lock::entries(&place.dir, &key).into_iter().map(|e| e.path.to_lowercase()).collect();
        let inside = |name: &str| if place.inner.is_empty() { name.to_string() } else { format!("{}/{name}", place.inner) };
        let mut inner = inside(&format!("{title}.md"));
        let mut n = 2;
        while taken.contains(&inner.to_lowercase()) {
            inner = inside(&format!("{title} {n}.md"));
            n += 1;
        }
        athena_lock::write(&place.dir, &key, &inner, content.as_bytes(), None)?;
        return Ok(format!("{}/{inner}", place.folder));
    }
    athena::create_in(&dir, &folder, &title, &content)
}

#[tauri::command]
pub async fn athena_mkdir(state: tauri::State<'_, Core>, root: String, parent: Option<String>, name: String) -> Result<String, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let parent = parent.unwrap_or_default();
    if let Some(place) = protected(&dir, &parent) {
        let key = unlocked(&place)?;
        let name = athena::file_name(&name);
        let inner = if place.inner.is_empty() { name } else { format!("{}/{name}", place.inner) };
        athena_lock::add_folder(&place.dir, &key, &inner)?;
        return Ok(format!("{}/{inner}", place.folder));
    }
    athena::mkdir(&dir, &parent, &name)
}

/// Nota de hoje (AAAA-MM-DD.md) na raiz indicada, criada se ainda não existir.
#[tauri::command]
pub async fn athena_daily(state: tauri::State<'_, Core>, root: String, date: Option<String>) -> Result<String, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    // Sem data, a de hoje; o calendário pede a nota de qualquer dia.
    let day = match date {
        Some(text) => chrono::NaiveDate::parse_from_str(&text, "%Y-%m-%d").map_err(|_| "Data inválida")?,
        None => reminders::now_local().date(),
    };
    athena::daily(&dir, day)
}

/// Move a nota para a lixeira da raiz (`.trash`).
#[tauri::command]
pub async fn athena_trash(state: tauri::State<'_, Core>, root: String, path: String) -> Result<(), String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    if let Some(opened) = open_file(&dir, &path) {
        // Aberto com a senha, vai para a lixeira ainda cifrado.
        let (target, _) = opened?;
        return trash_protected_file(&dir, &target);
    }
    if let Some(place) = protected(&dir, &path) {
        let key = unlocked(&place)?;
        return athena_lock::trash(&place.dir, &key, &place.inner, &dir.join(".trash"));
    }
    athena::trash(&dir, &path)
}

/// Renomeia ou move a nota (caminho novo, com pastas) e atualiza os links das outras notas.
#[tauri::command]
pub async fn athena_rename(state: tauri::State<'_, Core>, root: String, path: String, to: String) -> Result<Value, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let to = if to.to_lowercase().ends_with(".md") { to } else { format!("{to}.md") };
    if let Some(opened) = open_file(&dir, &path) {
        let (target, key) = opened?;
        let new = move_protected_text(&dir, &target, key, &to)?;
        return Ok(json!({"path": new, "relinked": 0}));
    }
    if athena_lock::protected_file_of(&dir, &to).is_some() {
        return Err("Já existe uma nota protegida com esse nome nessa pasta".into());
    }
    if protected(&dir, &path).is_some() || protected(&dir, &to).is_some() {
        let name = std::path::Path::new(&to).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if athena::file_name(&name) != name {
            return Err("O nome não pode ter / \\ : * ? \" < > | # ^ [ ]".into());
        }
        let new = tauri::async_runtime::spawn_blocking(move || move_across(&dir, &path, &to)).await.map_err(|_| "Falha ao renomear")??;
        return Ok(json!({"path": new, "relinked": 0}));
    }
    let (new, changed) = tauri::async_runtime::spawn_blocking(move || athena::rename_note(&dir, &path, &to)).await.map_err(|_| "Falha ao renomear")??;
    Ok(json!({"path": new, "relinked": changed}))
}

pub(super) fn move_protected_text(dir: &std::path::Path, target: &athena_lock::Target, key: athena_lock::Key, to: &str) -> Result<String, String> {
    let new = athena::safe_text(to).ok_or("Nome ou pasta inválidos")?;
    let name = new.file_stem().map(|stem| stem.to_string_lossy()).unwrap_or_default();
    if athena::file_name(&name) != name || protected(dir, to).is_some() {
        return Err("Nome ou pasta inválidos para um arquivo protegido".into());
    }
    let destination = dir.join(format!("{}{}", new.display(), athena_lock::FILE_SUFFIX));
    if destination.exists() || dir.join(&new).exists() {
        return Err("Já existe um arquivo com esse nome nessa pasta".into());
    }
    if let Some(parent) = destination.parent() { fs::create_dir_all(parent).map_err(|_| "Não foi possível criar a pasta")?; }
    fs::rename(target.path(), &destination).map_err(|_| "Não foi possível mover o arquivo protegido")?;
    athena_lock::end_session(target.path());
    athena_lock::start_session(&destination, key);
    Ok(to.to_string())
}

/// Renomeia ou move uma pasta e atualiza os links das notas dela.
#[tauri::command]
pub async fn athena_rename_folder(state: tauri::State<'_, Core>, root: String, path: String, to: String) -> Result<Value, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let (from_place, to_place) = (protected(&dir, &path), protected(&dir, &to));
    match (&from_place, &to_place) {
        // A própria pasta protegida muda de nome ou de lugar: os arquivos cifrados vão junto.
        (Some(place), None) if place.inner.is_empty() => {
            let session = athena_lock::session(&place.dir).ok_or("Pasta protegida: digite a senha na Athena para abri-la")?;
            let old = place.dir.clone();
            let (new, changed) = tauri::async_runtime::spawn_blocking(move || athena::rename_folder(&dir, &path, &to)).await.map_err(|_| "Falha ao renomear")??;
            athena_lock::end_session(&old);
            athena_lock::start_session(&state.athena_path(&state.prefs()?, &root)?.join(&new), session.0);
            return Ok(json!({"path": new, "relinked": changed}));
        }
        (Some(from), Some(target)) if from.dir == target.dir && !from.inner.is_empty() && !target.inner.is_empty() => {
            let key = unlocked(from)?;
            athena_lock::rename(&from.dir, &key, &from.inner, &target.inner)?;
            return Ok(json!({"path": to, "relinked": 0}));
        }
        (None, None) => {}
        _ => return Err("Pastas inteiras ainda não entram nem saem de uma pasta protegida; mova as notas".into()),
    }
    let (new, changed) = tauri::async_runtime::spawn_blocking(move || athena::rename_folder(&dir, &path, &to)).await.map_err(|_| "Falha ao renomear")??;
    Ok(json!({"path": new, "relinked": changed}))
}

/// Tags e conexões das notas, extraídas na mesma passagem pelos arquivos.
#[tauri::command]
pub async fn athena_overview(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let roots: Vec<AthenaRoot> = state.athena_roots(&state.prefs()?).into_iter().filter(|r| r.path.is_dir()).collect();
    tauri::async_runtime::spawn_blocking(move || athena_overview_for(roots))
        .await.map_err(|_| "Falha ao ler as conexões das notas".into())
}

pub(super) fn athena_overview_for(roots: Vec<AthenaRoot>) -> Value {
    use std::collections::{BTreeSet, HashMap};
    let mut nodes = Vec::new();
    let mut edges = BTreeSet::new();
    for root in roots {
        let mut notes = athena::list(&root.path);
        notes.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let base = nodes.len();
        let mut paths = HashMap::<String, usize>::new();
        for (index, note) in notes.iter().enumerate() {
            nodes.push(json!({"root": root.id, "rootName": root.name, "path": note.path, "title": note.title}));
            let path = note.path.to_lowercase();
            let path = path.trim_end_matches(".md");
            for suffix in std::iter::once(path).chain(path.match_indices('/').map(|(i, _)| &path[i + 1..])) {
                paths.entry(suffix.to_owned()).and_modify(|other| {
                    let previous = &notes[*other];
                    if note.path.len() < previous.path.len()
                        || (note.path.len() == previous.path.len() && note.modified > previous.modified) {
                        *other = index;
                    }
                }).or_insert(index);
            }
        }
        for (index, note) in notes.iter().enumerate() {
            let Ok((text, _)) = athena::read(&root.path, &note.path) else { continue };
            let aliases = athena::aliases(&text);
            if !aliases.is_empty() { nodes[base + index]["aliases"] = json!(aliases); }
            for target in athena::graph_targets(&text) {
                let target = target.to_lowercase();
                if let Some(&other) = paths.get(target.trim_end_matches(".md")).filter(|&&other| other != index) {
                    edges.insert([base + index.min(other), base + index.max(other)]);
                }
            }
        }
    }
    json!({"graph": {"nodes": nodes, "edges": edges}})
}

/// Imagem anexada a uma nota (![[foto.png]]), procurada pelo nome na raiz, como data URL.
#[tauri::command]
pub async fn athena_attachment(state: tauri::State<'_, Core>, root: String, target: String) -> Result<Option<String>, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = athena::find_attachment(&dir, &target) else { return Ok(None) };
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !athena::ATTACHMENT_IMAGES.contains(&extension.as_str()) {
            return Ok(None);
        }
        if fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX) > athena::MAX_ATTACHMENT {
            return Err("Imagem grande demais para mostrar".to_string());
        }
        let bytes = fs::read(&path).map_err(|_| "Não foi possível ler o anexo".to_string())?;
        let mime = match extension.as_str() { "jpg" | "jpeg" | "jfif" => "image/jpeg", "svg" => "image/svg+xml", "gif" => "image/gif", "webp" => "image/webp", "bmp" => "image/bmp", "avif" => "image/avif", _ => "image/png" };
        Ok(Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))))
    }).await.map_err(|_| "Falha ao ler o anexo".to_string())?
}

/// Notas da mesma raiz que têm link `[[…]]` para esta (como os backlinks do Obsidian).
#[tauri::command]
pub async fn athena_backlinks(state: tauri::State<'_, Core>, root: String, path: String) -> Result<Vec<Value>, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let key = state.sync_notes(&dir).await?;
    let rows = state.store.lock().map_err(|_| "Dados ocupados")?.notes_with_links(&key).map_err(|_| "Falha ao consultar notas")?;
    let mut out: Vec<Value> = Vec::new();
    for (note, text) in rows {
        let relative = note.trim_start_matches(&key).to_string();
        if relative == path || out.iter().any(|v| v["path"] == relative) {
            continue;
        }
        if athena::wiki_targets(&text).iter().any(|t| athena::links_to(t, &path)) {
            let title = relative.rsplit('/').next().unwrap_or(&relative).trim_end_matches(".md").to_string();
            out.push(json!({"path": relative, "title": title}));
        }
    }
    Ok(out)
}

/// Busca por palavras em todas as raízes: raiz, caminho, título e trecho com destaque.
#[tauri::command]
pub async fn athena_search(state: tauri::State<'_, Core>, query: String) -> Result<Vec<Value>, String> {
    let prefs = state.prefs()?;
    let lower = query.trim().to_lowercase();
    let fts = memory::fts_query(&query).or_else(|| (lower.chars().count() >= 2).then(|| format!("\"{}\"*", lower.replace('"', ""))));
    let mut out: Vec<Value> = Vec::new();
    for root in state.athena_roots(&prefs).into_iter().filter(|r| r.path.is_dir()) {
        let key = state.sync_notes(&root.path).await?;
        let dir = root.path.clone();
        let notes = tauri::async_runtime::spawn_blocking(move || athena::list(&dir)).await.unwrap_or_default();
        for note in notes.iter().filter(|n| !lower.is_empty() && n.title.to_lowercase().contains(&lower)) {
            out.push(json!({"root": root.id, "rootName": root.name, "path": note.path, "title": note.title, "snippet": ""}));
        }
        if let Some(fts) = &fts {
            for (note, snippet) in state.store.lock().map_err(|_| "Dados ocupados")?.search_notes(fts, &key, 20).unwrap_or_default() {
                let path = note.trim_start_matches(&key).to_string();
                if out.iter().any(|v| v["root"] == root.id && v["path"] == path) {
                    continue;
                }
                let title = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md").to_string();
                out.push(json!({"root": root.id, "rootName": root.name, "path": path, "title": title, "snippet": snippet}));
            }
        }
    }
    Ok(out)
}

/// Última sincronização com Git por raiz (segundos Unix e resultado), mostrada na Athena.
pub(super) static ATHENA_SYNC: Mutex<Option<HashMap<String, (i64, athena_git::Outcome)>>> = Mutex::new(None);
pub(super) fn last_sync(root: &str) -> Option<(i64, athena_git::Outcome)> {
    ATHENA_SYNC.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(root).cloned()))
}
pub(super) fn record_sync(root: &str, outcome: athena_git::Outcome) {
    if let Ok(mut map) = ATHENA_SYNC.lock() {
        map.get_or_insert_with(HashMap::new).insert(root.to_string(), (store::now(), outcome));
    }
}

#[tauri::command]
pub async fn athena_git_status(state: tauri::State<'_, Core>, root: String) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let dir = state.athena_path(&prefs, &root)?;
    let status = tauri::async_runtime::spawn_blocking(move || athena_git::status(&dir)).await.map_err(|_| "Falha ao consultar o Git")?;
    let last = last_sync(&root);
    Ok(json!({"enabled": prefs.athena_git, "status": status, "obsidian": athena_git::obsidian_running(), "last": last.map(|(at, outcome)| json!({"at": at, "outcome": outcome}))}))
}

/// O arquivo alterado no último commit e agora, para a aba de alterações.
#[tauri::command]
pub async fn athena_git_diff(state: tauri::State<'_, Core>, root: String, path: String) -> Result<athena_git::Versions, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    tauri::async_runtime::spawn_blocking(move || athena_git::versions(&dir, &path)).await.map_err(|_| "Falha ao consultar o Git")?
}

/// Desfaz as alterações sem commit de um arquivo; a versão de agora fica na lixeira da raiz.
#[tauri::command]
pub async fn athena_git_discard(state: tauri::State<'_, Core>, root: String, path: String) -> Result<(), String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    tauri::async_runtime::spawn_blocking(move || athena_git::discard(&dir, &path)).await.map_err(|_| "Falha ao desfazer")?
}

/// Sincronizar agora (commit, puxar e enviar, conforme o obsidian-git do cofre).
#[tauri::command]
pub async fn athena_git_sync(state: tauri::State<'_, Core>, root: String) -> Result<athena_git::Outcome, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let settings = athena_git::settings(&dir);
        athena_git::sync(&dir, &settings, reminders::now_local())
    }).await.map_err(|_| "Falha ao sincronizar")??;
    record_sync(&root, outcome.clone());
    Ok(outcome)
}

/// Sincronização automática no intervalo do obsidian-git (0: só manual) e "puxar ao abrir", para
/// cada raiz que for repositório. Não roda com o Obsidian aberto: lá o próprio plugin cuida disso.
pub async fn athena_git_tick(app: &tauri::AppHandle, boot: bool) {
    use tauri::{Emitter, Manager};
    let Some(state) = app.try_state::<Core>() else { return };
    let Ok(prefs) = state.prefs() else { return };
    if !prefs.athena_git || athena_git::obsidian_running() {
        return;
    }
    for root in state.athena_roots(&prefs) {
        if !athena_git::is_repo(&root.path) {
            continue;
        }
        let settings = athena_git::settings(&root.path);
        if boot && settings.pull_on_open {
            let (dir, s) = (root.path.clone(), settings.clone());
            let _ = tauri::async_runtime::spawn_blocking(move || athena_git::pull(&dir, &s)).await;
            let _ = app.emit("notes-updated", json!({}));
        }
        if settings.interval == 0 {
            continue;
        }
        match last_sync(&root.id) {
            None => record_sync(&root.id, athena_git::Outcome { message: "Aguardando o intervalo do obsidian-git.".into(), ..Default::default() }),
            Some((at, _)) if store::now() - at >= settings.interval as i64 * 60 => {
                let dir = root.path.clone();
                if let Ok(Ok(outcome)) = tauri::async_runtime::spawn_blocking(move || athena_git::sync(&dir, &settings, reminders::now_local())).await {
                    record_sync(&root.id, outcome);
                    let _ = app.emit("notes-updated", json!({}));
                }
            }
            _ => {}
        }
    }
}

/// Apaga uma pasta da raiz: vai inteira para a lixeira (`.trash`), nada some de vez.
#[tauri::command]
pub fn athena_trash_folder(state: tauri::State<'_, Core>, root: String, path: String) -> Result<(), String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    trash_folder_in(&dir, &path)
}

/// Apagar pasta: uma pasta protegida só sai (inteira ou em parte) aberta com a senha; uma pasta
/// comum com uma protegida dentro não sai.
pub(super) fn trash_folder_in(dir: &std::path::Path, path: &str) -> Result<(), String> {
    if let Some(place) = protected(dir, path) {
        let key = unlocked(&place)?;
        if place.inner.is_empty() {
            // A pasta inteira vai para a lixeira ainda cifrada, com a proteção junto.
            athena::trash_folder(dir, path)?;
            athena_lock::end_session(&place.dir);
            return Ok(());
        }
        return athena_lock::trash(&place.dir, &key, &place.inner, &dir.join(".trash"));
    }
    if let Some(item) = locked_inside(&dir.join(path)) {
        return Err(format!("Esta pasta tem \"{item}\", protegido e bloqueado; abra-o com a senha antes de apagar a pasta"));
    }
    athena::trash_folder(dir, path)
}

/// Primeira pasta ou arquivo protegido e bloqueado dentro da pasta, se houver.
pub(super) fn locked_inside(dir: &std::path::Path) -> Option<String> {
    athena_lock::protected_folders(dir).into_iter().find(|folder| athena_lock::session(&dir.join(folder)).is_none())
        .or_else(|| athena_lock::protected_files(dir).into_iter()
            .find(|file| athena_lock::protected_file_of(dir, file).is_some_and(|t| athena_lock::session(t.path()).is_none())))
}

// ---- Pastas protegidas da Athena ----

/// Caminho dentro de uma pasta protegida: a pasta (no disco e relativa à raiz) e o caminho interno.
pub(super) struct Protected {
    pub(super) dir: PathBuf,
    pub(super) folder: String,
    pub(super) inner: String,
}

pub(super) fn protected(root: &std::path::Path, path: &str) -> Option<Protected> {
    let folder = athena_lock::protected_folder_of(root, path)?;
    let inner = path.trim_matches('/').strip_prefix(&folder).unwrap_or("").trim_start_matches('/').to_string();
    Some(Protected { dir: root.join(&folder), folder, inner })
}

pub(super) fn unlocked(place: &Protected) -> Result<athena_lock::Key, String> {
    athena_lock::session(&place.dir).map(|(key, _)| key).ok_or_else(|| "Pasta protegida: digite a senha na Athena para abri-la".into())
}

pub(super) fn protected_note(inner: &str) -> Result<(), String> {
    let lower = inner.to_lowercase();
    if lower.ends_with(".md") || lower.ends_with(".txt") { Ok(()) } else { Err("Nota inválida".into()) }
}

/// Imagem colada numa nota protegida: fica cifrada na mesma pasta, em `Imagens/<nota>/`.
pub(super) fn protected_paste(place: &Protected, before: &str, after: &str, expected: i64, bytes: &[u8]) -> Result<(String, i64), String> {
    let key = unlocked(place)?;
    protected_note(&place.inner)?;
    if bytes.len() as u64 > athena::MAX_ATTACHMENT {
        return Err("A imagem passa de 15 MB".into());
    }
    let extension = athena::image_extension(bytes).ok_or("Formato de imagem incompatível")?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Não foi possível gerar o nome da imagem")?;
    let name = format!("Imagem-{}.{extension}", random.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let title = std::path::Path::new(&place.inner).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let image = format!("Imagens/{}/{name}", athena::file_name(&title));
    athena_lock::write(&place.dir, &key, &image, bytes, None)?;
    // Links pelo caminho a partir da raiz; títulos com sintaxe wiki usam o nome único.
    let target = if title.contains(['[', ']', '#', '|']) { name } else { format!("{}/{image}", place.folder) };
    let content = format!("{before}![[{target}]]{after}");
    match athena_lock::write(&place.dir, &key, &place.inner, content.as_bytes(), Some(expected)) {
        Ok(entry) => Ok((target, entry.stamp())),
        Err(error) => {
            let _ = athena_lock::remove(&place.dir, &key, &image);
            Err(error)
        }
    }
}

/// Banner de uma nota protegida: só imagens da mesma pasta protegida.
pub(super) fn protected_banner(root: &std::path::Path, place: &Protected, content: &str, expected: i64, image: &str) -> Result<(String, i64), String> {
    let key = unlocked(place)?;
    protected_note(&place.inner)?;
    let target = protected(root, image).filter(|p| p.dir == place.dir).ok_or("Escolha uma imagem desta mesma pasta protegida")?;
    let is_image = athena::attachment_mime(std::path::Path::new(&target.inner)).is_some_and(|m| m.starts_with("image/"));
    if !is_image || !athena_lock::entries(&place.dir, &key).iter().any(|e| e.path == target.inner && e.kind == "file") {
        return Err("Escolha uma imagem desta mesma pasta protegida".into());
    }
    let updated = athena::with_banner(content, image.trim_matches('/'));
    let entry = athena_lock::write(&place.dir, &key, &place.inner, updated.as_bytes(), Some(expected))?;
    Ok((updated, entry.stamp()))
}

/// Move uma nota ou anexo entre lugares comuns e pastas protegidas (ou dentro de uma). O destino é
/// gravado antes de a origem sair; nada fica decifrado no disco a não ser quando o destino é comum.
pub(super) fn move_across(root: &std::path::Path, from: &str, to: &str) -> Result<String, String> {
    let to = to.trim_matches('/').to_string();
    let (source, target) = (protected(root, from), protected(root, &to));
    if let (Some(a), Some(b)) = (&source, &target) {
        if a.dir == b.dir {
            let key = unlocked(a)?;
            athena_lock::rename(&a.dir, &key, &a.inner, &b.inner)?;
            return Ok(to);
        }
    }
    let bytes = match &source {
        Some(place) => athena_lock::read(&place.dir, &unlocked(place)?, &place.inner)?.0,
        None => {
            let path = athena::safe_folder(from).filter(|p| !p.as_os_str().is_empty()).ok_or("Arquivo inválido")?;
            fs::read(root.join(path)).map_err(|_| "Arquivo não encontrado")?
        }
    };
    match &target {
        Some(place) => {
            let key = unlocked(place)?;
            if place.inner.is_empty() || athena_lock::entries(&place.dir, &key).iter().any(|e| e.path == place.inner) {
                return Err("Já existe um arquivo com esse nome nessa pasta".into());
            }
            athena_lock::write(&place.dir, &key, &place.inner, &bytes, None)?;
        }
        None => {
            let path = athena::safe_folder(&to).filter(|p| !p.as_os_str().is_empty()).ok_or("Destino inválido")?;
            let path = root.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|_| "Não foi possível criar a pasta")?;
            }
            let mut file = fs::File::create_new(&path).map_err(|_| "Já existe um arquivo com esse nome nessa pasta")?;
            use std::io::Write;
            file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|_| "Não foi possível gravar o arquivo")?;
        }
    }
    match &source {
        Some(place) => athena_lock::remove(&place.dir, &unlocked(place)?, &place.inner)?,
        None => fs::remove_file(root.join(from)).map_err(|_| "Não foi possível tirar o arquivo da origem")?,
    }
    Ok(to)
}

/// Mídia de uma pasta protegida desbloqueada (pelo caminho ou, como nos links do Obsidian, pelo
/// nome). `None`: não é de pasta protegida.
pub(super) fn protected_media(state: &Core, root: &str, target: &str) -> Option<Result<(Vec<u8>, &'static str), String>> {
    let dir = state.athena_path(&state.prefs().ok()?, root).ok()?;
    let target = target.split('#').next().unwrap_or(target).trim();
    let found = if let Some(place) = protected(&dir, target) {
        Some(place)
    } else if athena::find_attachment(&dir, target).is_some() {
        None
    } else {
        let name = target.rsplit('/').next().unwrap_or(target).to_lowercase();
        athena_lock::protected_folders(&dir).into_iter().find_map(|folder| {
            let place = dir.join(&folder);
            let (key, _) = athena_lock::session(&place)?;
            let entry = athena_lock::entries(&place, &key).into_iter()
                .find(|e| e.kind == "file" && e.path.rsplit('/').next().unwrap_or(&e.path).to_lowercase() == name)?;
            Some(Protected { dir: place, folder: folder.clone(), inner: entry.path })
        })
    }?;
    Some((|| {
        let mime = athena::attachment_mime(std::path::Path::new(&found.inner)).ok_or("Tipo de arquivo não mostrado")?;
        let key = unlocked(&found)?;
        Ok((athena_lock::read(&found.dir, &key, &found.inner)?.0, mime))
    })())
}

// ---------- Itens protegidos (pastas e arquivos) e a chave de recuperação global ----------

impl Core {
    /// Pasta de uma raiz da Athena ou da Biblioteca (`biblioteca`: os importados).
    pub(super) fn item_root(&self, root: &str) -> Result<PathBuf, String> {
        if root == "biblioteca" {
            let dir = self.root.join(library::IMPORTED);
            fs::create_dir_all(&dir).map_err(|_| "Não foi possível criar a Biblioteca")?;
            return Ok(dir);
        }
        self.athena_path(&self.prefs()?, root)
    }
    pub(super) fn recovery_file(&self) -> PathBuf {
        self.root.join("recuperacao.json")
    }
    /// Parte pública da chave de recuperação global deste computador, se já foi criada ou ativada.
    pub(super) fn global_public(&self) -> Option<[u8; 32]> {
        let value: Value = serde_json::from_slice(&fs::read(self.recovery_file()).ok()?).ok()?;
        base64::engine::general_purpose::STANDARD.decode(value["public"].as_str()?).ok()?.try_into().ok()
    }
    pub(super) fn save_global_public(&self, public: &[u8; 32]) -> Result<(), String> {
        let body = json!({"version": 1, "public": base64::engine::general_purpose::STANDARD.encode(public)});
        let file = self.recovery_file();
        let temporary = file.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(&body).unwrap_or_default()).and_then(|_| fs::rename(&temporary, &file))
            .map_err(|_| "Não foi possível guardar a chave de recuperação".into())
    }
}

/// O item protegido no caminho: a pasta protegida (o próprio caminho) ou o arquivo protegido sozinho.
pub(super) fn lock_target(dir: &std::path::Path, path: &str) -> Option<athena_lock::Target> {
    match protected(dir, path) {
        Some(place) if place.inner.is_empty() => Some(athena_lock::Target::Folder(place.dir)),
        Some(_) => None,
        None => athena_lock::protected_file_of(dir, path),
    }
}

/// Item aberto: a chave na memória e a cópia para a chave global atual garantida.
pub(super) fn open_item(target: &athena_lock::Target, key: athena_lock::Key, global: Option<[u8; 32]>) -> i64 {
    if let Some(public) = global {
        let _ = athena_lock::ensure_global(target, &key, &public);
    }
    athena_lock::start_session(target.path(), key)
}

/// Chave de recuperação global: criada neste computador ou ativada com o código.
#[tauri::command]
pub fn athena_recovery_status(state: tauri::State<'_, Core>) -> Value {
    json!({"configured": state.global_public().is_some()})
}

/// Cria a chave de recuperação global e devolve o código (mostrado uma única vez). Itens já
/// protegidos passam a usá-la quando forem abertos com a senha.
#[tauri::command]
pub async fn athena_recovery_create(state: tauri::State<'_, Core>) -> Result<String, String> {
    let (code, public) = tauri::async_runtime::spawn_blocking(athena_lock::new_global).await.map_err(|_| "Falha ao criar a chave")??;
    state.save_global_public(&public)?;
    Ok(code)
}

/// Ativa neste computador a chave global já criada em outro (com o código anotado).
#[tauri::command]
pub async fn athena_recovery_activate(state: tauri::State<'_, Core>, code: String) -> Result<(), String> {
    // Pastas e arquivos protegidos já existentes (Notas e Biblioteca): o código precisa abrir algum
    // deles, para um erro de digitação não virar uma chave que ninguém tem.
    let mut dirs: Vec<PathBuf> = state.athena_roots(&state.prefs()?).into_iter().filter(|r| r.path.is_dir()).map(|r| r.path).collect();
    dirs.push(state.root.join(library::IMPORTED));
    tauri::async_runtime::spawn_blocking(move || {
        let public = athena_lock::global_public(&code)?;
        let known: Vec<[u8; 32]> = dirs.iter().flat_map(|dir| {
            athena_lock::protected_folders(dir).into_iter().map(|f| athena_lock::Target::Folder(dir.join(f)))
                .chain(athena_lock::protected_files(dir).into_iter().filter_map(|f| athena_lock::protected_file_of(dir, &f)))
                .filter_map(|t| athena_lock::global_of(&t)).collect::<Vec<_>>()
        }).collect();
        if !known.is_empty() && !known.contains(&public) {
            return Err("Este código não abre nenhum item protegido daqui; confira o que foi digitado".to_string());
        }
        Ok(public)
    }).await.map_err(|_| "Falha ao conferir a chave".to_string())?.and_then(|public| state.save_global_public(&public))
}

/// Protege uma pasta ou um arquivo (nota, texto ou livro) com senha. Sem chave de recuperação
/// global neste computador, cria uma e devolve o código, que só existe nesta resposta.
#[tauri::command]
pub async fn athena_protect(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String, password: String, file: bool) -> Result<Value, String> {
    use tauri::Emitter;
    let dir = state.item_root(&root)?;
    let (recovery, public) = match state.global_public() {
        Some(public) => (None, public),
        None => {
            let (code, public) = tauri::async_runtime::spawn_blocking(athena_lock::new_global).await.map_err(|_| "Falha ao criar a chave")??;
            (Some(code), public)
        }
    };
    let count = tauri::async_runtime::spawn_blocking(move || if file {
        athena_lock::protect_file(&dir, &path, &password, &public).map(|_| 1)
    } else {
        athena_lock::protect(&dir, &path, &password, &public)
    }).await.map_err(|_| "Falha ao proteger")??;
    // A chave pública só fica guardada depois de ter protegido algo com ela.
    if recovery.is_some() {
        state.save_global_public(&public)?;
    }
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(json!({"count": count, "recovery": recovery}))
}

/// Senha esquecida: a chave de recuperação define uma senha nova e já abre o item.
#[tauri::command]
pub async fn athena_recover(state: tauri::State<'_, Core>, root: String, path: String, code: String, password: String) -> Result<i64, String> {
    let target = lock_target(&state.item_root(&root)?, &path).ok_or("Este item não está protegido")?;
    let global = state.global_public();
    tauri::async_runtime::spawn_blocking(move || athena_lock::recover(&target, &code, &password).map(|key| open_item(&target, key, global)))
        .await.map_err(|_| "Falha ao recuperar")?
}

/// Abre um item protegido nesta execução da Ayla. Devolve o momento da senha (segundos Unix).
#[tauri::command]
pub async fn athena_unlock(state: tauri::State<'_, Core>, root: String, path: String, password: String) -> Result<i64, String> {
    let target = lock_target(&state.item_root(&root)?, &path).ok_or("Este item não está protegido")?;
    let global = state.global_public();
    tauri::async_runtime::spawn_blocking(move || athena_lock::unlock(&target, &password).map(|key| open_item(&target, key, global)))
        .await.map_err(|_| "Falha ao conferir a senha")?
}

/// Volta a bloquear o item (a chave sai da memória).
#[tauri::command]
pub fn athena_lock(state: tauri::State<'_, Core>, root: String, path: String) -> Result<(), String> {
    if let Some(target) = lock_target(&state.item_root(&root)?, &path) {
        athena_lock::end_session(target.path());
    }
    Ok(())
}

/// Tira a proteção (com a senha): os arquivos voltam a ser comuns.
#[tauri::command]
pub async fn athena_unprotect(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String, password: String) -> Result<usize, String> {
    use tauri::Emitter;
    let target = lock_target(&state.item_root(&root)?, &path).ok_or("Este item não está protegido")?;
    let count = tauri::async_runtime::spawn_blocking(move || {
        let key = athena_lock::unlock(&target, &password)?;
        let count = match &target {
            athena_lock::Target::Folder(dir) => athena_lock::unprotect(dir, &key)?,
            athena_lock::Target::File(_) => { athena_lock::unprotect_file(&target, &key)?; 1 }
        };
        athena_lock::end_session(target.path());
        Ok::<_, String>(count)
    }).await.map_err(|_| "Falha ao tirar a proteção")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(count)
}

/// Troca a senha de um item protegido; com `rotate`, troca também a chave dos dados (recifra tudo)
/// e a sessão aberta passa a usar a chave nova.
#[tauri::command]
pub async fn athena_change_password(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String, current: String, password: String, rotate: Option<bool>) -> Result<(), String> {
    use tauri::Emitter;
    let target = lock_target(&state.item_root(&root)?, &path).ok_or("Este item não está protegido")?;
    if rotate != Some(true) {
        return tauri::async_runtime::spawn_blocking(move || athena_lock::change_password(&target, &current, &password))
            .await.map_err(|_| "Falha ao trocar a senha")?;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let key = athena_lock::rotate_key(&target, &current, &password)?;
        if athena_lock::session(target.path()).is_some() { athena_lock::start_session(target.path(), key); }
        Ok::<_, String>(())
    }).await.map_err(|_| "Falha ao trocar a chave")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(())
}

/// Arquivo protegido para a lixeira da raiz, ainda cifrado (sem sobrescrever).
pub(super) fn trash_protected_file(dir: &std::path::Path, target: &athena_lock::Target) -> Result<(), String> {
    let bin = dir.join(".trash");
    fs::create_dir_all(&bin).map_err(|_| "Não foi possível criar a lixeira")?;
    let name = target.path().file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut destination = bin.join(&name);
    let mut n = 2;
    while destination.exists() {
        destination = bin.join(format!("{n} {name}"));
        n += 1;
    }
    fs::rename(target.path(), &destination).map_err(|_| "Não foi possível mover para a lixeira")?;
    athena_lock::end_session(target.path());
    Ok(())
}

/// Arquivo protegido sozinho e aberto: o alvo e a chave (`None` se o caminho não é um).
pub(super) fn open_file(dir: &std::path::Path, path: &str) -> Option<Result<(athena_lock::Target, athena_lock::Key), String>> {
    let target = athena_lock::protected_file_of(dir, path)?;
    Some(athena_lock::session(target.path()).map(|(key, _)| (target, key)).ok_or_else(|| "Arquivo protegido: digite a senha na Athena para abri-lo".into()))
}

/// Anexo (imagem, vídeo ou PDF) de uma raiz pelo nome ou caminho, como nos links do Obsidian.
pub(super) fn athena_attachment_path(state: &Core, root: &str, target: &str) -> Result<PathBuf, String> {
    let dir = state.athena_path(&state.prefs()?, root)?;
    let path = athena::find_attachment(&dir, target).ok_or("Anexo não encontrado")?;
    athena::attachment_mime(&path).ok_or("Este tipo de arquivo não é mostrado na Athena")?;
    Ok(path)
}
