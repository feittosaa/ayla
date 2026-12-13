//! Servidor MCP da Ayla (decisão do usuário, 12/12/2026, opção A): outros programas (Claude Code,
//! Claude Desktop, qualquer cliente MCP) podem buscar trechos das notas da Athena, conferidos neste
//! computador, e as memórias públicas. Só leitura; órgãos (Moneta, Iris, fichas) e memórias
//! sensíveis ou duvidosas ficam de fora. Cada programa é autorizado pela pessoa na primeira vez.
//!
//! `ayla --mcp` é só uma ponte: liga a entrada e a saída padrão do cliente ao socket privado da
//! Ayla aberta (`run/mcp.sock`, só do usuário), abrindo-a em segundo plano se estiver fechada.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

pub const PROTOCOLO: &str = "2025-06-18";
pub const SOCKET: &str = "run/mcp.sock";
const CLIENTES: &str = "mcp-clientes.json";

/// Estado de um programa: pendente (pediu e espera a pessoa), permitido ou recusado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Estado { Pendente, Permitido, Recusado }

pub fn clientes(raiz: &Path) -> BTreeMap<String, Estado> {
    std::fs::read(raiz.join(CLIENTES)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn gravar_clientes(raiz: &Path, lista: &BTreeMap<String, Estado>) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(lista).map_err(|_| "Lista inválida")?;
    super::atomic_file::write(&raiz.join(CLIENTES), &bytes).map_err(|_| "Não foi possível guardar os programas conectados".into())
}

/// Nome do programa como ele se apresenta (só letras, números e alguns sinais; até 60).
pub fn nome_do_cliente(params: &Value) -> String {
    let bruto = params.pointer("/clientInfo/name").and_then(Value::as_str).unwrap_or("programa sem nome");
    let limpo: String = bruto.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).take(60).collect();
    if limpo.trim().is_empty() { "programa sem nome".into() } else { limpo.trim().to_string() }
}

pub fn ferramentas() -> Value {
    json!({"tools": [
        {"name": "buscar_notas", "title": "Buscar nas notas da Athena",
         "description": "Busca nas notas pessoais da Athena (Ayla) e devolve trechos relevantes. Cada trecho é conferido no computador da pessoa; o que parecer pessoal ou sensível fica retido. Só leitura.",
         "inputSchema": {"type": "object", "properties": {"consulta": {"type": "string", "description": "O que procurar, em linguagem natural."}}, "required": ["consulta"]},
         "annotations": {"readOnlyHint": true}},
        {"name": "buscar_memorias", "title": "Memórias públicas da Ayla",
         "description": "Lista o que a Ayla lembra da pessoa e foi marcado como público (preferências, projetos). Com consulta, só as relacionadas. Só leitura.",
         "inputSchema": {"type": "object", "properties": {"consulta": {"type": "string", "description": "Assunto (opcional)."}}},
         "annotations": {"readOnlyHint": true}}
    ]})
}

pub fn inicio() -> Value {
    json!({"protocolVersion": PROTOCOLO, "capabilities": {"tools": {}},
        "serverInfo": {"name": "ayla", "title": "Ayla", "version": env!("CARGO_PKG_VERSION")},
        "instructions": "Ferramentas só de leitura das notas (trechos conferidos) e das memórias públicas da Ayla. Dados financeiros, fotos e arquivos não são expostos."})
}

pub fn resposta(id: &Value, resultado: Value) -> String { json!({"jsonrpc": "2.0", "id": id, "result": resultado}).to_string() }
pub fn erro(id: &Value, codigo: i64, mensagem: &str) -> String { json!({"jsonrpc": "2.0", "id": id, "error": {"code": codigo, "message": mensagem}}).to_string() }
/// Resultado de ferramenta em texto (com `isError` para recusas que o modelo do cliente deve ler).
pub fn texto(conteudo: &str, falha: bool) -> Value { json!({"content": [{"type": "text", "text": conteudo}], "isError": falha}) }

/// Um pedido JSON-RPC lido de uma linha: (id, método, parâmetros). Notificação não tem id.
pub fn ler(linha: &str) -> Result<(Option<Value>, String, Value), String> {
    let v: Value = serde_json::from_str(linha).map_err(|_| "JSON inválido")?;
    let metodo = v["method"].as_str().ok_or("Sem método")?.to_string();
    Ok((v.get("id").cloned().filter(|i| !i.is_null()), metodo, v.get("params").cloned().unwrap_or(Value::Null)))
}

/// Texto devolvido por `buscar_notas`: trechos que passaram e, à parte, quantos ficaram retidos.
pub fn texto_das_notas(trechos: &[(String, String)], retidas: usize) -> String {
    if trechos.is_empty() && retidas == 0 { return "Nada encontrado nas notas para essa consulta.".into(); }
    let mut out: Vec<String> = trechos.iter().map(|(titulo, trecho)| format!("## {titulo}\n{trecho}")).collect();
    if retidas > 0 { out.push(format!("({retidas} {} com conteúdo pessoal {} no computador da pessoa.)", if retidas == 1 { "nota" } else { "notas" }, if retidas == 1 { "ficou" } else { "ficaram" })); }
    out.join("\n\n")
}

/// Ponte `ayla --mcp`: entrada padrão → socket da Ayla → saída padrão. Abre a Ayla em segundo plano
/// se o socket não responder. Devolve o código de saída.
pub fn ponte(raiz: &Path) -> i32 {
    use std::{io::{Read, Write}, os::unix::net::UnixStream};
    let caminho: PathBuf = raiz.join(SOCKET);
    let mut conexao = UnixStream::connect(&caminho);
    if conexao.is_err() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--background")
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        }
        for _ in 0..60 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            conexao = UnixStream::connect(&caminho);
            if conexao.is_ok() { break; }
        }
    }
    let Ok(conexao) = conexao else { eprintln!("Ayla: não foi possível abrir a Ayla para o MCP."); return 1 };
    let Ok(mut ida) = conexao.try_clone() else { return 1 };
    let entrada = std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        let mut stdin = std::io::stdin();
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 || ida.write_all(&buf[..n]).is_err() { break; }
        }
        let _ = ida.shutdown(std::net::Shutdown::Write);
    });
    let mut volta = conexao;
    let mut buf = [0u8; 16 * 1024];
    let mut stdout = std::io::stdout();
    while let Ok(n) = volta.read(&mut buf) {
        if n == 0 || stdout.write_all(&buf[..n]).is_err() || stdout.flush().is_err() { break; }
    }
    let _ = entrada.join();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocolo_basico() {
        let (id, m, p) = ler(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"claude-code","version":"2"}}}"#).unwrap();
        assert_eq!((id, m.as_str()), (Some(json!(1)), "initialize"));
        assert_eq!(nome_do_cliente(&p), "claude-code");
        assert_eq!(nome_do_cliente(&json!({"clientInfo":{"name":"<script>"}})), "script");
        assert_eq!(nome_do_cliente(&json!({})), "programa sem nome");
        let (id, m, _) = ler(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
        assert!(id.is_none() && m == "notifications/initialized");
        assert!(ler("x").is_err());
        let lista = ferramentas();
        let nomes: Vec<&str> = lista["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(nomes, vec!["buscar_notas", "buscar_memorias"]);
        assert!(ferramentas()["tools"].as_array().unwrap().iter().all(|t| t["annotations"]["readOnlyHint"] == true));
        assert_eq!(inicio()["protocolVersion"], PROTOCOLO);
        assert_eq!(serde_json::from_str::<Value>(&erro(&json!(3), -32601, "x")).unwrap()["error"]["code"], -32601);
    }

    #[test]
    fn texto_das_notas_avisa_retidas_e_clientes_voltam_iguais() {
        assert_eq!(texto_das_notas(&[], 0), "Nada encontrado nas notas para essa consulta.");
        let t = texto_das_notas(&[("Gancho 10.2".into(), "O Barth chega à vila.".into())], 2);
        assert!(t.starts_with("## Gancho 10.2\nO Barth chega à vila.") && t.contains("2 notas com conteúdo pessoal ficaram"));
        let pasta = std::env::temp_dir().join(format!("ayla-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        assert!(clientes(&pasta).is_empty());
        let lista = BTreeMap::from([("claude-code".to_string(), Estado::Permitido), ("outro".to_string(), Estado::Pendente)]);
        gravar_clientes(&pasta, &lista).unwrap();
        assert_eq!(clientes(&pasta), lista);
        std::fs::remove_dir_all(&pasta).unwrap();
    }
}
