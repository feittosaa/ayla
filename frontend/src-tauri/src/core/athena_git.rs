//! Versionamento das notas da Athena com Git, no lugar do plugin obsidian-git.
//!
//! Os plugins do Obsidian só rodam dentro do Obsidian; a Ayla não os executa. Para o Git, ela
//! roda o `git` na pasta do cofre seguindo as configurações do próprio obsidian-git
//! (`.obsidian/plugins/obsidian-git/data.json`): mensagem de commit, formato da data, intervalo
//! automático, puxar ao abrir, puxar antes de enviar e merge/rebase. Nunca força envio e não roda
//! enquanto o Obsidian estiver aberto (o plugin já cuida disso lá). As credenciais são as do
//! próprio Git (remoto, SSH ou gerenciador de credenciais); a Ayla não guarda nenhuma.
use serde::Serialize;
use std::{
    path::Path,
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    /// Minutos entre sincronizações automáticas (0: só manual).
    pub interval: u64,
    pub message: String,
    pub date_format: String,
    pub pull_on_open: bool,
    pub push: bool,
    pub pull_before_push: bool,
    pub rebase: bool,
    /// O cofre tem o obsidian-git configurado.
    pub plugin: bool,
}

impl Default for Settings {
    /// Padrões do obsidian-git.
    fn default() -> Self {
        Self {
            interval: 0,
            message: "vault backup: {{date}}".into(),
            date_format: "YYYY-MM-DD HH:mm:ss".into(),
            pull_on_open: false,
            push: true,
            pull_before_push: true,
            rebase: false,
            plugin: false,
        }
    }
}

/// Configurações do obsidian-git no cofre, ou os padrões dele.
pub fn settings(root: &Path) -> Settings {
    let mut out = Settings::default();
    let plugins = root.join(".obsidian/community-plugins.json");
    out.plugin = std::fs::read_to_string(plugins).is_ok_and(|t| t.contains("\"obsidian-git\""));
    let Ok(text) = std::fs::read_to_string(root.join(".obsidian/plugins/obsidian-git/data.json")) else { return out };
    let Ok(data) = serde_json::from_str::<serde_json::Value>(&text) else { return out };
    if let Some(minutes) = data["autoSaveInterval"].as_u64() {
        out.interval = minutes.min(24 * 60);
    }
    if let Some(message) = data["autoCommitMessage"].as_str().or_else(|| data["commitMessage"].as_str()).filter(|m| !m.trim().is_empty()) {
        out.message = message.chars().take(500).collect();
    }
    if let Some(format) = data["commitDateFormat"].as_str().filter(|f| !f.trim().is_empty()) {
        out.date_format = format.chars().take(100).collect();
    }
    out.pull_on_open = data["autoPullOnBoot"].as_bool().unwrap_or(false);
    out.push = !data["disablePush"].as_bool().unwrap_or(false);
    out.pull_before_push = data["pullBeforePush"].as_bool().unwrap_or(true);
    out.rebase = data["syncMethod"].as_str() == Some("rebase");
    out
}

/// Formato de data do obsidian-git (Moment.js) para o chrono: YYYY, MM, DD, HH, mm, ss.
pub fn chrono_format(moment: &str) -> String {
    let mut out = String::new();
    let mut rest = moment;
    let tokens = [("YYYY", "%Y"), ("YY", "%y"), ("MM", "%m"), ("DD", "%d"), ("HH", "%H"), ("hh", "%I"), ("mm", "%M"), ("ss", "%S"), ("A", "%p")];
    'outer: while !rest.is_empty() {
        for (token, format) in tokens {
            if let Some(after) = rest.strip_prefix(token) {
                out.push_str(format);
                rest = after;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        if c == '%' {
            out.push_str("%%");
        } else {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Mensagem do commit com `{{date}}`, `{{hostname}}` e `{{numFiles}}`.
pub fn commit_message(settings: &Settings, now: chrono::NaiveDateTime, files: usize) -> String {
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or_default();
    settings
        .message
        .replace("{{date}}", &now.format(&chrono_format(&settings.date_format)).to_string())
        .replace("{{hostname}}", &host)
        .replace("{{numFiles}}", &files.to_string())
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null());
    command
}

fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = git(root).args(args).output().map_err(|_| "O Git não está disponível neste computador".to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let detail = String::from_utf8_lossy(&out.stderr);
        Err(clean_error(&detail))
    }
}

/// Erro do Git em uma linha, sem credenciais que possam estar no endereço do remoto.
pub fn clean_error(detail: &str) -> String {
    let line = detail.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("o Git recusou a operação");
    let mut out = String::new();
    for word in line.split(' ') {
        if let Some((scheme, rest)) = word.split_once("://") {
            if let Some((_, host)) = rest.split_once('@') {
                out.push_str(&format!("{scheme}://{host} "));
                continue;
            }
        }
        out.push_str(word);
        out.push(' ');
    }
    out.trim().chars().take(300).collect()
}

/// Cofre com repositório Git próprio na raiz.
pub fn is_repo(root: &Path) -> bool {
    root.join(".git").exists()
}

/// Obsidian aberto (instalação comum ou Flatpak): a Ayla não sincroniza ao mesmo tempo.
pub fn obsidian_running() -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else { return false };
    entries.flatten().any(|entry| {
        std::fs::read_to_string(entry.path().join("comm")).is_ok_and(|name| name.trim().eq_ignore_ascii_case("obsidian"))
    })
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Change {
    pub path: String,
    /// "novo", "modificado", "apagado", "renomeado" ou "conflito".
    pub kind: &'static str,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Commit {
    pub message: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub repo: bool,
    pub branch: String,
    /// Arquivos alterados ainda sem commit.
    pub changes: usize,
    /// Os primeiros arquivos alterados (até `MAX_FILES`).
    pub files: Vec<Change>,
    pub remote: bool,
    /// Ramo ligado a um remoto: só então há commits a enviar ou a receber.
    pub upstream: bool,
    /// Commits locais ainda não enviados e do remoto ainda não puxados (pelo último contato).
    pub ahead: usize,
    pub behind: usize,
    pub last_commit: Option<Commit>,
    pub settings: Option<Settings>,
}

pub const MAX_FILES: usize = 200;

/// `git status --porcelain -z`: caminho e tipo de cada mudança (renomeações trazem o nome novo).
pub fn parse_changes(raw: &str) -> Vec<Change> {
    let mut out = Vec::new();
    let mut parts = raw.split('\0').filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let (code, path) = (&entry[..2], &entry[3..]);
        let kind = match code {
            "??" => "novo",
            c if c.contains('U') || c == "AA" || c == "DD" => "conflito",
            c if c.contains('R') || c.contains('C') => {
                parts.next();
                "renomeado"
            }
            c if c.contains('D') => "apagado",
            c if c.contains('A') => "novo",
            _ => "modificado",
        };
        out.push(Change { path: path.to_string(), kind });
    }
    out
}

/// As duas versões de um arquivo alterado: a do último commit e a de agora (para comparar lado
/// a lado). Arquivo novo não tem a de antes; apagado não tem a de agora.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Versions {
    pub before: Option<String>,
    pub after: Option<String>,
    /// Não é texto (imagem, PDF…): não dá para comparar linha a linha.
    pub binary: bool,
    /// Passa do limite para comparar aqui.
    pub too_big: bool,
}

const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;

pub fn versions(root: &Path, path: &str) -> Result<Versions, String> {
    let relative = Path::new(path);
    if path.is_empty() || relative.is_absolute() || relative.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return Err("Caminho inválido".into());
    }
    if !is_repo(root) { return Err("Esta pasta não está no Git".into()); }
    let before = git(root).args(["show", &format!("HEAD:{path}")]).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
    let file = root.join(relative);
    let after = file.is_file().then(|| std::fs::read(&file)).transpose().map_err(|_| "Não consegui ler o arquivo")?;
    let big = |b: &Option<Vec<u8>>| b.as_ref().is_some_and(|b| b.len() > MAX_DIFF_BYTES);
    let binary = |b: &Option<Vec<u8>>| b.as_ref().is_some_and(|b| b.contains(&0) || std::str::from_utf8(b).is_err());
    if big(&before) || big(&after) { return Ok(Versions { too_big: true, ..Default::default() }); }
    if binary(&before) || binary(&after) { return Ok(Versions { binary: true, ..Default::default() }); }
    let text = |b: Option<Vec<u8>>| b.map(|b| String::from_utf8(b).unwrap_or_default());
    Ok(Versions { before: text(before), after: text(after), binary: false, too_big: false })
}

/// Desfaz as alterações ainda sem commit de um arquivo (como "Descartar alterações" do VS Code),
/// sem perder nada: a versão de agora vai para a lixeira da raiz (`.trash/`) antes de voltar à do
/// último commit; um arquivo novo vai inteiro para a lixeira. Renomeados e conflitos ficam de fora.
pub fn discard(root: &Path, path: &str) -> Result<(), String> {
    let relative = Path::new(path);
    if path.is_empty() || relative.is_absolute() || relative.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return Err("Caminho inválido".into());
    }
    if !is_repo(root) { return Err("Esta pasta não está no Git".into()); }
    let raw = run(root, &["status", "--porcelain", "-z", "--untracked-files=all", "--", path])?;
    let Some(change) = parse_changes(&raw).into_iter().find(|c| c.path == path) else { return Ok(()) };
    let file = root.join(relative);
    match change.kind {
        "renomeado" | "conflito" => Err("Renomeações e conflitos não podem ser desfeitos por aqui".into()),
        "novo" => {
            run(root, &["rm", "-q", "--cached", "--ignore-unmatch", "--", path])?;
            if file.is_file() { to_trash(root, &file, false)?; }
            Ok(())
        }
        _ => {
            if file.is_file() { to_trash(root, &file, true)?; }
            run(root, &["checkout", "HEAD", "--", path]).map(|_| ())
        }
    }
}

/// Copia (ou move) o arquivo para `.trash/` da raiz com um nome livre (`nome 2.md`…).
fn to_trash(root: &Path, file: &Path, copy: bool) -> Result<(), String> {
    let bin = root.join(".trash");
    std::fs::create_dir_all(&bin).map_err(|_| "Não foi possível criar a lixeira")?;
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut target = bin.join(format!("{stem}{ext}"));
    let mut n = 2;
    while target.exists() {
        target = bin.join(format!("{stem} {n}{ext}"));
        n += 1;
    }
    let done = if copy { std::fs::copy(file, &target).map(|_| ()) } else { std::fs::rename(file, &target) };
    done.map_err(|_| "Não foi possível guardar a versão de agora na lixeira".into())
}

pub fn status(root: &Path) -> Status {
    if !is_repo(root) {
        return Status::default();
    }
    let files = run(root, &["status", "--porcelain", "-z", "--untracked-files=all"]).map(|o| parse_changes(&o)).unwrap_or_default();
    let upstream = run(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).is_ok();
    let (ahead, behind) = if upstream {
        run(root, &["rev-list", "--left-right", "--count", "HEAD...@{u}"]).ok().and_then(|o| {
            let mut n = o.split_whitespace().map(|v| v.parse::<usize>().unwrap_or(0));
            Some((n.next()?, n.next()?))
        }).unwrap_or((0, 0))
    } else {
        (0, 0)
    };
    let last_commit = run(root, &["log", "-1", "--format=%s%x1f%ct"]).ok().and_then(|o| {
        let (message, at) = o.trim().split_once('\u{1f}')?;
        Some(Commit { message: message.to_string(), at: at.parse().ok()? })
    });
    Status {
        repo: true,
        branch: run(root, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|b| b.trim().to_string()).unwrap_or_default(),
        changes: files.len(),
        files: files.into_iter().take(MAX_FILES).collect(),
        remote: run(root, &["remote"]).is_ok_and(|r| !r.trim().is_empty()),
        upstream,
        ahead,
        behind,
        last_commit,
        settings: Some(settings(root)),
    }
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Outcome {
    pub committed: usize,
    pub pulled: bool,
    pub pushed: bool,
    /// Texto para a pessoa: o que aconteceu ou o que impediu.
    pub message: String,
}

/// A lixeira (`.trash/`, notas apagadas) nunca vai para o GitHub: entra no `.gitignore` do cofre
/// (ou da Athena) e sai do repositório o que já tinha sido enviado, ficando só neste computador.
pub fn keep_trash_out(root: &Path) -> Result<(), String> {
    let file = root.join(".gitignore");
    let current = std::fs::read_to_string(&file).unwrap_or_default();
    let ignored = current.lines().map(str::trim).any(|l| matches!(l, ".trash" | ".trash/" | "/.trash" | "/.trash/"));
    if !ignored {
        let joint = if current.is_empty() || current.ends_with('\n') { "" } else { "\n" };
        std::fs::write(&file, format!("{current}{joint}# Lixeira (notas apagadas): fica só neste computador\n.trash/\n"))
            .map_err(|_| "Não foi possível atualizar o .gitignore")?;
    }
    run(root, &["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--", ".trash"])?;
    Ok(())
}

/// Commit das mudanças, puxar (se configurado) e enviar. Em conflito, desfaz o merge/rebase em
/// andamento e avisa, sem perder nada do que está na pasta.
pub fn sync(root: &Path, settings: &Settings, now: chrono::NaiveDateTime) -> Result<Outcome, String> {
    if !is_repo(root) {
        return Err("Esta pasta não é um repositório Git.".into());
    }
    let mut outcome = Outcome::default();
    keep_trash_out(root)?;
    let changed: Vec<String> = run(root, &["status", "--porcelain"])?.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect();
    if !changed.is_empty() {
        run(root, &["add", "-A"])?;
        run(root, &["commit", "-q", "-m", &commit_message(settings, now, changed.len())])?;
        outcome.committed = changed.len();
    }
    let remote = run(root, &["remote"]).ok().and_then(|r| r.lines().next().map(|l| l.trim().to_string())).filter(|r| !r.is_empty());
    let has_remote = remote.is_some();
    // Ramo sem vínculo com o remoto (primeiro envio): não há o que puxar; envia criando o vínculo.
    let upstream = run(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).is_ok();
    if has_remote && upstream && settings.pull_before_push {
        let pulled = if settings.rebase { run(root, &["pull", "-q", "--rebase"]) } else { run(root, &["pull", "-q", "--no-rebase", "--no-edit"]) };
        if let Err(error) = pulled {
            if root.join(".git/MERGE_HEAD").exists() {
                let _ = run(root, &["merge", "--abort"]);
            }
            if root.join(".git/rebase-merge").exists() || root.join(".git/rebase-apply").exists() {
                let _ = run(root, &["rebase", "--abort"]);
            }
            outcome.message = format!("Não deu para puxar do GitHub: {error}. As notas ficaram como estavam; resolva o conflito no Obsidian ou no terminal.");
            return Ok(outcome);
        }
        outcome.pulled = true;
    }
    if has_remote && settings.push {
        let pushed = if upstream { run(root, &["push", "-q"]) } else { run(root, &["push", "-q", "-u", remote.as_deref().unwrap_or("origin"), "HEAD"]) };
        match pushed {
            Ok(_) => outcome.pushed = true,
            Err(error) => {
                outcome.message = format!("Commit feito, mas o envio falhou: {error}");
                return Ok(outcome);
            }
        }
    }
    outcome.message = match (outcome.committed, outcome.pushed, has_remote) {
        (0, true, _) => "Tudo em dia com o GitHub.".into(),
        (n, true, _) => format!("{n} {} versionado{} e enviado{}.", if n == 1 { "arquivo" } else { "arquivos" }, if n == 1 { "" } else { "s" }, if n == 1 { "" } else { "s" }),
        (0, false, false) => "Nada a versionar (sem remoto configurado).".into(),
        (n, false, _) => format!("{n} {} versionado{} localmente.", if n == 1 { "arquivo" } else { "arquivos" }, if n == 1 { "" } else { "s" }),
    };
    Ok(outcome)
}

/// Só puxar (opção "puxar ao abrir" do obsidian-git). Em conflito, desfaz e avisa.
pub fn pull(root: &Path, settings: &Settings) -> Result<(), String> {
    if !is_repo(root) || run(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).is_err() {
        return Ok(());
    }
    let result = if settings.rebase { run(root, &["pull", "-q", "--rebase", "--autostash"]) } else { run(root, &["pull", "-q", "--no-rebase", "--no-edit"]) };
    if result.is_err() {
        if root.join(".git/MERGE_HEAD").exists() {
            let _ = run(root, &["merge", "--abort"]);
        }
        if root.join(".git/rebase-merge").exists() || root.join(".git/rebase-apply").exists() {
            let _ = run(root, &["rebase", "--abort"]);
        }
    }
    result.map(|_| ())
}

/// Link para abrir a nota no Obsidian (os plugins rodam lá).
pub fn obsidian_link(absolute: &Path) -> String {
    let mut encoded = String::new();
    for byte in absolute.to_string_lossy().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => encoded.push(*byte as char),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("obsidian://open?path={encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ayla-git-{}", super::super::store::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn at() -> chrono::NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 11, 21).unwrap().and_hms_opt(14, 5, 9).unwrap()
    }

    #[test]
    fn lixeira_sai_do_repositorio_e_fica_no_computador() {
        let root = temp();
        let git = |args: &[&str]| assert!(Command::new("git").current_dir(&root).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success(), "{args:?}");
        git(&["init", "-q"]);
        git(&["config", "user.email", "teste@ayla.local"]);
        git(&["config", "user.name", "Teste"]);
        std::fs::create_dir_all(root.join(".trash")).unwrap();
        std::fs::write(root.join(".trash/NPC.md"), "x\n").unwrap();
        std::fs::write(root.join(".gitignore"), ".obsidian\n.trash/NPC.md").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "com lixeira"]);
        keep_trash_out(&root).unwrap();
        keep_trash_out(&root).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".gitignore")).unwrap(), ".obsidian\n.trash/NPC.md\n# Lixeira (notas apagadas): fica só neste computador\n.trash/\n", "mantém o que havia, uma vez só");
        assert!(!run(&root, &["ls-files"]).unwrap().contains(".trash/"), "sai do repositório");
        assert!(root.join(".trash/NPC.md").is_file(), "continua na lixeira deste computador");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn versoes_do_commit_e_de_agora_para_comparar() {
        let root = temp();
        let git = |args: &[&str]| assert!(Command::new("git").current_dir(&root).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success(), "{args:?}");
        git(&["init", "-q"]);
        git(&["config", "user.email", "teste@ayla.local"]);
        git(&["config", "user.name", "Teste"]);
        std::fs::create_dir_all(root.join("Ganchos")).unwrap();
        std::fs::write(root.join("Ganchos/Gancho 1.md"), "a\nb\n").unwrap();
        std::fs::write(root.join("velha.md"), "some\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "início"]);
        std::fs::write(root.join("Ganchos/Gancho 1.md"), "a\nc\n").unwrap();
        std::fs::remove_file(root.join("velha.md")).unwrap();
        std::fs::write(root.join("nova.md"), "oi\n").unwrap();
        std::fs::write(root.join("foto.png"), [0u8, 159, 146, 150]).unwrap();
        let v = versions(&root, "Ganchos/Gancho 1.md").unwrap();
        assert_eq!((v.before.as_deref(), v.after.as_deref()), (Some("a\nb\n"), Some("a\nc\n")));
        assert_eq!(versions(&root, "velha.md").unwrap().after, None, "apagado: só a de antes");
        assert_eq!(versions(&root, "nova.md").unwrap().before, None, "novo: só a de agora");
        assert!(versions(&root, "foto.png").unwrap().binary);
        assert!(versions(&root, "../fora.md").is_err() && versions(&root, "/etc/passwd").is_err(), "nunca sai da raiz");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn desfazer_volta_ao_commit_e_guarda_a_versao_de_agora_na_lixeira() {
        let root = temp();
        let git = |args: &[&str]| assert!(Command::new("git").current_dir(&root).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success(), "{args:?}");
        git(&["init", "-q"]);
        git(&["config", "user.email", "teste@ayla.local"]);
        git(&["config", "user.name", "Teste"]);
        std::fs::write(root.join(".gitignore"), ".trash/\n").unwrap();
        std::fs::write(root.join("todo.md"), "a\n").unwrap();
        std::fs::write(root.join("velha.md"), "some\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "início"]);
        std::fs::write(root.join("todo.md"), "a\nb\n").unwrap();
        std::fs::remove_file(root.join("velha.md")).unwrap();
        std::fs::write(root.join("nova.md"), "oi\n").unwrap();
        std::fs::write(root.join("preparada.md"), "x\n").unwrap();
        git(&["add", "preparada.md"]);
        discard(&root, "todo.md").unwrap();
        assert_eq!(std::fs::read_to_string(root.join("todo.md")).unwrap(), "a\n", "volta ao último commit");
        assert_eq!(std::fs::read_to_string(root.join(".trash/todo.md")).unwrap(), "a\nb\n", "a versão de agora fica na lixeira");
        discard(&root, "velha.md").unwrap();
        assert_eq!(std::fs::read_to_string(root.join("velha.md")).unwrap(), "some\n", "apagado volta");
        discard(&root, "nova.md").unwrap();
        discard(&root, "preparada.md").unwrap();
        assert!(!root.join("nova.md").exists() && root.join(".trash/nova.md").is_file(), "novo vai para a lixeira");
        assert!(!root.join("preparada.md").exists() && root.join(".trash/preparada.md").is_file());
        assert!(status(&root).files.is_empty(), "sem alterações pendentes");
        discard(&root, "todo.md").unwrap();
        assert!(!root.join(".trash/todo 2.md").exists(), "sem alteração: nada a fazer");
        assert!(discard(&root, "../fora.md").is_err() && discard(&root, "/etc/passwd").is_err(), "nunca sai da raiz");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn segue_as_configuracoes_do_obsidian_git() {
        let root = temp();
        assert_eq!(settings(&root), Settings::default());
        std::fs::create_dir_all(root.join(".obsidian/plugins/obsidian-git")).unwrap();
        std::fs::write(root.join(".obsidian/community-plugins.json"), r#"["dataview","obsidian-git"]"#).unwrap();
        std::fs::write(root.join(".obsidian/plugins/obsidian-git/data.json"), r#"{"autoSaveInterval":10,"autoCommitMessage":"backup {{date}} ({{numFiles}})","commitDateFormat":"DD/MM/YYYY HH:mm","autoPullOnBoot":true,"disablePush":false,"pullBeforePush":true,"syncMethod":"rebase"}"#).unwrap();
        let s = settings(&root);
        assert!(s.plugin && s.pull_on_open && s.rebase && s.push);
        assert_eq!(s.interval, 10);
        assert_eq!(commit_message(&s, at(), 3), "backup 21/11/2026 14:05 (3)");
        assert_eq!(chrono_format("YYYY-MM-DD HH:mm:ss"), "%Y-%m-%d %H:%M:%S");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn mudancas_do_status_porcelain() {
        let raw = " M Notas/a.md\0?? nova pasta/b.md\0R  c.md\0antiga.md\0 D d.md\0UU e.md\0A  f.md\0";
        let kinds: Vec<(String, &str)> = parse_changes(raw).into_iter().map(|c| (c.path, c.kind)).collect();
        assert_eq!(kinds, vec![("Notas/a.md".into(), "modificado"), ("nova pasta/b.md".into(), "novo"), ("c.md".into(), "renomeado"), ("d.md".into(), "apagado"), ("e.md".into(), "conflito"), ("f.md".into(), "novo")]);
    }

    #[test]
    fn erros_sem_credenciais_e_link_do_obsidian() {
        let error = clean_error("fatal: unable to access 'https://ghp_SEGREDO@github.com/eu/notas.git/': Could not resolve host");
        assert!(!error.contains("ghp_SEGREDO") && error.contains("github.com/eu/notas.git"), "{error}");
        assert_eq!(obsidian_link(Path::new("/home/eu/Cofre/Ideias de RPG.md")), "obsidian://open?path=/home/eu/Cofre/Ideias%20de%20RPG.md");
    }

    /// Repositório real com remoto local: commit, puxar e enviar, e conflito desfeito sem perder nada.
    #[test]
    fn sincroniza_com_remoto_e_desfaz_conflito() {
        let base = temp();
        let remote = base.join("remoto.git");
        let (vault, other) = (base.join("cofre"), base.join("outro"));
        let quiet = |dir: &Path, args: &[&str]| assert!(git(dir).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success(), "{args:?}");
        quiet(&base, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
        for dir in [&vault, &other] {
            quiet(&base, &["clone", "-q", remote.to_str().unwrap(), dir.to_str().unwrap()]);
            quiet(dir, &["config", "user.email", "teste@ayla.local"]);
            quiet(dir, &["config", "user.name", "Teste"]);
            quiet(dir, &["checkout", "-q", "-b", "main"]);
        }
        std::fs::write(vault.join("Nota.md"), "um\n").unwrap();
        std::fs::create_dir_all(vault.join(".trash")).unwrap();
        std::fs::write(vault.join(".trash/Apagada.md"), "x\n").unwrap();
        let first = sync(&vault, &Settings::default(), at()).unwrap();
        assert_eq!((first.committed, first.pushed), (2, true), "a nota e o .gitignore, sem a lixeira: {}", first.message);
        assert!(!run(&vault, &["ls-files"]).unwrap().contains(".trash") && vault.join(".trash/Apagada.md").is_file());
        let clean = status(&vault);
        assert_eq!((clean.changes, clean.ahead, clean.behind, clean.upstream), (0, 0, 0, true));
        assert!(clean.last_commit.is_some_and(|c| c.at > 0));
        std::fs::write(vault.join("Nova.md"), "x\n").unwrap();
        std::fs::write(vault.join("Nota.md"), "um e meio\n").unwrap();
        let mut files = status(&vault).files;
        files.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(files, vec![Change { path: "Nota.md".into(), kind: "modificado" }, Change { path: "Nova.md".into(), kind: "novo" }]);
        std::fs::remove_file(vault.join("Nova.md")).unwrap();
        std::fs::write(vault.join("Nota.md"), "um\n").unwrap();
        // Outro computador muda a mesma linha; aqui também: conflito.
        quiet(&other, &["pull", "-q", "origin", "main"]);
        std::fs::write(other.join("Nota.md"), "dois\n").unwrap();
        quiet(&other, &["commit", "-q", "-am", "outro"]);
        quiet(&other, &["push", "-q", "origin", "main"]);
        std::fs::write(vault.join("Nota.md"), "três\n").unwrap();
        let conflict = sync(&vault, &Settings::default(), at()).unwrap();
        assert!(!conflict.pushed && conflict.message.contains("conflito"), "{}", conflict.message);
        assert_eq!(std::fs::read_to_string(vault.join("Nota.md")).unwrap(), "três\n", "nada se perde");
        assert!(!vault.join(".git/MERGE_HEAD").exists(), "merge desfeito");
        let _ = std::fs::remove_dir_all(&base);
    }
}
