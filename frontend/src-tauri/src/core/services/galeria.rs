//! Iris: arquivos abertos de fora, mídia servida às páginas, designs, edição, ampliação e lotes.
use super::*;

/// Raiz fora da Athena: pasta conectada na Iris ou pasta de um arquivo aberto pelo "Abrir com".
pub(super) fn linked_root(root: &str) -> bool {
    root.starts_with("iris:") || root.starts_with(crate::core::external::PREFIX)
}

/// Pasta de um texto aberto pelo "Abrir com"; `None` para as raízes da Athena.
pub(super) fn external_text(state: &Core, root: &str, path: &str) -> Result<Option<PathBuf>, String> {
    if !root.starts_with(crate::core::external::PREFIX) {
        return Ok(None);
    }
    state.opened.text_dir(root, path).map(Some).ok_or_else(|| "Este arquivo não está mais aberto; abra-o de novo pelo gerenciador de arquivos".into())
}

/// "Abrir com Athena": um `.md`/`.txt` de uma raiz da Athena abre como nota dela; fora delas,
/// abre numa aba que lê e grava o próprio arquivo, sem copiar nada.
#[tauri::command]
pub fn athena_open_external(state: tauri::State<'_, Core>, path: String) -> Result<Value, String> {
    let file = crate::core::external::real_file(&path)?;
    // PDFs (como uma ficha criada pela conversa) abrem numa aba quando estão num cofre ou na Athena.
    let pdf = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if !crate::core::external::is_text(&file) && !pdf {
        return Err("A Athena abre arquivos .md e .txt".into());
    }
    let prefs = state.prefs()?;
    // A raiz mais funda primeiro: a pasta de um projeto fica dentro das notas da Athena.
    let mut roots: Vec<_> = state.athena_roots(&prefs).into_iter().filter(|r| r.available).collect();
    roots.sort_by_key(|r| std::cmp::Reverse(r.path.components().count()));
    for root in roots {
        let Ok(dir) = root.path.canonicalize() else { continue };
        let Ok(relative) = file.strip_prefix(&dir) else { continue };
        let visible = relative.components().all(|c| matches!(c, std::path::Component::Normal(p) if !p.to_string_lossy().starts_with('.')));
        let relative = relative.to_string_lossy().into_owned();
        if athena::safe_text(&relative).is_some() || (pdf && visible) {
            return Ok(json!({"root": root.id, "path": relative, "name": root.name}));
        }
    }
    if pdf { return Err("A Athena só abre PDFs que estão nos cofres ou nas notas dela".into()); }
    let (root, name) = state.opened.allow_text(&file)?;
    let folder = file.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(json!({"root": root, "path": name, "name": folder}))
}

/// "Abrir com Iris": a mídia e as outras imagens, vídeos e PDFs da mesma pasta (sem subpastas),
/// sem conectar a pasta. No visualizador, as mesmas ações de uma pasta conectada.
#[tauri::command]
pub async fn iris_open_external(state: tauri::State<'_, Core>, path: String) -> Result<Value, String> {
    let file = crate::core::external::real_file(&path)?;
    let (root, dir, name) = state.opened.allow_media(&file)?;
    Ok(json!({"items": external_items(&root, dir).await?, "open": format!("{root}|{name}")}))
}

/// Relê a pasta aberta pelo "Abrir com Iris" (depois de renomear, editar, ampliar ou excluir).
#[tauri::command]
pub async fn iris_external_list(state: tauri::State<'_, Core>, root: String) -> Result<Value, String> {
    let dir = state.opened.media_dir(&root).ok_or("Este arquivo não está mais aberto; abra-o de novo pelo gerenciador de arquivos")?;
    Ok(json!({"items": external_items(&root, dir).await?}))
}

pub(super) async fn external_items(root: &str, dir: PathBuf) -> Result<Vec<Value>, String> {
    let place = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.to_string_lossy().into_owned());
    let found = tauri::async_runtime::spawn_blocking(move || crate::core::external::media_in(&dir)).await.map_err(|_| "Falha ao ler a pasta")?;
    Ok(found.into_iter().map(|(file, mime, modified, bytes)| json!({
        "key": format!("{root}|{file}"), "kind": kind_of_mime(mime), "name": file, "source": "computer", "place": place,
        "date": modified, "bytes": bytes, "root": root, "path": file,
    })).collect())
}

/// Identifica o vínculo também nos endereços que já estão abertos quando a pasta muda.
pub(super) fn iris_root_id(dir: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    format!("iris:{:x}", Sha256::digest(dir.as_os_str().as_encoded_bytes()))
}

pub(super) fn has_hidden_component(path: &std::path::Path) -> bool {
    use std::path::Component;
    path.components().any(|component| matches!(component, Component::Normal(name) if name.as_encoded_bytes().starts_with(b".")))
}

pub(super) fn linked_media_path(dir: &std::path::Path, requested_root: &str, target: &str) -> Option<PathBuf> {
    use std::path::{Component, Path};
    if iris_root_id(dir) != requested_root || has_hidden_component(dir)
        || has_hidden_component(Path::new(target))
        || !Path::new(target).components().all(|p| matches!(p, Component::Normal(_))) {
        return None;
    }
    let path = dir.join(target);
    if path.canonicalize().ok()? != path || !path.is_file() {
        return None;
    }
    athena::attachment_mime(&path)?;
    Some(path)
}

pub(super) fn readable_media_path(state: &Core, root: &str, target: &str) -> Result<PathBuf, String> {
    if root.starts_with(crate::core::external::PREFIX) {
        return state.opened.media(root, target).ok_or_else(|| "Arquivo indisponível; abra-o de novo pelo gerenciador de arquivos".into());
    }
    if root.starts_with("iris:") {
        return state.prefs()?.system_folders().iter().find_map(|dir| linked_media_path(dir, root, target))
            .ok_or_else(|| "Arquivo indisponível na pasta conectada".into());
    }
    athena_attachment_path(state, root, target)
}

#[tauri::command]
pub async fn iris_change_folder(app: tauri::AppHandle, state: tauri::State<'_, Core>, disconnect: bool, root: Option<String>) -> Result<(), String> {
    let folder = if disconnect { None } else {
        let Some(chosen) = athena_pick_folder(app).await? else { return Ok(()) };
        if has_hidden_component(std::path::Path::new(&chosen)) {
            return Err("A Iris ignora pastas ocultas".into());
        }
        let dir = fs::canonicalize(chosen).map_err(|_| "Pasta indisponível")?;
        if has_hidden_component(&dir) {
            return Err("A Iris ignora pastas ocultas".into());
        }
        fs::read_dir(&dir).map_err(|_| "Não foi possível ler a pasta")?;
        Some(dir)
    };
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    let mut folders = prefs.system_folders();
    if let Some(root) = root {
        let index = folders.iter().position(|dir| iris_root_id(dir) == root).ok_or("Pasta já desconectada")?;
        folders.remove(index);
        if let Some(folder) = folder {
            if !folders.contains(&folder) { folders.insert(index, folder); }
        }
    } else if let Some(folder) = folder {
        if !folders.contains(&folder) { folders.push(folder); }
    } else {
        return Err("Selecione a pasta para desconectar".into());
    }
    prefs.iris_folder = None;
    prefs.iris_folders = folders;
    store.save(&prefs).map_err(|_| "Não foi possível salvar a pasta".into())
}

/// Nome mostrado para uma pasta conectada (só na Ayla; a pasta no disco não muda). Vazio volta ao nome da pasta.
#[tauri::command]
pub fn iris_rename_folder(state: tauri::State<'_, Core>, root: String, name: String) -> Result<(), String> {
    let name = name.trim();
    if name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err("Use até 80 caracteres, sem quebras de linha".into());
    }
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    let dir = prefs.system_folders().into_iter().find(|dir| iris_root_id(dir) == root).ok_or("Pasta já desconectada")?;
    let key = dir.to_string_lossy().into_owned();
    if name.is_empty() { prefs.iris_folder_names.remove(&key); } else { prefs.iris_folder_names.insert(key, name.to_string()); }
    store.save(&prefs).map_err(|_| "Não foi possível salvar o nome".into())
}

#[tauri::command]
pub fn iris_move_folder(state: tauri::State<'_, Core>, root: String, target: String, after: bool) -> Result<(), String> {
    if root == target {
        return Ok(());
    }
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    let mut folders = prefs.system_folders();
    let index = folders.iter().position(|dir| iris_root_id(dir) == root).ok_or("Pasta já desconectada")?;
    let folder = folders.remove(index);
    let destination = folders.iter().position(|dir| iris_root_id(dir) == target).ok_or("Pasta de destino já desconectada")?;
    folders.insert(destination + usize::from(after), folder);
    prefs.iris_folder = None;
    prefs.iris_folders = folders;
    store.save(&prefs).map_err(|_| "Não foi possível salvar a ordem das pastas".into())
}

/// Miniaturas da Athena e da Iris, guardadas nos dados da Ayla (só neste computador).
pub(super) fn thumbnails(state: &Core) -> PathBuf {
    state.root.join("cache").join("miniaturas")
}

/// Entrega o arquivo (ou a miniatura, com `?miniatura`, se for imagem), aceitando trechos.
pub(super) fn media_response(state: &Core, request: &tauri::http::Request<Vec<u8>>, path: &std::path::Path, mime: &str) -> tauri::http::Response<Vec<u8>> {
    let range = request.headers().get(tauri::http::header::RANGE).and_then(|v| v.to_str().ok());
    let wants_thumb = request.uri().query().is_some_and(|q| q.split('&').any(|p| p == "miniatura"));
    if wants_thumb && mime.starts_with("video/") {
        let binary = state.runtime.tool("ffmpeg", "ffmpeg").unwrap_or_else(|| PathBuf::from("ffmpeg"));
        return media::video_thumbnail(&thumbnails(state), path, &binary)
            .map(|thumb| media::serve(&thumb, "image/jpeg", range)).unwrap_or_else(not_found);
    }
    if wants_thumb && mime.starts_with("image/") {
        return media::thumbnail(&thumbnails(state), path, false)
            .map(|thumb| media::serve(&thumb, "image/jpeg", range)).unwrap_or_else(not_found);
    }
    // Prévia do PDF (primeira página); sem ela, a interface mostra o ícone, sem baixar o PDF inteiro.
    if wants_thumb && mime == "application/pdf" {
        return media::thumbnail(&thumbnails(state), path, true).map(|thumb| media::serve(&thumb, "image/jpeg", range)).unwrap_or_else(not_found);
    }
    media::serve(path, mime, range)
}

pub(super) fn not_found() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder().status(tauri::http::StatusCode::NOT_FOUND).body(Vec::new()).unwrap_or_default()
}

/// `athena-file://localhost/<raiz>/<anexo>`: imagens, vídeos e PDFs das notas, lidos direto da pasta.
pub fn athena_file(state: &Core, request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let trimmed = request.uri().path().trim_start_matches('/');
    let Some((root, target)) = trimmed.split_once('/') else { return not_found() };
    let (Some(root), Some(target)) = (athena::percent_decode(root), athena::percent_decode(target)) else { return not_found() };
    if !linked_root(&root) {
        match protected_media(state, &root, &target) {
            Some(Ok((bytes, mime))) => {
                // Sem miniaturas (seriam cópias no disco): imagens vão inteiras; vídeo e PDF mostram o ícone.
                let thumb = request.uri().query().is_some_and(|q| q.split('&').any(|p| p == "miniatura"));
                if thumb && !mime.starts_with("image/") {
                    return not_found();
                }
                let range = request.headers().get(tauri::http::header::RANGE).and_then(|v| v.to_str().ok());
                return media::serve_bytes(&bytes, mime, range);
            }
            Some(Err(_)) => return not_found(),
            None => {}
        }
    }
    let Ok(path) = readable_media_path(state, &root, &target) else { return not_found() };
    let mime = athena::attachment_mime(&path).unwrap_or("application/octet-stream");
    media_response(state, request, &path, mime)
}

/// Tipo de um arquivo guardado (anexo ou imagem gerada) para mostrar na Iris.
pub(super) fn stored_mime(file: &FileInfo) -> Option<&'static str> {
    match file.kind {
        Kind::Image | Kind::Gif | Kind::Video | Kind::Pdf => athena::attachment_mime(std::path::Path::new(&file.name)).or(match file.kind {
            Kind::Gif => Some("image/gif"),
            Kind::Pdf => Some("application/pdf"),
            Kind::Video => Some("video/mp4"),
            _ => Some("image/png"),
        }),
        _ => None,
    }
}

/// `iris-file://localhost/<id>`: imagem, vídeo ou PDF guardado nos dados da Ayla.
pub fn iris_file(state: &Core, request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let Some(id) = athena::percent_decode(request.uri().path().trim_start_matches('/')) else { return not_found() };
    let Ok(Some(file)) = state.store.lock().map(|db| db.file(&id).ok().flatten()) else { return not_found() };
    let Some(mime) = stored_mime(&file) else { return not_found() };
    media_response(state, request, &state.root.join(&file.path), mime)
}

/// Iris: todas as imagens, vídeos e PDFs — das raízes da Athena (cofres, notas, projetos), os
/// anexos enviados no chat, as imagens que o chat gerou e os arquivos adicionados direto —,
/// do mais recente ao mais antigo, com o tipo e a origem de cada um.
#[tauri::command]
pub async fn iris_library(state: tauri::State<'_, Core>) -> Result<Value, String> {
    iris_library_for(&state).await
}

pub(super) async fn iris_library_for(state: &Core) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let mut roots: Vec<AthenaRoot> = state.athena_roots(&prefs).into_iter().filter(|r| r.available).collect();
    for dir in prefs.system_folders() {
        if has_hidden_component(&dir) {
            continue;
        }
        let available = dir.canonicalize().ok().as_ref() == Some(&dir) && fs::read_dir(&dir).is_ok();
        let name = prefs.iris_folder_names.get(&dir.to_string_lossy().into_owned()).filter(|n| !n.trim().is_empty()).cloned()
            .unwrap_or_else(|| dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().into_owned());
        roots.push(AthenaRoot { id: iris_root_id(&dir), kind: "computer", available, name, path: dir });
    }
    let mut items = state.iris_stored()?;
    let projects_with_media: std::collections::HashSet<String> = items.iter()
        .filter_map(|(_, item)| item["root"].as_str().map(str::to_owned))
        .collect();
    // Projetos aparecem na Iris pelos arquivos enviados neles (não têm pasta na Athena).
    roots.extend(state.project_media_roots().into_iter().filter(|r| projects_with_media.contains(&r.id)));
    let (scanned, folders, athena_roots) = tauri::async_runtime::spawn_blocking(move || {
        let mut folders = Vec::new();
        let mut athena_roots = Vec::new();
        let mut out = Vec::new();
        for root in roots {
            let computer = root.kind == "computer";
            let limit = (!computer).then_some(athena::MAX_NOTES);
            let (entries, dirs) = if root.available { athena::scan_attachments(&root.path, limit) } else { Default::default() };
            let has_media = !entries.is_empty() || projects_with_media.contains(&root.id);
            let tree = json!({"id": root.id, "path": root.path, "name": root.name, "available": root.available, "folders": dirs, "hasMedia": has_media});
            if computer {
                folders.push(tree);
            } else if has_media {
                athena_roots.push(tree);
            }
            for found in entries {
                let Some(mime) = athena::attachment_mime(std::path::Path::new(&found.path)) else { continue };
                let folder = found.path.rsplit_once('/').map(|(f, _)| f.to_string()).unwrap_or_default();
                let place = if folder.is_empty() { root.name.clone() } else { format!("{} / {folder}", root.name) };
                out.push((found.modified, json!({
                    "key": format!("{}|{}", root.id, found.path), "kind": kind_of_mime(mime), "name": found.title, "source": if computer { "computer" } else { "athena" }, "place": place,
                    "date": found.modified, "bytes": found.bytes, "root": root.id, "path": found.path,
                })));
            }
        }
        (out, folders, athena_roots)
    }).await.map_err(|_| "Falha ao ler os cofres")?;
    items.extend(scanned);
    items.sort_by_key(|x| std::cmp::Reverse(x.0));
    Ok(json!({"items": items.into_iter().map(|(_, item)| item).collect::<Vec<_>>(), "roots": folders, "athenaRoots": athena_roots}))
}

pub(super) fn kind_of_mime(mime: &str) -> &'static str {
    if mime == "application/pdf" { "pdf" } else if mime.starts_with("video/") { "video" } else { "image" }
}

/// Move um anexo (imagem ou PDF) para outra pasta da mesma raiz.
/// Arrastar uma nota de um cofre para a Athena (ou outro cofre) e vice-versa. Notas e pastas
/// protegidas ficam de fora; os links para ela na raiz de origem não acompanham.
#[tauri::command]
pub fn athena_move_root(state: tauri::State<'_, Core>, root: String, path: String, to_root: String, folder: String) -> Result<Value, String> {
    if root == to_root { return Err("A nota já está nessa raiz".into()); }
    if linked_root(&root) || linked_root(&to_root) { return Err("Só notas dos cofres e da Athena mudam de lugar".into()); }
    let prefs = state.prefs()?;
    let (from_dir, to_dir) = (state.athena_path(&prefs, &root)?, state.athena_path(&prefs, &to_root)?);
    if protected(&from_dir, &path).is_some() || open_file(&from_dir, &path).is_some() || protected(&to_dir, &folder).is_some() {
        return Err("Notas e pastas protegidas não mudam de cofre".into());
    }
    let new = athena::move_between(&from_dir, &path, &to_dir, &folder)?;
    Ok(json!({"root": to_root, "path": new}))
}

/// Renomeia uma imagem, vídeo, PDF ou texto na mesma pasta (Athena e Iris), com os links das notas.
#[tauri::command]
pub async fn athena_rename_file(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String, name: String) -> Result<Value, String> {
    use tauri::Emitter;
    let dir = state.athena_path(&state.prefs()?, &root)?;
    if protected(&dir, &path).is_some() || open_file(&dir, &path).is_some() {
        return Err("Arquivos protegidos com senha não são renomeados por aqui".into());
    }
    let (new, changed) = tauri::async_runtime::spawn_blocking(move || athena::rename_attachment(&dir, &path, &name, true)).await.map_err(|_| "Falha ao renomear")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(json!({"path": new, "relinked": changed}))
}

/// Move uma imagem, vídeo, PDF ou texto para a lixeira (.trash) da raiz. A confirmação é da interface.
#[tauri::command]
pub async fn athena_trash_file(app: tauri::AppHandle, state: tauri::State<'_, Core>, root: String, path: String) -> Result<(), String> {
    use tauri::Emitter;
    let dir = state.athena_path(&state.prefs()?, &root)?;
    if protected(&dir, &path).is_some() || open_file(&dir, &path).is_some() {
        return Err("Arquivos protegidos com senha não são apagados por aqui".into());
    }
    tauri::async_runtime::spawn_blocking(move || athena::trash_attachment(&dir, &path)).await.map_err(|_| "Falha ao apagar")??;
    let _ = app.emit("notes-updated", json!({"root": root}));
    Ok(())
}

#[tauri::command]
pub fn athena_move_file(state: tauri::State<'_, Core>, root: String, path: String, folder: String) -> Result<String, String> {
    let dir = state.athena_path(&state.prefs()?, &root)?;
    let name = path.rsplit('/').next().unwrap_or(&path);
    let to = if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") };
    if athena::is_txt(std::path::Path::new(&path)) {
        if let Some(opened) = open_file(&dir, &path) {
            let (target, key) = opened?;
            return move_protected_text(&dir, &target, key, &to);
        }
        if athena_lock::protected_file_of(&dir, &to).is_some() {
            return Err("Já existe um texto protegido com esse nome nessa pasta".into());
        }
    }
    if protected(&dir, &path).is_some() || protected(&dir, &folder).is_some() {
        return move_across(&dir, &path, &to);
    }
    athena::move_attachment(&dir, &path, &folder)
}

/// Serviço único da Athena e da Iris para abrir uma mídia (imagem, vídeo ou PDF) no aplicativo
/// do sistema: um arquivo guardado na Ayla (`file`) ou um arquivo de uma raiz da Athena (`root` + `path`).
/// `reveal`: mostra o arquivo selecionado no explorador de arquivos (só de raízes; os guardados na
/// Ayla ficam na pasta interna dos dados).
#[tauri::command]
pub fn media_open(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>, reveal: Option<bool>) -> Result<(), String> {
    let reveal = reveal.unwrap_or(false);
    let target = match (file, root, path) {
        (Some(_), _, _) if reveal => return Err("Arquivos guardados na Ayla não ficam numa pasta sua".into()),
        (Some(id), _, _) => {
            let file = state.store.lock().map_err(|_| "Dados ocupados")?.file(&id).ok().flatten().ok_or("Arquivo não encontrado")?;
            stored_mime(&file).ok_or("Este tipo de arquivo não é uma mídia da Ayla")?;
            state.root.join(&file.path)
        }
        (None, Some(root), Some(path)) => {
            if !linked_root(&root) && protected(&state.athena_path(&state.prefs()?, &root)?, &path).is_some() {
                return Err("Arquivos de pastas protegidas só abrem na Athena".into());
            }
            readable_media_path(&state, &root, &path)?
        }
        _ => return Err("Arquivo não informado".into()),
    };
    if reveal { return crate::core::hand::show_in_folder(&target); }
    media::open_in_system(&target)
}

/// Caminho local de uma mídia da Iris, para anexá-la numa conversa nova ("Abrir na Ayla", o mesmo
/// fluxo do "Abrir com Ayla"). Arquivos de pastas protegidas ficam de fora.
#[tauri::command]
pub fn media_path(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>) -> Result<String, String> {
    let (source, _, _) = iris_source(&state, &file, &root, &path, "Arquivos de pastas protegidas só abrem na Athena")?;
    if !source.is_file() { return Err("Arquivo não encontrado".into()); }
    Ok(source.to_string_lossy().into_owned())
}

pub(super) fn trash_image(path: &std::path::Path) -> Result<(), String> {
    use webkit2gtk::gio::{self, prelude::FileExt};
    gio::File::for_path(path).trash(gio::Cancellable::NONE)
        .map_err(|_| "Não foi possível mover para a lixeira do sistema.".into())
}

/// Renomeia uma mídia da Iris: arquivo guardado na Ayla (só o nome mostrado), arquivo de uma pasta
/// conectada (no disco) ou de uma raiz da Athena (no disco, com os links das notas).
#[tauri::command]
pub async fn iris_rename(app: tauri::AppHandle, file: Option<String>, root: Option<String>, path: Option<String>, name: String) -> Result<Value, String> {
    use tauri::{Emitter, Manager};
    let result = tauri::async_runtime::spawn_blocking({ let app = app.clone(); move || -> Result<Value, String> {
        let state = app.state::<Core>();
        match (file, root, path) {
            (Some(id), None, None) => {
                let db = state.store.lock().map_err(|_| "Dados ocupados")?;
                let info = db.file(&id).map_err(|_| "Falha ao localizar o arquivo")?.ok_or("Arquivo não encontrado")?;
                let ext = std::path::Path::new(&info.name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let typed = name.trim();
                let stem = typed.strip_suffix(&format!(".{ext}")).unwrap_or(typed).trim();
                if stem.is_empty() || athena::file_name(stem) != stem { return Err("O nome não pode ter / \\ : * ? \" < > | # ^ [ ]".into()); }
                let new = if ext.is_empty() { stem.to_string() } else { format!("{stem}.{ext}") };
                db.rename_file(&id, &new).map_err(|_| "Não foi possível renomear")?;
                Ok(json!({"file": id, "name": new}))
            }
            (None, Some(root), Some(path)) => {
                let prefs = state.prefs()?;
                let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
                let place = iris_place(&state, &prefs, &root, folder, false)?;
                let (new, changed) = athena::rename_attachment(&place.root_dir, &path, &name, place.athena)?;
                Ok(json!({"root": root, "path": new, "relinked": changed, "athena": place.athena}))
            }
            _ => Err("Selecione uma imagem".into()),
        }
    }}).await.map_err(|_| "Falha ao renomear")??;
    if result["athena"] == true { let _ = app.emit("notes-updated", json!({"root": result["root"]})); }
    Ok(result)
}

#[tauri::command]
pub async fn iris_trash_image(app: tauri::AppHandle, file: Option<String>, root: Option<String>, path: Option<String>) -> Result<(), String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || trash_media(&app.state::<Core>(), &file, &root, &path, true))
        .await.map_err(|_| "Falha ao enviar a imagem para a lixeira")?
}

/// Manda uma mídia da Iris para a lixeira do sistema: arquivo guardado na Ayla (some também do
/// registro) ou raiz + caminho. `images_only`: o visualizador só exclui imagens.
pub(super) fn trash_media(state: &Core, file: &Option<String>, root: &Option<String>, path: &Option<String>, images_only: bool) -> Result<(), String> {
    let accepted = |mime: &str| if images_only { mime.starts_with("image/") } else { true };
    let wrong = if images_only { "Selecione uma imagem" } else { "Selecione uma imagem, um vídeo ou um PDF" };
    match (file, root, path) {
        (Some(id), None, None) => {
            let db = state.store.lock().map_err(|_| "Dados ocupados")?;
            let file = db.file(id).map_err(|_| "Falha ao localizar o arquivo")?.ok_or("Arquivo não encontrado")?;
            if !stored_mime(&file).is_some_and(accepted) {
                return Err(wrong.into());
            }
            trash_image(&state.root.join(&file.path))?;
            db.delete_file(id).map_err(|_| "O arquivo foi para a lixeira, mas a Ayla não conseguiu atualizar o registro.".to_string())?;
            Ok(())
        }
        (None, Some(root), Some(path)) => {
            let target = if linked_root(root) {
                readable_media_path(state, root, path)?
            } else {
                let dir = state.athena_path(&state.prefs()?, root)?.canonicalize().map_err(|_| "Pasta indisponível")?;
                if protected(&dir, path).is_some() {
                    return Err("Arquivos de pastas protegidas só saem pela Athena".into());
                }
                let relative = athena::safe_folder(path).ok_or("Caminho inválido")?;
                let target = dir.join(relative);
                if target.canonicalize().ok().as_ref() != Some(&target) || !target.is_file() {
                    return Err("Arquivo não encontrado".into());
                }
                target
            };
            if !athena::attachment_mime(&target).is_some_and(accepted) {
                return Err(wrong.into());
            }
            trash_image(&target)
        }
        _ => Err(wrong.into()),
    }
}

/// Origem de uma ampliação ou edição na Iris: arquivo guardado na Ayla ou raiz + caminho. Arquivos
/// protegidos com senha ficam de fora (`protected_message`).
pub(super) fn iris_source(state: &Core, file: &Option<String>, root: &Option<String>, path: &Option<String>, protected_message: &str) -> Result<(PathBuf, String, Option<FileInfo>), String> {
    match (file, root, path) {
        (Some(id), _, _) => {
            let info = state.store.lock().map_err(|_| "Dados ocupados")?.file(id).ok().flatten().ok_or("Arquivo não encontrado")?;
            Ok((state.root.join(&info.path), info.name.clone(), Some(info)))
        }
        (None, Some(root), Some(path)) => {
            if !linked_root(root) && protected(&state.athena_path(&state.prefs()?, root)?, path).is_some() {
                return Err(protected_message.into());
            }
            let source = readable_media_path(state, root, path)?;
            let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "arquivo".into());
            Ok((source, name, None))
        }
        _ => Err("Arquivo não informado".into()),
    }
}

/// Designs da Iris: os guardados e o estado do pacote de recursos (fontes e ícones).
#[tauri::command]
pub async fn design_list(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let (root, pack) = (state.root.clone(), state.root.join("runtimes"));
    tauri::async_runtime::spawn_blocking(move || json!({
        "designs": crate::core::design::list(&root),
        "pack": runtime::design_pack_installed(&pack),
        "packBytes": runtime::design_pack().iter().map(|f| f.bytes).sum::<u64>(),
    })).await.map_err(|_| "Falha ao ler os designs".into())
}

#[tauri::command]
pub async fn design_read(state: tauri::State<'_, Core>, id: String) -> Result<Value, String> {
    let root = state.root.clone();
    tauri::async_runtime::spawn_blocking(move || crate::core::design::read(&root, &id)).await.map_err(|_| "Falha ao abrir o design")?
}

#[tauri::command]
pub async fn design_save(state: tauri::State<'_, Core>, id: Option<String>, name: String, width: u32, height: u32, data: String, preview: String) -> Result<String, String> {
    let root = state.root.clone();
    tauri::async_runtime::spawn_blocking(move || crate::core::design::save(&root, crate::core::design::Save { id: id.as_deref(), name: &name, width, height, data: &data, preview: &preview }, store::id, store::now()))
        .await.map_err(|_| "Falha ao guardar o design")?
}

/// Manda o design para a lixeira do sistema (a interface confirma antes).
#[tauri::command]
pub fn design_delete(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    use webkit2gtk::gio::{self, prelude::FileExt};
    let dir = crate::core::design::path(&state.root, &id)?;
    gio::File::for_path(&dir).trash(gio::Cancellable::NONE).map_err(|_| "Não foi possível mover o design para a lixeira do sistema.".into())
}

/// Uma página pronta da exportação: a imagem (PNG ou JPEG em base64), o tamanho em pixels e, no
/// PDF, o tamanho da página em pontos.
#[derive(Deserialize)]
pub struct ExportPage { image: String, pixels: (u32, u32), page: Option<(f64, f64)> }

/// Exporta o design pronto (PNG, JPG ou PDF montado a partir de JPEGs): para a Iris (arquivo
/// guardado na Ayla) ou para o computador. `pages`: uma ou várias páginas (PNG/JPG viram uma
/// imagem por página; o PDF, um arquivo com todas). `image`/`pixels`/`page`: uma página só.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn design_export(app: tauri::AppHandle, state: tauri::State<'_, Core>, name: String, format: String, image: Option<String>,
    pixels: Option<(u32, u32)>, page: Option<(f64, f64)>, pages: Option<Vec<ExportPage>>, target: String) -> Result<Value, String> {
    let pages = match (pages, image) {
        (Some(pages), _) if !pages.is_empty() => pages,
        (_, Some(image)) => vec![ExportPage { image, pixels: pixels.ok_or("Tamanho da imagem ausente")?, page }],
        _ => return Err("Nada para exportar".into()),
    };
    if pages.len() > 500 { return Err("Páginas demais para exportar de uma vez".into()); }
    let decoded: Vec<Vec<u8>> = pages.iter().map(|p| base64::engine::general_purpose::STANDARD.decode(p.image.as_bytes()).map_err(|_| "Imagem da exportação inválida".to_string())).collect::<Result<_, _>>()?;
    let files: Vec<(String, Vec<u8>)> = match format.as_str() {
        "pdf" => {
            let list = pages.iter().zip(&decoded).map(|(p, bytes)| Ok((bytes.as_slice(), p.pixels, p.page.ok_or("Tamanho de página ausente")?))).collect::<Result<Vec<_>, String>>()?;
            vec![(crate::core::design::export_name(&name, "pdf"), crate::core::design::pdf_from_jpegs(&list)?)]
        }
        "png" | "jpg" => {
            let ok = |b: &[u8]| if format == "png" { b.starts_with(b"\x89PNG") } else { b.starts_with(&[0xFF, 0xD8]) };
            if !decoded.iter().all(|b| ok(b)) { return Err("Formato de exportação inválido".into()); }
            crate::core::design::page_names(&name, &format, decoded.len()).into_iter().zip(decoded).collect()
        }
        _ => return Err("Formato de exportação inválido".into()),
    };
    deliver_export(&app, &state, files, &target).await
}

/// Entrega os arquivos exportados: na Iris (guardados na Ayla) ou no computador (um arquivo pelo
/// diálogo de salvar; vários, numa pasta escolhida, sem sobrescrever o que já existe lá).
pub(crate) async fn deliver_export(app: &tauri::AppHandle, state: &Core, files: Vec<(String, Vec<u8>)>, target: &str) -> Result<Value, String> {
    if target == "computer" {
        if files.len() == 1 {
            let (file_name, bytes) = files.into_iter().next().ok_or("Nada para exportar")?;
            let Some(path) = crate::seletor::um(app, crate::seletor::Pedido::salvar(&file_name).titulo("Salvar design")).await? else { return Ok(json!({"cancelled": true})) };
            fs::write(&path, &bytes).map_err(|_| "Não foi possível salvar o arquivo")?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            return Ok(json!({"path": path, "name": name, "names": [name], "count": 1}));
        }
        let Some(dir) = crate::seletor::um(app, crate::seletor::Pedido::pasta().titulo("Pasta para as páginas do design")).await? else { return Ok(json!({"cancelled": true})) };
        let mut names = Vec::new();
        for (file_name, bytes) in files {
            let path = free_path(&dir, &file_name);
            fs::write(&path, &bytes).map_err(|_| "Não foi possível salvar as páginas")?;
            names.push(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(file_name));
        }
        return Ok(json!({"path": dir, "name": names.first(), "names": names, "count": names.len()}));
    }
    let mut names = Vec::new();
    let mut first = None;
    for (file_name, bytes) in files {
        let saved = state.store_file(&file_name, |dest| fs::write(dest, &bytes).map(|_| bytes.len() as u64).map_err(|_| "Não foi possível guardar a exportação".to_string()), None, true)?;
        first.get_or_insert(saved.id);
        names.push(saved.name);
    }
    Ok(json!({"file": first, "name": names.first(), "names": names, "count": names.len()}))
}

/// Caminho livre na pasta: o próprio nome ou "Nome (2).ext", "Nome (3).ext"…
pub(crate) fn free_path(dir: &std::path::Path, file_name: &str) -> PathBuf {
    let path = dir.join(file_name);
    if !path.exists() { return path; }
    let (stem, ext) = file_name.rsplit_once('.').map_or((file_name, String::new()), |(s, e)| (s, format!(".{e}")));
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(path)
}

/// Fontes do pacote (família e arquivos) e bytes de um arquivo, para o `FontFace` da interface.
#[tauri::command]
pub fn design_fonts(state: tauri::State<'_, Core>) -> Vec<Value> {
    crate::core::design::fonts(&state.root.join("runtimes").join(runtime::DESIGN_PACK))
}
#[tauri::command]
pub fn design_font(state: tauri::State<'_, Core>, file: String) -> Result<tauri::ipc::Response, String> {
    crate::core::design::font(&state.root.join("runtimes").join(runtime::DESIGN_PACK), &file).map(tauri::ipc::Response::new)
}
#[tauri::command]
pub async fn design_icons(state: tauri::State<'_, Core>, query: String, offset: Option<usize>) -> Result<Value, String> {
    let pack = state.root.join("runtimes").join(runtime::DESIGN_PACK);
    tauri::async_runtime::spawn_blocking(move || crate::core::design::icons(&pack, &query, offset.unwrap_or(0), 60)).await.map_err(|_| "Falha ao ler os ícones".into())
}

/// Uma imagem da Iris (ou da Athena) como data URL, para entrar no design sem "sujar" o canvas.
#[tauri::command]
pub async fn design_image(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>) -> Result<String, String> {
    let (source, name, _) = iris_source(&state, &file, &root, &path, "Imagens de pastas protegidas não entram nos designs")?;
    tauri::async_runtime::spawn_blocking(move || image_data_url(&source, &name)).await.map_err(|_| "Falha ao ler a imagem")?
}

/// Imagem do computador como data URL para um design (formatos que o canvas lê, até 25 MB).
pub(super) fn image_data_url(source: &std::path::Path, name: &str) -> Result<String, String> {
    let mime = match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png", Some("jpg" | "jpeg" | "jfif") => "image/jpeg", Some("webp") => "image/webp",
        Some("gif") => "image/gif", Some("svg") => "image/svg+xml", Some("avif") => "image/avif", Some("bmp") => "image/bmp",
        _ => return Err("Este formato de imagem não entra nos designs".into()),
    };
    if fs::metadata(source).map(|m| m.len()).unwrap_or(u64::MAX) > 25 << 20 { return Err("Imagem grande demais para o design (até 25 MB)".into()); }
    let bytes = fs::read(source).map_err(|_| "Não foi possível ler a imagem")?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Bancos de imagens dos designs: o Openverse (sem chave) e as fontes livres com chave guardada
/// em Configurações › Busca de imagens (nunca devolve as chaves).
#[tauri::command]
pub fn design_image_sources(state: tauri::State<'_, Core>) -> Vec<Value> {
    let keys = state.image_keys();
    let mut out = vec![json!({"id": "openverse", "label": "Openverse"})];
    for (id, key) in [("unsplash", &keys.unsplash), ("pexels", &keys.pexels), ("pixabay", &keys.pixabay)] {
        if key.is_some() { out.push(json!({"id": id, "label": crate::core::images::label(id)})); }
    }
    out
}

/// Busca num banco de imagens (um por vez: a interface pede a todos juntos e mostra cada um quando
/// chega, sem esperar o mais lento). Só o termo buscado sai do computador.
#[tauri::command]
pub async fn design_image_search(state: tauri::State<'_, Core>, query: String, provider: String) -> Result<Vec<crate::core::images::Item>, String> {
    use crate::core::images;
    let query: String = query.trim().chars().take(100).collect();
    let provider: &'static str = ["openverse", "unsplash", "pexels", "pixabay"].into_iter().find(|p| *p == provider).ok_or("Fonte desconhecida")?;
    if query.is_empty() { return Ok(Vec::new()); }
    let (items, failed) = images::search(&search_client()?, images::Kind::Free, &query, &state.image_keys(), &[provider]).await;
    if !failed.is_empty() { return Err(format!("{} não respondeu", images::label(provider))); }
    Ok(items)
}

/// Baixa uma imagem encontrada para entrar no design (data URL), com o crédito. Só baixa das
/// fontes da busca; no Openverse, o endereço vem do próprio Openverse pelo id, não da interface.
#[tauri::command]
pub async fn design_image_fetch(state: tauri::State<'_, Core>, item: Value) -> Result<Value, String> {
    fetch_design_image(&state, &item).await
}

pub(super) async fn fetch_design_image(state: &Core, item: &Value) -> Result<Value, String> {
    use crate::core::images;
    let provider = item["provider"].as_str().unwrap_or("");
    let client = search_client()?;
    let full = if provider == "openverse" {
        let id = item["id"].as_str().filter(|id| images::openverse_id(id)).ok_or("Imagem desconhecida")?;
        let data: Value = client.get(format!("https://api.openverse.org/v1/images/{id}/")).send().await.map_err(|_| "O Openverse não respondeu")?
            .error_for_status().map_err(|_| "O Openverse não encontrou a imagem")?.json().await.map_err(|_| "Resposta inválida do Openverse")?;
        if images::openverse_license(data["license"].as_str().unwrap_or("")).is_none() { return Err("A licença desta imagem não permite usá-la num design".into()); }
        data["url"].as_str().filter(|u| crate::core::hand_abas::endereco_publico(u)).ok_or("A imagem não tem endereço público")?.to_string()
    } else {
        let full = item["full"].as_str().unwrap_or("");
        if !images::PROVIDERS.contains(&provider) || !images::allowed_download(provider, full) { return Err("Endereço de imagem não reconhecido".into()); }
        if provider == "unsplash" {
            if let (Some(ping), Some(key)) = (item["download_ping"].as_str().filter(|p| images::allowed_ping(p)), state.image_keys().unsplash) {
                let _ = client.get(ping).header("Authorization", format!("Client-ID {key}")).send().await;
            }
        }
        full.to_string()
    };
    let response = client.get(&full).timeout(std::time::Duration::from_secs(90)).send().await.map_err(|_| "Não foi possível baixar a imagem")?
        .error_for_status().map_err(|_| "A fonte não entregou a imagem")?;
    let bytes = crate::core::http_body::complete(response, 25 << 20, "Imagem grande demais para o design (até 25 MB)", "Download interrompido").await?;
    let mime = match images::image_extension(&bytes).ok_or("O arquivo baixado não é uma imagem")? { "png" => "image/png", "webp" => "image/webp", _ => "image/jpeg" };
    Ok(json!({"url": format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)), "credit": images::credit(item)}))
}

/// Iris: o editor de vídeo precisa do FFmpeg (download opcional, o mesmo da leitura de vídeos).
#[tauri::command]
pub fn iris_editor(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>) -> Result<Value, String> {
    use crate::core::editor;
    let bytes = runtime::artifacts().into_iter().find(|a| a.id == "ffmpeg").map_or(0, |a| a.bytes);
    let (source, _, _) = iris_source(&state, &file, &root, &path, "Arquivos protegidos com senha não são editados")?;
    let video = athena::attachment_mime(&source).unwrap_or("").starts_with("video/");
    let replaceable = if video { editor::video_replaceable(&source) } else { editor::image_replaceable(&source) };
    Ok(json!({"ffmpeg": state.runtime.tool("ffmpeg", "ffmpeg").is_some(), "ffmpeg_bytes": bytes, "replaceable": replaceable}))
}

/// Guarda o resultado pronto (`output`, oculto na pasta do original): como cópia ao lado
/// ("foto-editada.jpg") ou, com `replace`, no lugar do original. Arquivo guardado na Ayla vira outro
/// arquivo guardado do mesmo projeto (ou tem o conteúdo trocado).
#[allow(clippy::too_many_arguments)]
pub(super) fn iris_keep_edit(state: &Core, output: &std::path::Path, source: &std::path::Path, name: &str, stored: Option<FileInfo>, root: Option<String>, path: Option<String>, extension: &str, replace: bool) -> Result<Value, String> {
    use crate::core::editor;
    if replace {
        fs::rename(output, source).map_err(|_| "Não foi possível substituir o original")?;
        if let Some(info) = &stored {
            let bytes = fs::metadata(source).map(|m| m.len() as i64).map_err(|_| "Arquivo editado indisponível")?;
            let sha = models::hash(source).map_err(|_| "Não foi possível ler o arquivo editado")?;
            state.store.lock().map_err(|_| "Dados ocupados")?.replace_file_content(&info.id, bytes, &sha).map_err(|_| "O arquivo foi substituído, mas a Ayla não conseguiu atualizar o registro")?;
            return Ok(json!({"file": info.id, "name": info.name, "replaced": true}));
        }
        return Ok(json!({"root": root, "path": path, "name": name, "replaced": true}));
    }
    match stored {
        Some(info) => {
            let new_name = editor::copy_name(&info.name, extension, |_| false);
            let saved = state.store_file(&new_name, |dest| fs::rename(output, dest).or_else(|_| fs::copy(output, dest).map(|_| ()))
                .map_err(|_| "Não foi possível guardar o arquivo editado".to_string()).and_then(|_| fs::metadata(dest).map(|m| m.len()).map_err(|_| "Arquivo editado indisponível".to_string())), info.project_id.clone(), true)?;
            Ok(json!({"file": saved.id, "name": saved.name}))
        }
        None => {
            let dir = source.parent().ok_or("Pasta inválida")?;
            let new_name = editor::copy_name(name, extension, |n| dir.join(n).exists());
            fs::rename(output, dir.join(&new_name)).map_err(|_| "Não foi possível salvar o arquivo editado")?;
            let relative = path.as_deref().map(|p| p.rsplit_once('/').map_or(new_name.clone(), |(dir, _)| format!("{dir}/{new_name}")));
            Ok(json!({"root": root, "path": relative, "name": new_name}))
        }
    }
}

/// Iris: edita uma imagem (girar, espelhar, recortar, redimensionar, brilho, contraste e saturação).
/// Por padrão salva uma cópia ao lado; `replace` troca o original (a interface confirma antes).
#[tauri::command]
pub async fn iris_edit_image(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>,
    edit: crate::core::editor::ImageEdit, replace: bool) -> Result<Value, String> {
    use crate::core::editor;
    edit.check()?;
    let (source, name, stored) = iris_source(&state, &file, &root, &path, "Imagens protegidas com senha não são editadas")?;
    let mime = athena::attachment_mime(&source).unwrap_or("");
    if !mime.starts_with("image/") || mime == "image/gif" {
        return Err("Só imagens paradas podem ser editadas aqui (GIF fica de fora)".into());
    }
    if replace && !editor::image_replaceable(&source) {
        return Err("Este formato não pode ser substituído; salve uma cópia".into());
    }
    let extension = editor::image_extension(&source);
    let output = editor::working_file(source.parent().ok_or("Pasta inválida")?, extension);
    let job = { let (source, output) = (source.clone(), output.clone()); tauri::async_runtime::spawn_blocking(move || editor::edit_image(&source, &output, &edit)) };
    let result = job.await.map_err(|_| "O editor parou".to_string()).and_then(|r| r);
    if let Err(error) = result { let _ = fs::remove_file(&output); return Err(error); }
    let kept = iris_keep_edit(&state, &output, &source, &name, stored, root, path, extension, replace);
    let _ = fs::remove_file(&output);
    kept
}

/// Iris: edita um vídeo com o FFmpeg (cortar início e fim, girar, recortar o quadro, tirar o som) e
/// exporta em MP4. Progresso: {type: "progress", percent}; interromper: `cancel_job`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn iris_edit_video(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>,
    edit: crate::core::editor::VideoEdit, replace: bool, request_id: String, events: Channel<Value>) -> Result<Value, String> {
    use crate::core::editor;
    edit.check()?;
    let ffmpeg = state.runtime.tool("ffmpeg", "ffmpeg").ok_or("Baixe o FFmpeg primeiro")?;
    let (source, name, stored) = iris_source(&state, &file, &root, &path, "Vídeos protegidos com senha não são editados")?;
    if !athena::attachment_mime(&source).unwrap_or("").starts_with("video/") {
        return Err("Selecione um vídeo".into());
    }
    if replace && !editor::video_replaceable(&source) {
        return Err("Só vídeos MP4 podem ser substituídos; salve uma cópia".into());
    }
    let output = editor::working_file(source.parent().ok_or("Pasta inválida")?, "mp4");
    let token = state.job(&request_id)?;
    let job = {
        let (source, output) = (source.clone(), output.clone());
        tauri::async_runtime::spawn_blocking(move || {
            let mut last = -1.0;
            editor::run_video(&ffmpeg, &edit, &source, &output, &token, |percent| {
                if percent - last >= 1.0 || percent >= 100.0 { last = percent; let _ = events.send(json!({"type": "progress", "percent": percent})); }
            })
        })
    };
    let result = job.await.map_err(|_| "O editor parou".to_string()).and_then(|r| r);
    state.finish(&request_id);
    if let Err(error) = result { let _ = fs::remove_file(&output); return Err(error); }
    let kept = iris_keep_edit(&state, &output, &source, &name, stored, root, path, "mp4", replace);
    let _ = fs::remove_file(&output);
    kept
}

/// Iris: o ampliador (download opcional) está instalado? E o tamanho do download.
#[tauri::command]
pub fn iris_upscaler(state: tauri::State<'_, Core>) -> Value {
    let bytes = runtime::artifacts().into_iter().find(|a| a.id == "upscale").map_or(0, |a| a.bytes);
    let upscayl: Vec<Value> = crate::core::upscale::find_upscayl().map(|u| crate::core::upscale::upscayl_models(&u.models)).unwrap_or_default()
        .into_iter().map(|model| json!({"id": format!("upscayl:{model}"), "label": crate::core::upscale::upscayl_label(&model)})).collect();
    json!({"installed": runtime::find_binary(&state.root.join("runtimes").join("upscale"), "realesrgan-ncnn-vulkan").is_some(), "bytes": bytes, "upscayl": upscayl})
}

/// Uma ampliação por vez (a placa de vídeo é uma só); solta ao sair, mesmo com erro.
pub(super) static UPSCALING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) struct UpscaleTurn;
impl UpscaleTurn {
    pub(super) fn take() -> Result<Self, String> {
        use std::sync::atomic::Ordering;
        UPSCALING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).map(|_| Self).map_err(|_| "Já há um upscale em andamento".into())
    }
}
impl Drop for UpscaleTurn {
    fn drop(&mut self) { UPSCALING.store(false, std::sync::atomic::Ordering::Release); }
}

/// Iris: amplia uma imagem (2x, 3x ou 4x) com o Real-ESRGAN e salva uma cópia ao lado; o original
/// não muda. `modelo`: "foto" ou "anime". Progresso: {type: "progress", percent}. Interromper:
/// `cancel_job` com o mesmo `request_id`.
#[tauri::command]
pub async fn iris_upscale(state: tauri::State<'_, Core>, file: Option<String>, root: Option<String>, path: Option<String>,
    modelo: String, scale: u32, request_id: String, events: Channel<Value>) -> Result<Value, String> {
    let _turn = UpscaleTurn::take()?;
    let tool = upscaler(&state, &modelo)?;
    // Origem e pasta da cópia: ao lado do original; arquivo guardado na Ayla vira outro arquivo guardado.
    let (source, name, stored) = iris_source(&state, &file, &root, &path, "Imagens protegidas com senha não passam por upscale")?;
    let work_dir = if stored.is_some() { state.root.join("work") } else { source.parent().ok_or("Pasta inválida")?.to_path_buf() };
    let token = state.job(&request_id)?;
    let job = {
        let (source, work_dir) = (source.clone(), work_dir.clone());
        tauri::async_runtime::spawn_blocking(move || {
            let mut last = -1.0;
            upscale_into(&tool, &source, &work_dir, scale, &token, |percent| {
                if percent - last >= 1.0 || percent >= 100.0 { last = percent; let _ = events.send(json!({"type": "progress", "percent": percent})); }
            })
        })
    };
    let result = job.await.map_err(|_| "O upscale parou".to_string()).and_then(|r| r);
    state.finish(&request_id);
    let (output, extension) = result?;
    let finished = (|| -> Result<Value, String> {
        match stored {
            Some(info) => keep_stored_upscale(&state, &info, &output, scale, extension),
            None => {
                let new_name = crate::core::upscale::output_name(&name, scale, extension, |n| work_dir.join(n).exists());
                fs::rename(&output, work_dir.join(&new_name)).map_err(|_| "Não foi possível salvar a imagem do upscale")?;
                let relative = path.as_deref().map(|p| p.rsplit_once('/').map_or(new_name.clone(), |(dir, _)| format!("{dir}/{new_name}")));
                Ok(json!({"root": root, "path": relative, "name": new_name}))
            }
        }
    })();
    let _ = fs::remove_file(&output);
    finished
}

/// Programa, pasta dos modelos e modelo do upscale: do Upscayl já instalado ("upscayl:<nome>") ou
/// do Real-ESRGAN baixado pela Ayla ("foto" ou "anime").
pub(super) type Upscaler = (PathBuf, PathBuf, String);
pub(super) fn upscaler(state: &Core, modelo: &str) -> Result<Upscaler, String> {
    use crate::core::upscale;
    match modelo.strip_prefix("upscayl:") {
        Some(name) => {
            let found = upscale::find_upscayl().ok_or("O Upscayl não foi encontrado neste computador")?;
            let model = upscale::upscayl_models(&found.models).into_iter().find(|m| m == name).ok_or("Modelo do Upscayl não encontrado")?;
            Ok((found.binary, found.models, model))
        }
        None => {
            let binary = runtime::find_binary(&state.root.join("runtimes").join("upscale"), "realesrgan-ncnn-vulkan").ok_or("Baixe o upscale primeiro")?;
            let models = binary.parent().map(|dir| dir.join("models")).ok_or("Upscale incompleto")?;
            Ok((binary, models, upscale::model_name(modelo).ok_or("Modelo inválido")?.to_string()))
        }
    }
}

/// Amplia `source` num arquivo oculto dentro de `work_dir` e devolve esse arquivo e a extensão
/// final. Confere o tipo e o tamanho antes; limpa os temporários (e a saída, se falhar). Bloqueia:
/// chamar fora do laço assíncrono.
pub(super) fn upscale_into(tool: &Upscaler, source: &std::path::Path, work_dir: &std::path::Path, scale: u32, token: &CancellationToken, mut report: impl FnMut(f64)) -> Result<(PathBuf, &'static str), String> {
    use crate::core::upscale;
    let mime = athena::attachment_mime(source).unwrap_or("");
    if !mime.starts_with("image/") || mime == "image/gif" {
        return Err("Só imagens paradas passam por upscale (GIF fica de fora)".into());
    }
    let (width, height) = upscale::dimensions(source).ok_or("Não foi possível ler a imagem")?;
    upscale::check_size(width, height, scale)?;
    let extension = match upscale::output_extension(source) { "webp" if scale != upscale::NATIVE_SCALE && !upscale::writes_webp() => "png", other => other };
    fs::create_dir_all(work_dir).map_err(|_| "Não foi possível preparar a pasta")?;
    let output = upscale::working_file(work_dir, extension);
    let converted = (!upscale::reads_directly(source)).then(|| upscale::working_file(work_dir, "png"));
    let input = converted.clone().unwrap_or_else(|| source.to_path_buf());
    // 2x e 3x: amplia em 4x num PNG oculto e reduz depois (ver upscale::NATIVE_SCALE).
    let native = (scale != upscale::NATIVE_SCALE).then(|| upscale::working_file(work_dir, "png"));
    let (binary, models, model) = tool;
    let result = (|| {
        if let Some(temporary) = &converted { upscale::to_png(source, temporary)?; }
        match &native {
            None => upscale::run(binary, models, &input, &output, model, token, &mut report),
            Some(native) => {
                upscale::run(binary, models, &input, native, model, token, |p| report(p * 0.95))?;
                upscale::shrink(native, &output, width * scale, height * scale)?;
                report(100.0);
                Ok(())
            }
        }
    })();
    if let Some(temporary) = &converted { let _ = fs::remove_file(temporary); }
    if let Some(native) = &native { let _ = fs::remove_file(native); }
    if let Err(error) = result { let _ = fs::remove_file(&output); return Err(error); }
    Ok((output, extension))
}

/// Upscale de um arquivo guardado na Ayla: vira outro arquivo guardado, no mesmo projeto.
pub(super) fn keep_stored_upscale(state: &Core, info: &FileInfo, output: &std::path::Path, scale: u32, extension: &str) -> Result<Value, String> {
    let new_name = crate::core::upscale::output_name(&info.name, scale, extension, |_| false);
    let saved = state.store_file(&new_name, |dest| fs::rename(output, dest).or_else(|_| fs::copy(output, dest).map(|_| ()))
        .map_err(|_| "Não foi possível guardar a imagem".to_string()).and_then(|_| fs::metadata(dest).map(|m| m.len()).map_err(|_| "Imagem do upscale indisponível".to_string())), info.project_id.clone(), true)?;
    Ok(json!({"file": saved.id, "name": saved.name}))
}

/// Item escolhido na grade da Iris: arquivo guardado na Ayla ou raiz + caminho.
#[derive(Deserialize)]
pub struct IrisTarget { pub(super) file: Option<String>, pub(super) root: Option<String>, pub(super) path: Option<String> }
/// Pasta escolhida na lateral da Iris (`path` vazio = a raiz inteira).
#[derive(Deserialize)]
pub struct IrisFolder { pub(super) root: String, pub(super) path: String }

/// Pasta de uma raiz da Iris (conectada no Sistema ou da Athena), conferida no disco.
#[derive(Debug)]
pub(super) struct IrisPlace { pub(super) root_dir: PathBuf, pub(super) dir: PathBuf, pub(super) internal: bool, pub(super) athena: bool }

/// `whole`: a pasta inteira vai mudar de lugar ou para a lixeira, então nada dentro dela pode estar
/// protegido. Sem `whole`, basta ela não estar dentro de uma pasta protegida.
pub(super) fn iris_place(state: &Core, prefs: &Preferences, root: &str, path: &str, whole: bool) -> Result<IrisPlace, String> {
    let (root_dir, internal, athena) = if root.starts_with(crate::core::external::PREFIX) {
        // Aberta pelo gerenciador de arquivos: a própria pasta do arquivo, como uma pasta conectada.
        (state.opened.media_dir(root).ok_or("Este arquivo não está mais aberto; abra-o de novo pelo gerenciador de arquivos")?, false, false)
    } else if root.starts_with("iris:") {
        let dir = prefs.system_folders().into_iter().find(|d| iris_root_id(d) == root && !has_hidden_component(d)).ok_or("Pasta conectada indisponível")?;
        (dir, false, false)
    } else {
        let kind = state.athena_roots(prefs).into_iter().find(|r| r.id == root).map(|r| r.kind).ok_or("Esta pasta não está mais na Ayla")?;
        (state.athena_path(prefs, root)?, kind != "vault", true)
    };
    let root_dir = root_dir.canonicalize().map_err(|_| "Pasta indisponível")?;
    let relative = athena::safe_folder(path).filter(|r| !has_hidden_component(r)).ok_or("Pasta inválida")?;
    let dir = root_dir.join(&relative);
    if dir.canonicalize().ok().as_ref() != Some(&dir) || !dir.is_dir() {
        return Err("Pasta não encontrada".into());
    }
    if athena {
        if athena_lock::protected_folder_of(&root_dir, path).is_some() {
            return Err("Pastas protegidas ficam de fora; use a Athena".into());
        }
        if whole && athena_lock::protected_folders(&root_dir).into_iter().chain(athena_lock::protected_files(&root_dir))
            .any(|f| crate::core::iris_batch::covered(&[path], &f)) {
            return Err("Esta pasta tem arquivos protegidos; mova ou exclua pela Athena".into());
        }
    }
    Ok(IrisPlace { root_dir, dir, internal, athena })
}

impl IrisPlace {
    /// Pasta das cópias de um upscale de `dir` (esta pasta ou uma de dentro): ao lado dela. Na
    /// pasta principal da Athena da Ayla ou de um projeto, que ficam nos dados da Ayla, vai dentro.
    pub(super) fn upscale_dir(&self, dir: &std::path::Path, scale: u32) -> Result<PathBuf, String> {
        if self.internal && dir == self.root_dir {
            return Ok(dir.join(crate::core::iris_batch::upscale_folder_name("Imagens", scale)));
        }
        crate::core::iris_batch::upscale_dir(dir, scale)
    }
    /// A pasta das cópias de `dir` fica fora desta raiz (upscale da pasta principal)?
    pub(super) fn upscale_outside(&self, dir: &std::path::Path) -> bool {
        !self.internal && dir == self.root_dir
    }
}

/// Conecta na Iris a pasta das cópias de um upscale da pasta principal (que fica fora dela), para
/// o resultado aparecer direto na Iris. Não conecta se ela já estiver dentro de uma pasta conectada
/// ou de uma raiz da Athena (as imagens apareceriam duas vezes). Devolve se conectou.
pub(super) fn iris_connect_output(state: &Core, dir: &std::path::Path) -> Result<bool, String> {
    let dir = dir.canonicalize().map_err(|_| "Pasta indisponível")?;
    if has_hidden_component(&dir) {
        return Ok(false);
    }
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    let mut folders = prefs.system_folders();
    let inside = |root: &std::path::Path| root.canonicalize().is_ok_and(|root| dir.starts_with(root));
    if folders.iter().any(|f| inside(f)) || state.athena_roots(&prefs).iter().any(|r| r.available && inside(&r.path)) {
        return Ok(false);
    }
    folders.push(dir);
    prefs.iris_folder = None;
    prefs.iris_folders = folders;
    store.save(&prefs).map_err(|_| "Não foi possível conectar a pasta".to_string())?;
    Ok(true)
}

pub(super) fn last_part(path: &str) -> String {
    path.trim_end_matches('/').rsplit('/').next().filter(|p| !p.is_empty()).unwrap_or(path).to_string()
}

/// Rótulo de um item no relatório do lote.
pub(super) fn target_label(state: &Core, target: &IrisTarget) -> String {
    match (&target.file, &target.path) {
        (Some(id), _) => state.store.lock().ok().and_then(|db| db.file(id).ok().flatten()).map_or_else(|| "arquivo".into(), |f| f.name),
        (None, Some(path)) => last_part(path),
        _ => "arquivo".into(),
    }
}

/// O item está dentro de uma das pastas também escolhidas (já entra com a pasta)?
pub(super) fn inside_chosen(folders: &[IrisFolder], target: &IrisTarget) -> bool {
    let (Some(root), Some(path), None) = (&target.root, &target.path, &target.file) else { return false };
    let chosen: Vec<&str> = folders.iter().filter(|f| &f.root == root).map(|f| f.path.as_str()).collect();
    crate::core::iris_batch::covered(&chosen, path)
}

/// Pastas escolhidas sem as que já estão dentro de outra escolhida.
pub(super) fn outer_folders(folders: &[IrisFolder]) -> Vec<&IrisFolder> {
    folders.iter().filter(|f| !folders.iter().any(|o| !std::ptr::eq(*f, o) && o.root == f.root && o.path != f.path
        && crate::core::iris_batch::covered(&[o.path.as_str()], &f.path))).collect()
}

/// Upscale em lote: imagens soltas e pastas inteiras (com as subpastas). As cópias vão para uma
/// pasta nova ao lado da pasta de origem ("Fotos (upscale 4x)", com a mesma estrutura de
/// subpastas); arquivos guardados na Ayla viram outros arquivos guardados. Uma imagem por vez;
/// as que não passam ficam no relatório. Progresso: {type: "progress", done, total, name, percent}.
#[tauri::command]
pub async fn iris_upscale_batch(state: tauri::State<'_, Core>, items: Vec<IrisTarget>, folders: Vec<IrisFolder>,
    modelo: String, scale: u32, request_id: String, events: Channel<Value>) -> Result<Value, String> {
    use crate::core::iris_batch;
    // Pasta do arquivo, pasta-base "… (upscale 4x)" e se a base fica fora da raiz (conectar ao terminar).
    enum Out { Dir(PathBuf, PathBuf, bool), Stored(Box<FileInfo>) }
    let _turn = UpscaleTurn::take()?;
    if !(2..=4).contains(&scale) {
        return Err("Escolha 2x, 3x ou 4x".into());
    }
    let tool = upscaler(&state, &modelo)?;
    let prefs = state.prefs()?;
    let mut skipped: Vec<Value> = Vec::new();
    // (origem, rótulo, saída). Saída em pasta: (pasta do arquivo, pasta-base "… (upscale 4x)").
    let mut jobs: Vec<(PathBuf, String, Out)> = Vec::new();
    for folder in outer_folders(&folders) {
        let label = if folder.path.is_empty() { "pasta principal".to_string() } else { last_part(&folder.path) };
        let place = match iris_place(&state, &prefs, &folder.root, &folder.path, false) {
            Ok(place) => place,
            Err(reason) => { skipped.push(json!({"name": label, "reason": reason})); continue; }
        };
        let base = place.upscale_dir(&place.dir, scale)?;
        let outside = place.upscale_outside(&place.dir);
        let found = iris_batch::images_in(&place.dir,
            |p| athena::attachment_mime(p).is_some_and(|m| m.starts_with("image/") && m != "image/gif" && m != "image/svg+xml"),
            athena_lock::is_protected);
        if found.is_empty() {
            skipped.push(json!({"name": label, "reason": "Nenhuma imagem para upscale nesta pasta"}));
        }
        for (source, relative) in found {
            let dir = relative.parent().map_or(base.clone(), |p| base.join(p));
            jobs.push((source, relative.to_string_lossy().into_owned(), Out::Dir(dir, base.clone(), outside)));
        }
    }
    for item in items.iter().filter(|item| !inside_chosen(&folders, item)) {
        let label = target_label(&state, item);
        let found = iris_source(&state, &item.file, &item.root, &item.path, "Imagens protegidas com senha não passam por upscale").and_then(|(source, _, stored)| {
            let out = match (stored, &item.root) {
                (Some(info), _) => Out::Stored(Box::new(info)),
                (None, Some(root)) => {
                    let place = iris_place(&state, &prefs, root, "", false)?;
                    let parent = source.parent().ok_or("Pasta inválida")?;
                    let base = place.upscale_dir(parent, scale)?;
                    Out::Dir(base.clone(), base, place.upscale_outside(parent))
                }
                _ => return Err("Arquivo não informado".to_string()),
            };
            Ok((source, out))
        });
        match found {
            Ok((source, out)) => jobs.push((source, label, out)),
            Err(reason) => skipped.push(json!({"name": label, "reason": reason})),
        }
    }
    if jobs.len() > iris_batch::MAX_IMAGES {
        return Err(format!("São mais de {} imagens; escolha menos de uma vez", iris_batch::MAX_IMAGES));
    }
    let total = jobs.len();
    let token = state.job(&request_id)?;
    let (mut done, mut interrupted) = (0, false);
    let mut created: Vec<PathBuf> = Vec::new();
    let mut saved_in: Vec<String> = Vec::new();
    let mut to_connect: Vec<PathBuf> = Vec::new();
    for (index, (source, label, out)) in jobs.into_iter().enumerate() {
        if token.is_cancelled() { interrupted = true; break; }
        let _ = events.send(json!({"type": "progress", "done": index, "total": total, "name": label, "percent": 0}));
        let work_dir = match &out {
            Out::Dir(dir, _, _) => {
                // Lembra as pastas criadas agora, para apagar as que ficarem vazias.
                let mut missing: Vec<PathBuf> = dir.ancestors().take_while(|d| !d.exists()).map(|d| d.to_path_buf()).collect();
                missing.reverse();
                created.extend(missing);
                dir.clone()
            }
            Out::Stored(_) => state.root.join("work"),
        };
        let job = {
            let (tool, source, work_dir, token, events, label) = (tool.clone(), source.clone(), work_dir.clone(), token.clone(), events.clone(), label.clone());
            tauri::async_runtime::spawn_blocking(move || {
                let mut last = -1.0;
                upscale_into(&tool, &source, &work_dir, scale, &token, |percent| {
                    if percent - last >= 1.0 || percent >= 100.0 {
                        last = percent;
                        let _ = events.send(json!({"type": "progress", "done": index, "total": total, "name": label, "percent": percent}));
                    }
                })
            })
        };
        let result = job.await.map_err(|_| "O upscale parou".to_string()).and_then(|r| r).and_then(|(output, extension)| {
            let kept = match &out {
                Out::Stored(info) => keep_stored_upscale(&state, info, &output, scale, extension).map(|_| ()),
                Out::Dir(dir, base, outside) => {
                    if *outside && !to_connect.contains(base) { to_connect.push(base.clone()); }
                    let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "imagem".into());
                    let name = iris_batch::free_name(dir, &stem, extension);
                    fs::rename(&output, dir.join(name)).map_err(|_| "Não foi possível salvar a imagem do upscale".to_string()).map(|_| {
                        let folder = base.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        if !saved_in.contains(&folder) { saved_in.push(folder); }
                    })
                }
            };
            let _ = fs::remove_file(&output);
            kept
        });
        match result {
            Ok(()) => done += 1,
            Err(_) if token.is_cancelled() => { interrupted = true; break; }
            Err(reason) => skipped.push(json!({"name": label, "reason": reason})),
        }
    }
    state.finish(&request_id);
    for dir in created.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
    let connected: Vec<String> = to_connect.iter().filter(|dir| dir.is_dir() && iris_connect_output(&state, dir).unwrap_or(false))
        .filter_map(|dir| dir.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    Ok(json!({"done": done, "total": total, "skipped": skipped, "interrupted": interrupted, "folders": saved_in, "connected": connected}))
}

/// Lixeira em lote: itens (imagens, vídeos e PDFs) e pastas inteiras, com tudo dentro. A pasta
/// conectada em si não vai para a lixeira (para isso há o Desconectar).
#[tauri::command]
pub async fn iris_trash_batch(app: tauri::AppHandle, items: Vec<IrisTarget>, folders: Vec<IrisFolder>) -> Result<Value, String> {
    use tauri::{Emitter, Manager};
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Core>();
        let prefs = state.prefs()?;
        let (mut done, mut skipped, mut athena_changed) = (0, Vec::<Value>::new(), false);
        for folder in outer_folders(&folders) {
            let label = last_part(&folder.path);
            let result = if folder.path.is_empty() {
                Err("A pasta principal não vai para a lixeira; para tirar da Iris, use Desconectar".to_string())
            } else {
                iris_place(&state, &prefs, &folder.root, &folder.path, true).and_then(|place| {
                    athena_changed |= place.athena;
                    trash_image(&place.dir)
                })
            };
            match result { Ok(()) => done += 1, Err(reason) => skipped.push(json!({"name": label, "reason": reason})) }
        }
        for item in items.iter().filter(|item| !inside_chosen(&folders, item)) {
            match trash_media(&state, &item.file, &item.root, &item.path, false) {
                Ok(()) => { done += 1; athena_changed |= item.root.as_deref().is_some_and(|r| !linked_root(r)); }
                Err(reason) => skipped.push(json!({"name": target_label(&state, item), "reason": reason})),
            }
        }
        if athena_changed { let _ = app.emit("notes-updated", json!({})); }
        Ok(json!({"done": done, "skipped": skipped}))
    }).await.map_err(|_| "Falha ao mover para a lixeira")?
}

/// Mover em lote para uma pasta (`root` + `path`) das conectadas no Sistema ou dos cofres. Dentro do
/// mesmo cofre, usa o mover da Athena (os links das notas para as notas de uma pasta movida são
/// atualizados; anexos são achados pelo nome). Arquivos guardados na Ayla não se movem.
#[tauri::command]
pub async fn iris_move_batch(app: tauri::AppHandle, items: Vec<IrisTarget>, folders: Vec<IrisFolder>, root: String, path: String) -> Result<Value, String> {
    use tauri::{Emitter, Manager};
    tauri::async_runtime::spawn_blocking(move || {
        let (report, athena_changed) = move_batch(&app.state::<Core>(), &items, &folders, &root, &path)?;
        if athena_changed { let _ = app.emit("notes-updated", json!({})); }
        Ok(report)
    }).await.map_err(|_| "Falha ao mover")?
}

/// Corpo do [`iris_move_batch`]: o relatório e se algum cofre ou nota da Athena mudou.
pub(super) fn move_batch(state: &Core, items: &[IrisTarget], folders: &[IrisFolder], root: &str, path: &str) -> Result<(Value, bool), String> {
        let prefs = state.prefs()?;
        let dest = iris_place(state, &prefs, root, path, false)?;
        let same_vault = |other: &str| dest.athena && other == root;
        let (mut done, mut skipped, mut athena_changed) = (0, Vec::<Value>::new(), dest.athena);
        for folder in outer_folders(folders) {
            let label = last_part(&folder.path);
            let result = if folder.path.is_empty() {
                Err("A pasta principal não muda de lugar".to_string())
            } else {
                iris_place(state, &prefs, &folder.root, &folder.path, true).and_then(|place| {
                    athena_changed |= place.athena;
                    if same_vault(&folder.root) {
                        let to = if path.is_empty() { label.clone() } else { format!("{path}/{label}") };
                        if to == folder.path { return Err("Já está nessa pasta".into()); }
                        athena::rename_folder(&place.root_dir, &folder.path, &to).map(|_| ())
                    } else {
                        crate::core::iris_batch::move_entry(&place.dir, &dest.dir).map(|_| ())
                    }
                })
            };
            match result { Ok(()) => done += 1, Err(reason) => skipped.push(json!({"name": label, "reason": reason})) }
        }
        for item in items.iter().filter(|item| !inside_chosen(folders, item)) {
            let label = target_label(state, item);
            let result = match (&item.file, &item.root, &item.path) {
                (Some(_), _, _) => Err("Anexos do chat e imagens da Ayla ficam guardados na Ayla".to_string()),
                (None, Some(from), Some(from_path)) => {
                    let source_place = iris_place(state, &prefs, from, "", false);
                    source_place.and_then(|place| {
                        athena_changed |= place.athena;
                        if place.athena && protected(&place.root_dir, from_path).is_some() {
                            return Err("Arquivos de pastas protegidas só saem pela Athena".into());
                        }
                        if same_vault(from) {
                            if from_path.rsplit_once('/').map_or("", |(dir, _)| dir) == path { return Err("Já está nessa pasta".into()); }
                            athena::move_attachment(&place.root_dir, from_path, path).map(|_| ())
                        } else {
                            crate::core::iris_batch::move_entry(&readable_media_path(state, from, from_path)?, &dest.dir).map(|_| ())
                        }
                    })
                }
                _ => Err("Arquivo não informado".into()),
            };
            match result { Ok(()) => done += 1, Err(reason) => skipped.push(json!({"name": label, "reason": reason})) }
        }
        Ok((json!({"done": done, "skipped": skipped}), athena_changed))
}

/// Destinos do "Mover" da Iris: as pastas conectadas no Sistema e os cofres e notas da Athena, com
/// as subpastas (sem ocultas nem protegidas).
#[tauri::command]
pub async fn iris_destinations(state: tauri::State<'_, Core>) -> Result<Value, String> {
    let prefs = state.prefs()?;
    let mut roots: Vec<(String, String, &'static str, PathBuf)> = prefs.system_folders().into_iter()
        .filter(|d| !has_hidden_component(d) && d.is_dir())
        .map(|d| (iris_root_id(&d), d.file_name().unwrap_or(d.as_os_str()).to_string_lossy().into_owned(), "computer", d)).collect();
    roots.extend(state.athena_roots(&prefs).into_iter().filter(|r| r.available && r.path.is_dir()).map(|r| (r.id, r.name, "athena", r.path)));
    tauri::async_runtime::spawn_blocking(move || {
        let out: Vec<Value> = roots.into_iter().map(|(id, name, kind, dir)| {
            let athena_root = kind == "athena";
            let folders: Vec<String> = athena::folders(&dir).into_iter()
                .filter(|f| !athena_root || athena_lock::protected_folder_of(&dir, f).is_none()).collect();
            json!({"id": id, "name": name, "kind": kind, "path": dir, "folders": folders})
        }).collect();
        json!(out)
    }).await.map_err(|_| "Falha ao listar as pastas".into())
}

// ------------------------------------------------------------------------------------------------
// Fichas de RPG (Athena + Iris): o PDF continua no cofre e é editado no próprio lugar. A Ayla acha
// as fichas e monta o mapa sozinha; o mapa, os valores que ela gravou e o registro ficam nos dados
// da Ayla (`fichas/registro.json`) e a cópia de antes da primeira edição em `backups/fichas/`.

/// Uma gravação de ficha por vez (registro, backup e PDF andam juntos).
pub(super) static FICHAS: Mutex<()> = Mutex::new(());
/// PDFs maiores que isso não são fichas (livros de regras ficam de fora da busca).
pub(super) const FICHA_MAX_PAGINAS: u32 = 40;
