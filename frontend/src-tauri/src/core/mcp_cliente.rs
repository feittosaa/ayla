//! A Ayla como cliente MCP (decisão do usuário, 12/12/2026, opção C: "a Ayla é o centro de tudo,
//! ela que deve usar"). A pessoa adiciona servidores locais (um comando) ou remotos (https); as
//! ferramentas deles entram no registro único (`ferramentas`) com o nome `mcp__<servidor>__<nome>`.
//! Ferramentas marcadas como só leitura rodam direto; as outras viram cartão para aprovar. O que vai
//! ao servidor e o que volta dele para a nuvem passam pela mesma conferência das ferramentas.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const ARQUIVO: &str = "mcp-servidores.json";
pub const PREFIXO: &str = "mcp__";
const PRAZO: Duration = Duration::from_secs(60);
/// Tamanho máximo do texto de um resultado (o resto é cortado).
const MAX_TEXTO: usize = 8000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FerramentaMcp { pub nome: String, pub descricao: String, pub esquema: Value, pub leitura: bool }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Servidor {
    pub id: String,
    pub nome: String,
    /// "local" (comando) ou "remoto" (https).
    pub tipo: String,
    pub comando: String,
    pub argumentos: Vec<String>,
    pub url: String,
    pub ativo: bool,
    /// Ferramentas lidas na última atualização.
    pub ferramentas: Vec<FerramentaMcp>,
    pub erro: String,
}

pub fn servidores(raiz: &Path) -> Vec<Servidor> {
    std::fs::read(raiz.join(ARQUIVO)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn gravar(raiz: &Path, lista: &[Servidor]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(lista).map_err(|_| "Lista inválida")?;
    super::atomic_file::write(&raiz.join(ARQUIVO), &bytes).map_err(|_| "Não foi possível guardar os servidores".into())
}

/// Conta do cofre com o token de um servidor remoto.
pub fn conta_do_token(id: &str) -> String { format!("mcp:{id}") }

/// Identificador a partir do nome: minúsculas, letras e números, sem repetir os existentes.
pub fn novo_id(nome: &str, existentes: &[Servidor]) -> String {
    let base: String = nome.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>()
        .split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_").chars().take(30).collect();
    let base = if base.is_empty() { "servidor".to_string() } else { base };
    let mut id = base.clone();
    let mut n = 2;
    while existentes.iter().any(|s| s.id == id) { id = format!("{base}_{n}"); n += 1; }
    id
}

/// Confere um servidor antes de guardar: comando sem caminho vazio, endereço https (ou localhost).
pub fn validar(s: &Servidor) -> Result<(), String> {
    if s.nome.trim().is_empty() { return Err("Dê um nome ao servidor".into()); }
    match s.tipo.as_str() {
        "local" => if s.comando.trim().is_empty() { return Err("Informe o comando do servidor".into()) },
        "remoto" => {
            let u = reqwest::Url::parse(s.url.trim()).map_err(|_| "Endereço inválido")?;
            let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1"));
            if u.scheme() != "https" && !(u.scheme() == "http" && local) { return Err("Use um endereço https".into()); }
        }
        _ => return Err("Tipo inválido".into()),
    }
    Ok(())
}

pub fn nome_completo(servidor: &str, ferramenta: &str) -> String { format!("{PREFIXO}{servidor}__{ferramenta}") }

/// (servidor, ferramenta) de um nome `mcp__<servidor>__<ferramenta>`.
pub fn separar(nome: &str) -> Option<(&str, &str)> {
    nome.strip_prefix(PREFIXO)?.split_once("__")
}

/// Ferramentas de `tools/list`: só leitura quando o servidor anota `readOnlyHint`.
pub fn ler_ferramentas(resultado: &Value) -> Vec<FerramentaMcp> {
    resultado["tools"].as_array().into_iter().flatten().filter_map(|t| {
        let nome = t["name"].as_str()?.to_string();
        if nome.is_empty() || nome.len() > 64 || !nome.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)) { return None; }
        Some(FerramentaMcp {
            descricao: t["description"].as_str().unwrap_or("").chars().take(400).collect(),
            esquema: if t["inputSchema"].is_object() { t["inputSchema"].clone() } else { json!({"type":"object"}) },
            leitura: t.pointer("/annotations/readOnlyHint").and_then(Value::as_bool).unwrap_or(false),
            nome,
        })
    }).collect()
}

/// Texto de `tools/call`: os blocos de texto juntos (imagens e outros tipos são citados).
pub fn ler_resultado(resultado: &Value) -> Result<String, String> {
    let partes: Vec<String> = resultado["content"].as_array().into_iter().flatten().map(|c| match c["type"].as_str() {
        Some("text") => c["text"].as_str().unwrap_or("").to_string(),
        Some(outro) => format!("[{outro}]"),
        None => String::new(),
    }).filter(|t| !t.is_empty()).collect();
    let texto: String = partes.join("\n").chars().take(MAX_TEXTO).collect();
    if resultado["isError"].as_bool().unwrap_or(false) { return Err(if texto.is_empty() { "o servidor recusou".into() } else { texto }); }
    Ok(texto)
}

/// Mensagem JSON de uma resposta HTTP: JSON direto ou eventos (`data:` com o id esperado).
pub fn ler_http(tipo: &str, corpo: &str, id: i64) -> Option<Value> {
    if tipo.contains("text/event-stream") {
        corpo.lines().filter_map(|l| l.strip_prefix("data:")).filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v["id"].as_i64() == Some(id))
    } else {
        serde_json::from_str(corpo).ok()
    }
}

fn resultado_de(v: Value) -> Result<Value, String> {
    if let Some(e) = v.get("error") { return Err(e["message"].as_str().unwrap_or("erro do servidor").chars().take(300).collect()); }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

/// Uma conversa com um servidor: inicia, faz pedidos e termina (processo encerrado ao sair).
// A sessão local guarda o processo e os canais; uma por chamada, o tamanho não pesa.
#[allow(clippy::large_enum_variant)]
pub enum Sessao {
    Local { _filho: tokio::process::Child, entrada: tokio::process::ChildStdin, saida: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>, proximo: i64 },
    Remoto { cliente: reqwest::Client, url: String, token: Option<String>, sessao: Option<String>, proximo: i64 },
}

impl Sessao {
    pub async fn abrir(s: &Servidor, token: Option<String>) -> Result<Self, String> {
        let mut sessao = match s.tipo.as_str() {
            "local" => {
                let mut filho = tokio::process::Command::new(&s.comando).args(&s.argumentos)
                    .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null())
                    .kill_on_drop(true).spawn().map_err(|_| format!("O comando \"{}\" não abriu", s.comando))?;
                let entrada = filho.stdin.take().ok_or("Sem entrada")?;
                let saida = BufReader::new(filho.stdout.take().ok_or("Sem saída")?).lines();
                Sessao::Local { _filho: filho, entrada, saida, proximo: 1 }
            }
            _ => {
                let cliente = reqwest::Client::builder().timeout(PRAZO).redirect(reqwest::redirect::Policy::none()).build().map_err(|_| "Falha no cliente")?;
                Sessao::Remoto { cliente, url: s.url.clone(), token, sessao: None, proximo: 1 }
            }
        };
        sessao.pedir("initialize", json!({"protocolVersion": super::mcp::PROTOCOLO, "capabilities": {},
            "clientInfo": {"name": "ayla", "title": "Ayla", "version": env!("CARGO_PKG_VERSION")}})).await?;
        sessao.notificar("notifications/initialized").await?;
        Ok(sessao)
    }

    async fn notificar(&mut self, metodo: &str) -> Result<(), String> {
        let msg = json!({"jsonrpc":"2.0","method":metodo});
        match self {
            Sessao::Local { entrada, .. } => entrada.write_all(format!("{msg}\n").as_bytes()).await.map_err(|_| "O servidor fechou".into()),
            Sessao::Remoto { cliente, url, token, sessao, .. } => {
                let mut p = cliente.post(url.as_str()).header("Accept", "application/json, text/event-stream").json(&msg);
                if let Some(t) = token { p = p.bearer_auth(t); }
                if let Some(s) = sessao { p = p.header("Mcp-Session-Id", s.as_str()); }
                p.send().await.map(|_| ()).map_err(|_| "O servidor não respondeu".into())
            }
        }
    }

    pub async fn pedir(&mut self, metodo: &str, params: Value) -> Result<Value, String> {
        match self {
            Sessao::Local { entrada, saida, proximo, .. } => {
                let id = *proximo; *proximo += 1;
                entrada.write_all(format!("{}\n", json!({"jsonrpc":"2.0","id":id,"method":metodo,"params":params})).as_bytes()).await.map_err(|_| "O servidor fechou")?;
                let ler = async {
                    while let Ok(Some(linha)) = saida.next_line().await {
                        if let Ok(v) = serde_json::from_str::<Value>(&linha) { if v["id"].as_i64() == Some(id) { return resultado_de(v); } }
                    }
                    Err("O servidor fechou".to_string())
                };
                tokio::time::timeout(PRAZO, ler).await.map_err(|_| "O servidor demorou demais".to_string())?
            }
            Sessao::Remoto { cliente, url, token, sessao, proximo } => {
                let id = *proximo; *proximo += 1;
                let mut p = cliente.post(url.as_str()).header("Accept", "application/json, text/event-stream")
                    .json(&json!({"jsonrpc":"2.0","id":id,"method":metodo,"params":params}));
                if let Some(t) = token { p = p.bearer_auth(t); }
                if let Some(s) = sessao.as_deref() { p = p.header("Mcp-Session-Id", s).header("MCP-Protocol-Version", super::mcp::PROTOCOLO); }
                let r = p.send().await.map_err(|e| if e.is_timeout() { "O servidor demorou demais".to_string() } else { "O servidor não respondeu".to_string() })?;
                if r.status().as_u16() == 401 { return Err("O servidor pediu autorização (token)".into()); }
                if !r.status().is_success() { return Err(format!("O servidor respondeu {}", r.status().as_u16())); }
                if let Some(s) = r.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) { *sessao = Some(s.to_string()); }
                let tipo = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                let corpo = super::http_body::complete(r, 4 << 20, "Resposta grande demais", "Resposta inválida").await?;
                let texto = String::from_utf8_lossy(&corpo);
                resultado_de(ler_http(&tipo, &texto, id).ok_or("Resposta inválida do servidor")?)
            }
        }
    }
}

/// Lê as ferramentas de um servidor.
pub async fn listar(s: &Servidor, token: Option<String>) -> Result<Vec<FerramentaMcp>, String> {
    let mut sessao = Sessao::abrir(s, token).await?;
    Ok(ler_ferramentas(&sessao.pedir("tools/list", json!({})).await?))
}

/// Chama uma ferramenta e devolve o texto do resultado.
pub async fn chamar(s: &Servidor, token: Option<String>, ferramenta: &str, argumentos: Value) -> Result<String, String> {
    let mut sessao = Sessao::abrir(s, token).await?;
    ler_resultado(&sessao.pedir("tools/call", json!({"name": ferramenta, "arguments": argumentos})).await?)
}

/// Linhas do esquema para planejar (nomes, descrições e parâmetros; nenhum dado).
pub fn esquema(lista: &[Servidor]) -> String {
    lista.iter().filter(|s| s.ativo).flat_map(|s| s.ferramentas.iter().map(move |f| format!("- {}: [{}] {}{} Parâmetros: {}",
        nome_completo(&s.id, &f.nome), s.nome, f.descricao, if f.leitura { "" } else { " (muda algo: a pessoa aprova antes)" }, f.esquema)))
        .collect::<Vec<_>>().join("\n")
}

/// Achar a ferramenta pelo nome completo, entre os servidores ativos.
pub fn achar<'a>(lista: &'a [Servidor], nome: &str) -> Option<(&'a Servidor, &'a FerramentaMcp)> {
    let (sid, fnome) = separar(nome)?;
    let s = lista.iter().find(|s| s.ativo && s.id == sid)?;
    Some((s, s.ferramentas.iter().find(|f| f.nome == fnome)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ferramentas_e_resultados_do_protocolo() {
        let lista = ler_ferramentas(&json!({"tools":[
            {"name":"buscar","description":"Busca","inputSchema":{"type":"object","properties":{"q":{"type":"string"}}},"annotations":{"readOnlyHint":true}},
            {"name":"enviar_email","description":"Envia"},
            {"name":"mal nome!"}]}));
        assert_eq!(lista.len(), 2);
        assert!(lista[0].leitura && !lista[1].leitura);
        assert_eq!(lista[1].esquema, json!({"type":"object"}));
        assert_eq!(ler_resultado(&json!({"content":[{"type":"text","text":"a"},{"type":"image"},{"type":"text","text":"b"}]})).unwrap(), "a\n[image]\nb");
        assert_eq!(ler_resultado(&json!({"content":[{"type":"text","text":"sem permissão"}],"isError":true})).unwrap_err(), "sem permissão");
        assert_eq!(ler_http("text/event-stream", "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{}}\n\n", 3).unwrap()["id"], 3);
        assert_eq!(ler_http("application/json", "{\"id\":1}", 1).unwrap()["id"], 1);
        assert_eq!(separar("mcp__github__buscar_issues"), Some(("github", "buscar_issues")));
        assert_eq!(separar("abas_do_navegador"), None);
    }

    #[test]
    fn cadastro_valida_e_monta_o_esquema() {
        let mut s = Servidor { nome: "GitHub".into(), tipo: "remoto".into(), url: "http://exemplo.com/mcp".into(), ativo: true, ..Default::default() };
        assert!(validar(&s).is_err(), "http fora do próprio computador");
        s.url = "https://exemplo.com/mcp".into();
        assert!(validar(&s).is_ok());
        assert!(validar(&Servidor { nome: "x".into(), tipo: "local".into(), ..Default::default() }).is_err());
        assert_eq!(novo_id("Meu GitHub!", &[]), "meu_github");
        assert_eq!(novo_id("Meu GitHub", &[Servidor { id: "meu_github".into(), ..Default::default() }]), "meu_github_2");
        s.id = "gh".into();
        s.ferramentas = vec![FerramentaMcp { nome: "criar_issue".into(), descricao: "Cria".into(), esquema: json!({"type":"object"}), leitura: false }];
        let e = esquema(&[s.clone()]);
        assert!(e.contains("mcp__gh__criar_issue") && e.contains("a pessoa aprova antes"));
        assert!(achar(&[s.clone()], "mcp__gh__criar_issue").is_some());
        s.ativo = false;
        assert!(esquema(&[s.clone()]).is_empty() && achar(&[s], "mcp__gh__criar_issue").is_none());
    }

    /// Servidor local de verdade (um script em Python que fala MCP pela entrada e saída).
    #[tokio::test]
    async fn conversa_com_servidor_local() {
        let pasta = std::env::temp_dir().join(format!("ayla-mcp-cliente-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let script = pasta.join("srv.py");
        std::fs::write(&script, r#"
import sys, json
for linha in sys.stdin:
    m = json.loads(linha)
    if "id" not in m: continue
    if m["method"] == "initialize": r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "t"}}
    elif m["method"] == "tools/list": r = {"tools": [{"name": "eco", "description": "Repete", "annotations": {"readOnlyHint": True}}]}
    elif m["method"] == "tools/call": r = {"content": [{"type": "text", "text": "eco: " + m["params"]["arguments"]["t"]}]}
    else: r = {}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#).unwrap();
        let s = Servidor { id: "t".into(), nome: "Teste".into(), tipo: "local".into(), comando: "python3".into(), argumentos: vec!["-I".into(), script.to_string_lossy().into()], ativo: true, ..Default::default() };
        let ferramentas = listar(&s, None).await.unwrap();
        assert_eq!(ferramentas.len(), 1);
        assert!(ferramentas[0].leitura);
        assert_eq!(chamar(&s, None, "eco", json!({"t": "oi"})).await.unwrap(), "eco: oi");
        std::fs::remove_dir_all(pasta).unwrap();
    }
}
