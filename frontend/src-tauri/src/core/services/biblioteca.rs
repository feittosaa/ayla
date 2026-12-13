//! Biblioteca da Athena: livros (EPUB) e mangás (CBZ) das fontes, progresso e organização.
use super::*;

/// Livros de todas as fontes e o progresso de leitura.
#[tauri::command]
pub async fn library_list(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let sources = state.library_sources(&state.prefs()?);
    let file = state.reading_file();
    tauri::async_runtime::spawn_blocking(move || {
        let mut reading = library::load_reading(&file);
        let listed: Vec<Value> = sources.into_iter().map(|source| {
            let available = source.path.is_dir();
            let mut books = if available { library::scan(&source.path) } else { Vec::new() };
            let mut folders = if available && source.imported { library::folders(&source.path) } else { Vec::new() };
            let mut locks = Vec::new();
            if available && source.imported {
                // Itens protegidos dos importados: bloqueados, só o nome (das pastas e dos arquivos
                // sozinhos); abertos, os livros aparecem e o progresso volta para o caminho deles.
                let mut opened = Vec::new();
                for folder in athena_lock::protected_folders(&source.path) {
                    let dir = source.path.join(&folder);
                    let target = athena_lock::Target::Folder(dir.clone());
                    let session = athena_lock::session(&dir);
                    locks.push(json!({"path": folder, "kind": "folder", "unlocked": session.is_some(), "since": session.as_ref().map(|s| s.1), "recovery": athena_lock::has_recovery(&target)}));
                    let Some((key, _)) = session else { continue };
                    for entry in athena_lock::entries(&dir, &key) {
                        let path = format!("{folder}/{}", entry.path);
                        if entry.kind == "folder" { folders.push(path); }
                        else if let Some(book) = library::book_at(&path, entry.bytes, entry.modified) { opened.push(book); }
                    }
                }
                for path in athena_lock::protected_files(&source.path).into_iter().filter(|p| library::kind_of(std::path::Path::new(p)).is_some()) {
                    let Some(target) = athena_lock::protected_file_of(&source.path, &path) else { continue };
                    let session = athena_lock::session(target.path());
                    locks.push(json!({"path": path, "kind": "file", "unlocked": session.is_some(), "since": session.as_ref().map(|s| s.1), "recovery": athena_lock::has_recovery(&target)}));
                    if session.is_some() {
                        let bytes = fs::metadata(target.path()).map(|m| m.len()).unwrap_or(0);
                        if let Some(book) = library::book_at(&path, bytes, athena_lock::file_modified(&target)) { opened.push(book); }
                    }
                }
                for book in &opened {
                    if let Some(progress) = reading.books.get(&protected_progress_key(&source.id, &book.path)).cloned() {
                        reading.books.insert(library::key(&source.id, &book.path), progress);
                    }
                }
                books.extend(opened);
                books.sort_by(|a, b| library::natural(&a.series, &b.series).then_with(|| library::natural(&a.path, &b.path)));
                folders.sort_by(|a, b| library::natural(a, b));
            }
            json!({"id": source.id, "name": source.name, "path": source.path.to_string_lossy(), "imported": source.imported,
                "available": available, "books": books, "folders": folders, "locks": locks})
        }).collect();
        // Os nomes dos protegidos não aparecem nas chaves guardadas do progresso.
        reading.books.retain(|key, _| !key.starts_with("protegido:"));
        json!({"sources": listed, "reading": reading})
    }).await.map_err(|_| "Falha ao ler a Biblioteca".into())
}

/// Conecta uma pasta de livros ou mangás (ex.: a do MAD). Nada é copiado.
#[tauri::command]
pub async fn library_add_folder(app: tauri::AppHandle, state: tauri::State<'_, Core>) -> Result<Option<String>, String> {
    let Some(chosen) = athena_pick_folder(app).await? else { return Ok(None) };
    let folder = fs::canonicalize(&chosen).map_err(|_| "Pasta indisponível")?;
    if folder.starts_with(&state.root) {
        return Err("Essa pasta já é da Ayla".into());
    }
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    if !prefs.library_folders.contains(&folder) {
        prefs.library_folders.push(folder.clone());
    }
    store.save(&prefs).map_err(|_| "Não foi possível salvar a pasta")?;
    Ok(Some(folder.to_string_lossy().into_owned()))
}

/// Desconecta a pasta (os arquivos e o progresso ficam).
#[tauri::command]
pub fn library_remove_folder(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    let Some(path) = state.library_sources(&prefs).into_iter().find(|s| s.id == id && !s.imported).map(|s| s.path) else {
        return Err("Pasta não encontrada".into());
    };
    prefs.library_folders.retain(|p| *p != path);
    store.save(&prefs).map_err(|_| "Não foi possível salvar".into())
}

/// Primeiro passo da importação de livros `.epub`/`.cbz` (escolhidos ou de uma pasta inteira): o que
/// entraria nos Importados, sem copiar nada.
#[tauri::command]
pub async fn library_import_pick(app: tauri::AppHandle, whole_folder: bool) -> Result<Value, String> {
    let pedido = if whole_folder { crate::seletor::Pedido::pasta() } else { crate::seletor::Pedido::arquivos().filtro("Livros e mangás", &library::KINDS) };
    let chosen: Vec<PathBuf> = crate::seletor::escolher(&app, pedido).await?;
    if chosen.is_empty() {
        return Ok(json!({"cancelled": true}));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (found, skipped) = library::collect(&chosen);
        let items: Vec<Value> = found.iter().map(|(from, relative)| json!({"name": relative.to_string_lossy(), "kind": "book", "size": fs::metadata(from).map(|m| m.len()).unwrap_or(0)})).collect();
        json!({"paths": chosen, "items": items, "skipped": skipped})
    }).await.map_err(|_| "Falha ao ler os arquivos escolhidos".into())
}

/// Copia para os importados o que foi escolhido e revisado em `library_import_pick`.
#[tauri::command]
pub async fn library_import(state: tauri::State<'_, Core>, paths: Vec<String>) -> Result<Value, String> {
    let chosen: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).filter(|p| p.is_absolute()).collect();
    if chosen.is_empty() {
        return Err("Nada para importar".into());
    }
    let target = state.root.join(library::IMPORTED);
    let (imported, skipped) = tauri::async_runtime::spawn_blocking(move || library::import(&target, &chosen))
        .await.map_err(|_| "Falha ao importar")??;
    Ok(json!({"imported": imported, "skipped": skipped}))
}

/// Guarda onde a leitura parou.
#[tauri::command]
pub fn library_progress(state: tauri::State<'_, Core>, source: String, path: String, position: String, fraction: f64, done: bool) -> Result<(), String> {
    library::safe_book(&path).ok_or("Livro inválido")?;
    if position.len() > 2048 || !fraction.is_finite() {
        return Err("Progresso inválido".into());
    }
    let stored = progress_key(&state, &source, &path);
    library::update_reading(&state.reading_file(), |reading| {
        let entry = reading.books.entry(stored).or_default();
        // Uma vez terminado, o livro continua marcado como lido mesmo se for relido.
        *entry = library::Progress { position, fraction: fraction.clamp(0.0, 1.0), done: done || entry.done, at: store::now() };
    }).map(|_| ())
}

/// Modo de leitura de uma série (lembrado para os próximos capítulos).
#[tauri::command]
pub fn library_mode(state: tauri::State<'_, Core>, source: String, series: String, mode: String) -> Result<(), String> {
    if !["rtl", "ltr", "double", "vertical"].contains(&mode.as_str()) || series.len() > 2048 {
        return Err("Modo inválido".into());
    }
    library::update_reading(&state.reading_file(), |reading| { reading.modes.insert(library::key(&source, &series), mode); }).map(|_| ())
}

/// Nova pasta nos importados (as pastas conectadas não são alteradas pela Athena).
#[tauri::command]
pub fn library_mkdir(state: tauri::State<'_, Core>, parent: String, name: String) -> Result<String, String> {
    let root = state.root.join(library::IMPORTED);
    fs::create_dir_all(&root).map_err(|_| "Não foi possível criar a Biblioteca")?;
    if !parent.is_empty() && protected(&root, &parent).is_some() {
        return Err("Pastas protegidas ainda não recebem pastas novas pela Biblioteca".into());
    }
    library::mkdir(&root, &parent, &name)
}

/// Move um livro importado para outra pasta dos importados (arrastar na Biblioteca).
#[tauri::command]
pub fn library_move(state: tauri::State<'_, Core>, path: String, folder: String) -> Result<String, String> {
    let root = state.root.join(library::IMPORTED);
    if protected(&root, &path).is_some() || protected(&root, &folder).is_some() || athena_lock::protected_file_of(&root, &path).is_some() {
        return Err("Livros protegidos ainda não são movidos pela Biblioteca".into());
    }
    let relative = library::safe_book(&path).ok_or("Livro inválido")?;
    let name = relative.file_name().and_then(|name| name.to_str()).ok_or("Livro inválido")?;
    let destination = if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") };
    if athena_lock::protected_file_of(&root, &destination).is_some() {
        return Err("Já existe um livro protegido com esse nome nessa pasta".into());
    }
    library::move_book(&root, &state.reading_file(), "ayla", &path, &folder)
}

/// Apaga livros escolhidos na Biblioteca: vão para a lixeira do sistema (recuperáveis) e o
/// progresso deles é esquecido. Vale para os importados e para as pastas conectadas.
#[tauri::command]
pub async fn library_trash(state: tauri::State<'_, Core>, source: String, paths: Vec<String>) -> Result<usize, String> {
    let base = state.library_sources(&state.prefs()?).into_iter().find(|s| s.id == source).map(|s| s.path).ok_or("Fonte não encontrada")?;
    let file = state.reading_file();
    tauri::async_runtime::spawn_blocking(move || {
        let plain = base.clone();
        let base = fs::canonicalize(&base).map_err(|_| "Pasta indisponível")?;
        let mut gone = Vec::new();
        for path in &paths {
            // Protegidos só saem abertos com a senha, e vão para a lixeira ainda cifrados (pelo
            // mesmo caminho das sessões abertas).
            if let Some(place) = protected(&plain, path) {
                let key = unlocked(&place)?;
                athena_lock::trash(&place.dir, &key, &place.inner, &plain.join(".trash"))?;
                gone.push(path.clone());
                continue;
            }
            if let Some(target) = athena_lock::protected_file_of(&plain, path) {
                athena_lock::session(target.path()).ok_or_else(|| format!("{path} está protegido e bloqueado"))?;
                trash_image(target.path()).map_err(|_| format!("Não foi possível mover {path} para a lixeira do sistema"))?;
                athena_lock::end_session(target.path());
                gone.push(path.clone());
                continue;
            }
            let relative = library::safe_book(path).ok_or("Livro inválido")?;
            // Só arquivos de fato dentro da fonte (nada fora dela por link simbólico).
            let target = fs::canonicalize(base.join(&relative)).map_err(|_| format!("{path} não foi encontrado"))?;
            if !target.starts_with(&base) || !target.is_file() {
                return Err(format!("{path} não foi encontrado"));
            }
            trash_image(&target).map_err(|_| format!("Não foi possível mover {path} para a lixeira do sistema"))?;
            gone.push(path.clone());
        }
        let keys: Vec<String> = gone.iter().flat_map(|p| [library::key(&source, p), protected_progress_key(&source, p)]).collect();
        library::mark_keys(&file, &keys, false)?;
        Ok(gone.len())
    }).await.map_err(|_| "Falha ao apagar".to_string())?
}

/// Marca vários livros de uma fonte como lidos ou não lidos (seleção múltipla da Biblioteca).
#[tauri::command]
pub fn library_mark(state: tauri::State<'_, Core>, source: String, paths: Vec<String>, done: bool) -> Result<(), String> {
    if paths.len() > 20_000 || paths.iter().any(|p| library::safe_book(p).is_none()) {
        return Err("Livro inválido".into());
    }
    let keys: Vec<String> = paths.iter().map(|path| progress_key(&state, &source, path)).collect();
    library::mark_keys(&state.reading_file(), &keys, done)
}

/// Chave do progresso guardada para um livro protegido: sem o nome (só um resumo do caminho).
pub(super) fn protected_progress_key(source: &str, path: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("protegido:{:x}", Sha256::digest(library::key(source, path).as_bytes()))
}

/// Chave do progresso de um livro: a comum ou, se estiver protegido nos importados, a resumida.
pub(super) fn progress_key(state: &Core, source: &str, path: &str) -> String {
    if source == "ayla" {
        let root = state.root.join(library::IMPORTED);
        if protected(&root, path).is_some() || athena_lock::protected_file_of(&root, path).is_some() {
            return protected_progress_key(source, path);
        }
    }
    library::key(source, path)
}

/// `biblioteca-file://localhost/<fonte>/<livro>`: o arquivo do livro, por trechos.
pub fn library_file(state: &Core, request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let trimmed = request.uri().path().trim_start_matches('/');
    let Some((source, path)) = trimmed.split_once('/') else { return not_found() };
    let (Some(source), Some(path)) = (athena::percent_decode(source), athena::percent_decode(path)) else { return not_found() };
    let Ok(prefs) = state.prefs() else { return not_found() };
    let Some(base) = state.library_sources(&prefs).into_iter().find(|s| s.id == source).map(|s| s.path) else { return not_found() };
    let Some(relative) = library::safe_book(&path) else { return not_found() };
    let range = request.headers().get(tauri::http::header::RANGE).and_then(|v| v.to_str().ok());
    let mime = if library::kind_of(&relative) == Some("epub") { "application/epub+zip" } else { "application/vnd.comicbook+zip" };
    // Protegidos (pasta ou arquivo sozinho) saem decifrados da memória, sem cópia nem cache.
    if let Some(place) = protected(&base, &path) {
        return match unlocked(&place).and_then(|key| athena_lock::read(&place.dir, &key, &place.inner)) {
            Ok((bytes, _)) => media::serve_bytes(&bytes, mime, range),
            Err(_) => not_found(),
        };
    }
    if let Some(target) = athena_lock::protected_file_of(&base, &path) {
        return match athena_lock::session(target.path()).ok_or(()).and_then(|(key, _)| athena_lock::file_read(&target, &key).map_err(|_| ())) {
            Ok(bytes) => media::serve_bytes(&bytes, mime, range),
            Err(_) => not_found(),
        };
    }
    // Só arquivos que estão de fato dentro da fonte (links simbólicos para fora não valem).
    let (Ok(base), Ok(file)) = (fs::canonicalize(&base), fs::canonicalize(base.join(&relative))) else { return not_found() };
    if !file.starts_with(&base) || !file.is_file() {
        return not_found();
    }
    media::serve(&file, mime, range)
}
