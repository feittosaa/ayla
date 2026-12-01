//! Hand · tema do GRUB: lista os temas da pasta `~/grub-themes` (repositório da pessoa, cada tema
//! com `theme.txt`, `preview.png` e `tema.json`), mostra qual está ativo (lendo `GRUB_THEME` em
//! `/etc/default/grub`) e aplica o escolhido: copia para `/usr/share/grub/themes`, ajusta o
//! `GRUB_THEME` e roda `grub2-mkconfig`. A senha de administrador vem de um modal da Ayla, vai só
//! pela entrada do `sudo -S` e nunca é guardada, registrada nem devolvida.
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const INSTALADOS: &str = "/usr/share/grub/themes";
const CONFIG: &str = "/etc/default/grub";

/// Pasta dos temas: `AYLA_GRUB_THEMES_DIR` (testes) ou `~/grub-themes`.
pub fn pasta() -> PathBuf {
    std::env::var_os("AYLA_GRUB_THEMES_DIR").map(PathBuf::from).unwrap_or_else(|| super::hand::home().join("grub-themes"))
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Tema {
    pub id: String,
    pub nome: String,
    pub descricao: String,
    /// Já copiado para `/usr/share/grub/themes` (aplicar de novo atualiza a cópia).
    pub instalado: bool,
    pub tem_preview: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Estado {
    pub pasta: String,
    /// Pasta do tema que o GRUB usa agora (o último trecho de `GRUB_THEME`).
    pub ativo: Option<String>,
    pub temas: Vec<Tema>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Resultado {
    pub ativo: String,
    /// Fim da saída do `grub2-mkconfig`, para a pessoa conferir.
    pub saida: String,
}

#[derive(Deserialize, Default)]
struct Meta {
    nome: Option<String>,
    descricao: Option<String>,
}

/// O id é o nome da pasta e vira parte de um caminho do sistema: só letras minúsculas, números e hífen.
pub fn id_valido(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Pasta do tema em uso, a partir do texto do `/etc/default/grub` (ignora linhas comentadas).
pub fn tema_ativo(config: &str) -> Option<String> {
    let valor = config.lines().map(str::trim).find_map(|l| l.strip_prefix("GRUB_THEME="))?;
    let caminho = valor.trim().trim_matches(|c| c == '"' || c == '\'');
    Path::new(caminho).parent()?.file_name()?.to_str().map(str::to_string)
}

pub fn listar(pasta: &Path, instalados: &Path) -> Vec<Tema> {
    let mut temas: Vec<Tema> = std::fs::read_dir(pasta).into_iter().flatten().flatten()
        .filter(|e| e.path().join("theme.txt").is_file())
        .filter_map(|e| {
            let id = e.file_name().to_str()?.to_string();
            if !id_valido(&id) { return None; }
            let meta: Meta = std::fs::read(e.path().join("tema.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            Some(Tema {
                nome: meta.nome.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| id.clone()),
                descricao: meta.descricao.unwrap_or_default(),
                instalado: instalados.join(&id).join("theme.txt").is_file(),
                tem_preview: e.path().join("preview.png").is_file(),
                id,
            })
        }).collect();
    temas.sort_by_key(|t| t.nome.to_lowercase());
    temas
}

/// O repositório git dos temas: a pasta precisa ser a raiz dele (não um trecho de outro repositório).
/// A sincronização com o GitHub é a mesma dos dotfiles (`hand_dotfiles::sincronizar`).
pub fn repo(pasta: &Path) -> Result<PathBuf, String> {
    let erro = || format!("{} não é um repositório git. Clone: git clone git@github.com:feittosaa/grub-themes.git ~/grub-themes", pasta.display());
    let topo = super::hand_dotfiles::topo(pasta).ok_or_else(erro)?;
    match (std::fs::canonicalize(&topo), std::fs::canonicalize(pasta)) { (Ok(a), Ok(b)) if a == b => Ok(topo), _ => Err(erro()) }
}

pub fn estado() -> Result<Estado, String> {
    let pasta = pasta();
    if !pasta.is_dir() {
        return Err(format!("Não achei a pasta dos temas ({}). Clone o repositório: git clone git@github.com:feittosaa/grub-themes.git ~/grub-themes", pasta.display()));
    }
    let ativo = std::fs::read_to_string(CONFIG).ok().and_then(|c| tema_ativo(&c));
    Ok(Estado { temas: listar(&pasta, Path::new(INSTALADOS)), pasta: pasta.to_string_lossy().into_owned(), ativo })
}

/// A captura do tema como `data:` (a janela não lê arquivos do disco direto).
pub fn preview(pasta: &Path, id: &str) -> Result<String, String> {
    if !id_valido(id) { return Err("Tema inválido".into()); }
    let bytes = std::fs::read(pasta.join(id).join("preview.png")).map_err(|_| "Esse tema não tem captura")?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Roda como administrador. O id (validado) e a origem entram como argumentos, nunca no texto do script.
const SCRIPT: &str = r#"set -eu
id="$1"; src="$2"
dest="/usr/share/grub/themes/$id"
rm -rf "$dest"
mkdir -p "$dest"
cp -r "$src"/. "$dest"/
rm -f "$dest/preview.png" "$dest/tema.json"
chmod -R a+rX "$dest"
[ -e /etc/default/grub.bak-antes-ayla ] || cp /etc/default/grub /etc/default/grub.bak-antes-ayla
line="GRUB_THEME=\"$dest/theme.txt\""
if grep -q '^GRUB_THEME=' /etc/default/grub; then
  sed -i "s|^GRUB_THEME=.*|$line|" /etc/default/grub
else
  printf '\n%s\n' "$line" >> /etc/default/grub
fi
if [ -f /boot/grub2/grub.cfg ]; then out=/boot/grub2/grub.cfg; else out=/boot/efi/EFI/fedora/grub.cfg; fi
grub2-mkconfig -o "$out" 2>&1
"#;

/// Erro de senha, de permissão ou da própria execução, a partir do que o `sudo` escreveu.
pub fn classificar_erro(saida: &str) -> String {
    let t = saida.to_lowercase();
    if t.contains("incorrect password") || t.contains("sorry, try again") || t.contains("no password was provided") { "Senha incorreta.".into() }
    else if t.contains("not in the sudoers") || t.contains("may not run sudo") { "Este usuário não pode usar o sudo.".into() }
    else { let fim = fim_da_saida(saida, 8); if fim.is_empty() { "A aplicação do tema falhou.".into() } else { format!("A aplicação do tema falhou:\n{fim}") } }
}

fn fim_da_saida(saida: &str, linhas: usize) -> String {
    let todas: Vec<&str> = saida.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    todas[todas.len().saturating_sub(linhas)..].join("\n")
}

pub fn aplicar(pasta: &Path, id: &str, senha: Zeroizing<String>) -> Result<Resultado, String> { aplicar_com("sudo", pasta, id, senha) }

/// `programa` é o `sudo` (nos testes, um substituto que só confere o que recebeu).
fn aplicar_com(programa: &str, pasta: &Path, id: &str, senha: Zeroizing<String>) -> Result<Resultado, String> {
    if !id_valido(id) { return Err("Tema inválido".into()); }
    let origem = pasta.join(id);
    if !origem.join("theme.txt").is_file() { return Err("Esse tema não tem theme.txt".into()); }
    if senha.is_empty() { return Err("Digite a senha.".into()); }
    let mut filho = Command::new(programa)
        .args(["-S", "-p", "", "-k", "sh", "-c", SCRIPT, "sh", id]).arg(&origem)
        .env("LC_ALL", "C").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|_| "Não consegui chamar o sudo".to_string())?;
    if let Some(mut entrada) = filho.stdin.take() {
        // Se o sudo já saiu, a escrita falha; o motivo aparece na saída.
        let _ = entrada.write_all(senha.as_bytes()).and_then(|_| entrada.write_all(b"\n"));
    }
    let out = filho.wait_with_output().map_err(|_| "O sudo parou de responder".to_string())?;
    let texto = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(Resultado { ativo: id.to_string(), saida: fim_da_saida(&texto, 6) }) } else { Err(classificar_erro(&texto)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tema(dir: &Path, id: &str, meta: Option<&str>) {
        std::fs::create_dir_all(dir.join(id)).unwrap();
        std::fs::write(dir.join(id).join("theme.txt"), "x").unwrap();
        if let Some(m) = meta { std::fs::write(dir.join(id).join("tema.json"), m).unwrap(); }
    }

    #[test]
    fn ids_so_aceitam_nome_de_pasta_simples() {
        for ok in ["ayla-tokyo", "fedora-escuro", "a1"] { assert!(id_valido(ok), "{ok}"); }
        for ruim in ["", "-x", "../etc", "a b", "A", "a;rm", "a/b", "a|b", "a&b", &"a".repeat(49)] { assert!(!id_valido(ruim), "{ruim}"); }
    }

    #[test]
    fn acha_o_tema_ativo_no_config() {
        assert_eq!(tema_ativo("GRUB_TIMEOUT=5\nGRUB_THEME=\"/usr/share/grub/themes/ayla-tokyo/theme.txt\"\n").as_deref(), Some("ayla-tokyo"));
        assert_eq!(tema_ativo("  GRUB_THEME='/usr/share/grub/themes/x/theme.txt'").as_deref(), Some("x"));
        assert_eq!(tema_ativo("#GRUB_THEME=\"/a/b/theme.txt\"\nGRUB_GFXMODE=auto\n"), None);
        assert_eq!(tema_ativo(""), None);
    }

    #[test]
    fn lista_ordenada_com_nome_da_meta_e_instalado() {
        let base = std::env::temp_dir().join(format!("ayla-grub-{}", std::process::id()));
        let (temas, inst) = (base.join("temas"), base.join("inst"));
        let _ = std::fs::remove_dir_all(&base);
        tema(&temas, "zeta", Some(r#"{"nome":"Beta","descricao":"d"}"#));
        tema(&temas, "alfa", None);
        tema(&temas, "Maiuscula", None);
        std::fs::create_dir_all(temas.join("sem-theme")).unwrap();
        tema(&inst, "zeta", None);
        std::fs::write(temas.join("zeta").join("preview.png"), "p").unwrap();
        let lista = listar(&temas, &inst);
        assert_eq!(lista.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["alfa", "zeta"]);
        assert_eq!((lista[1].nome.as_str(), lista[1].descricao.as_str(), lista[1].instalado, lista[1].tem_preview), ("Beta", "d", true, true));
        assert_eq!((lista[0].nome.as_str(), lista[0].instalado, lista[0].tem_preview), ("alfa", false, false));
        assert!(preview(&temas, "zeta").unwrap().starts_with("data:image/png;base64,"));
        assert!(preview(&temas, "../zeta").is_err() && preview(&temas, "alfa").is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn o_repositorio_dos_temas_precisa_ser_a_raiz_do_git() {
        let base = std::env::temp_dir().join(format!("ayla-grub-r-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        assert!(repo(&base).unwrap_err().contains("não é um repositório git"));
        assert!(Command::new("git").arg("-C").arg(&base).args(["init", "-q"]).status().unwrap().success());
        assert!(repo(&base).is_ok());
        assert!(repo(&base.join("sub")).is_err(), "um trecho de outro repositório não vale");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn classifica_erros_do_sudo() {
        assert_eq!(classificar_erro("Sorry, try again.\nsudo: 1 incorrect password attempt"), "Senha incorreta.");
        assert_eq!(classificar_erro("sudo: no password was provided"), "Senha incorreta.");
        assert_eq!(classificar_erro("feit is not in the sudoers file."), "Este usuário não pode usar o sudo.");
        assert!(classificar_erro("cp: erro\ngrub2-mkconfig: falhou").contains("grub2-mkconfig: falhou"));
        assert_eq!(classificar_erro(""), "A aplicação do tema falhou.");
    }

    #[test]
    fn manda_a_senha_so_pela_entrada_e_os_argumentos_certos() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("ayla-grub-f-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        tema(&base, "ok", None);
        let falso = base.join("sudo-falso");
        // Lê a senha da entrada; só aceita "certa". Confere os argumentos e não imprime a senha.
        std::fs::write(&falso, "#!/bin/sh\nread senha\nif [ \"$senha\" != certa ]; then echo 'Sorry, try again.' >&2; exit 1; fi\n[ \"$1 $2 $3\" = '-S -p ' ] || { echo \"args: $*\" >&2; exit 2; }\n[ \"$4\" = -k ] && [ \"$5\" = sh ] && [ \"$6\" = -c ] && [ \"$8\" = sh ] && [ \"$9\" = ok ] || { echo \"args: $*\" >&2; exit 3; }\necho \"origem=${10}\"\n").unwrap();
        std::fs::set_permissions(&falso, std::fs::Permissions::from_mode(0o755)).unwrap();
        let programa = falso.to_str().unwrap();
        assert_eq!(aplicar_com(programa, &base, "ok", Zeroizing::new("errada".into())).unwrap_err(), "Senha incorreta.");
        let r = aplicar_com(programa, &base, "ok", Zeroizing::new("certa".into())).unwrap();
        assert_eq!(r, Resultado { ativo: "ok".into(), saida: format!("origem={}", base.join("ok").display()) });
        assert!(!r.saida.contains("certa"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn recusa_antes_de_chamar_o_sudo() {
        let p = std::env::temp_dir();
        assert_eq!(aplicar(&p, "../x", Zeroizing::new("s".into())).unwrap_err(), "Tema inválido");
        assert!(aplicar(&p, "nao-existe-ayla", Zeroizing::new("s".into())).unwrap_err().contains("theme.txt"));
        let base = std::env::temp_dir().join(format!("ayla-grub-s-{}", std::process::id()));
        tema(&base, "ok", None);
        assert_eq!(aplicar(&base, "ok", Zeroizing::new(String::new())).unwrap_err(), "Digite a senha.");
        let _ = std::fs::remove_dir_all(&base);
    }
}
