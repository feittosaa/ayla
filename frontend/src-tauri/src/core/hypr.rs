//! Comandos do Hyprland nas duas linguagens dele. Até a 0.54 a configuração é `hyprland.conf` e o
//! `hyprctl` aceita `keyword` e `dispatch <ação> <argumento>`. Com a configuração em Lua (única a
//! partir da 0.57), `keyword` não existe, `dispatch` recebe Lua e as opções vão por `eval`.
use std::path::Path;
use std::process::{Command, Stdio};

/// A sessão usa a configuração em Lua? Com `hyprland.lua` na pasta, o Hyprland ignora o `.conf`.
pub fn em_lua(hypr: &Path) -> bool { hypr.join("hyprland.lua").is_file() }

pub fn sessao_em_lua() -> bool { em_lua(&super::hand_atalhos::pasta_hypr()) }

/// Texto entre aspas para Lua.
pub fn texto(valor: &str) -> String {
    let mut out = String::from("\"");
    for c in valor.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\0' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Roda código Lua na sessão. O `hyprctl` responde "ok" ou a mensagem de erro.
pub fn eval(lua: &str) -> bool {
    Command::new("hyprctl").args(["eval", lua]).stdin(Stdio::null()).stderr(Stdio::null()).output()
        .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "ok")
}

/// Uma ação sobre a janela `address:0x…`, na sintaxe da sessão.
#[derive(Clone, Debug, PartialEq)]
pub enum Janela { Focar, Fechar, Workspace(String), Flutuar(bool), Tamanho(i64, i64), Posicao(i64, i64) }

impl Janela {
    /// `dispatch` da sintaxe antiga.
    pub fn antigo(&self, address: &str) -> String {
        match self {
            Janela::Focar => format!("focuswindow address:{address}"),
            Janela::Fechar => format!("closewindow address:{address}"),
            Janela::Workspace(w) => format!("movetoworkspacesilent {w},address:{address}"),
            Janela::Flutuar(sim) => format!("{} address:{address}", if *sim { "setfloating" } else { "settiled" }),
            Janela::Tamanho(w, h) => format!("resizewindowpixel exact {w} {h},address:{address}"),
            Janela::Posicao(x, y) => format!("movewindowpixel exact {x} {y},address:{address}"),
        }
    }

    /// Ação em Lua (`hl.dsp…`).
    pub fn lua(&self, address: &str) -> String {
        let janela = format!("window = {}", texto(&format!("address:{address}")));
        match self {
            Janela::Focar => format!("hl.dsp.focus({{ {janela} }})"),
            Janela::Fechar => format!("hl.dsp.window.close({{ {janela} }})"),
            // Workspace especial vai pelo nome completo, sem o "name:" dos workspaces nomeados.
            Janela::Workspace(w) => format!("hl.dsp.window.move({{ workspace = {}, follow = false, {janela} }})", texto(w.strip_prefix("name:").filter(|n| n.starts_with("special:")).unwrap_or(w))),
            Janela::Flutuar(sim) => format!("hl.dsp.window.float({{ action = \"{}\", {janela} }})", if *sim { "enable" } else { "disable" }),
            Janela::Tamanho(w, h) => format!("hl.dsp.window.resize({{ x = {w}, y = {h}, {janela} }})"),
            Janela::Posicao(x, y) => format!("hl.dsp.window.move({{ x = {x}, y = {y}, {janela} }})"),
        }
    }
}

/// Seletor de regra (`initialclass:^(ayla)$,title:^(x)$`) → tabela `match` do Lua.
fn seletor_lua(seletor: &str) -> String {
    let partes: Vec<String> = seletor.split(',').filter_map(|p| p.split_once(':')).map(|(k, v)| {
        let k = match k { "initialclass" => "initial_class", "initialtitle" => "initial_title", k => k };
        format!("{k} = {}", texto(v))
    }).collect();
    format!("{{ {} }}", partes.join(", "))
}

/// Efeito de regra na sintaxe antiga (`size 480 900`) → campo da regra em Lua.
fn efeito_lua(regra: &str) -> String {
    let (nome, resto) = regra.split_once(' ').unwrap_or((regra, ""));
    let par = || format!("{{ {} }}", resto.split_whitespace().collect::<Vec<_>>().join(", "));
    match nome {
        "float" | "tile" => format!("{nome} = true"),
        "size" | "move" => format!("{nome} = {}", par()),
        "bordersize" => format!("border_size = {resto}"),
        "rounding" => format!("rounding = {resto}"),
        "noshadow" => "no_shadow = true".into(),
        "fullscreenstate" => format!("fullscreen_state = {}", texto(resto)),
        _ => format!("{nome} = {}", texto(resto)),
    }
}

/// Troca as regras `chave` da Ayla pelas novas (nenhuma: só tira as anteriores). As regras valem até
/// o Hyprland recarregar a configuração, como as do `keyword windowrule`.
pub fn regras_lua(chave: &str, seletor: &str, regras: &[&str]) -> String {
    let mut lua = format!("ayla_regras = ayla_regras or {{}} if ayla_regras.{chave} then ayla_regras.{chave}:set_enabled(false) ayla_regras.{chave} = nil end");
    if !regras.is_empty() {
        let efeitos: Vec<String> = regras.iter().map(|r| efeito_lua(r)).collect();
        lua.push_str(&format!(" ayla_regras.{chave} = hl.window_rule({{ match = {}, {} }})", seletor_lua(seletor), efeitos.join(", ")));
    }
    lua
}

/// Muda opções por um tempo (`("cursor:no_warps", "0")`), em Lua: `hl.config({ cursor = { no_warps = false } })`.
/// `booleanas`: opções que em Lua são `true`/`false`.
pub fn opcao_lua(opcao: &str, valor: &str, booleana: bool) -> String {
    let valor = if booleana { (valor != "0" && valor != "false").to_string() } else { valor.to_string() };
    let partes: Vec<&str> = opcao.split(':').collect();
    let dentro = partes.iter().rev().fold(valor, |acc, p| format!("{{ {p} = {acc} }}"));
    format!("hl.config({dentro})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acoes_de_janela_nas_duas_sintaxes() {
        assert_eq!(Janela::Focar.antigo("0xa"), "focuswindow address:0xa");
        assert_eq!(Janela::Focar.lua("0xa"), "hl.dsp.focus({ window = \"address:0xa\" })");
        assert_eq!(Janela::Workspace("name:x".into()).lua("0xa"), "hl.dsp.window.move({ workspace = \"name:x\", follow = false, window = \"address:0xa\" })");
        assert_eq!(Janela::Posicao(-5, 7).antigo("0xa"), "movewindowpixel exact -5 7,address:0xa");
        assert_eq!(Janela::Flutuar(false).lua("0xa"), "hl.dsp.window.float({ action = \"disable\", window = \"address:0xa\" })");
    }

    #[test]
    fn regras_de_janela_em_lua() {
        assert_eq!(regras_lua("painel", "title:^(Ayla)$", &[]), "ayla_regras = ayla_regras or {} if ayla_regras.painel then ayla_regras.painel:set_enabled(false) ayla_regras.painel = nil end");
        let lua = regras_lua("normal", r"initialclass:^(ayla|dev\.feit\.ayla)$,initialtitle:^(Ayla)$", &["tile", "fullscreenstate 0 0"]);
        assert!(lua.ends_with(r#"ayla_regras.normal = hl.window_rule({ match = { initial_class = "^(ayla|dev\\.feit\\.ayla)$", initial_title = "^(Ayla)$" }, tile = true, fullscreen_state = "0 0" })"#), "{lua}");
        let lua = regras_lua("painel", "title:^(x)$", &["float", "monitor 3", "size 480 900", "move 5 45", "bordersize 0", "noshadow on", "rounding 17", "animation slide left"]);
        assert!(lua.ends_with(r#"float = true, monitor = "3", size = { 480, 900 }, move = { 5, 45 }, border_size = 0, no_shadow = true, rounding = 17, animation = "slide left" })"#), "{lua}");
    }

    #[test]
    fn texto_e_opcoes_em_lua() {
        assert_eq!(texto("a\"b\\c\nd"), r#""a\"b\\c\nd""#);
        assert_eq!(opcao_lua("cursor:no_warps", "1", true), "hl.config({ cursor = { no_warps = true } })");
        assert_eq!(opcao_lua("misc:focus_on_activate", "0", true), "hl.config({ misc = { focus_on_activate = false } })");
        assert_eq!(opcao_lua("general:col:x", "3", false), "hl.config({ general = { col = { x = 3 } } })");
    }

    #[test]
    fn lua_so_com_hyprland_lua_na_pasta() {
        let dir = std::env::temp_dir().join(format!("ayla-hypr-lua-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hyprland.conf"), "").unwrap();
        assert!(!em_lua(&dir));
        std::fs::write(dir.join("hyprland.lua"), "").unwrap();
        assert!(em_lua(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
