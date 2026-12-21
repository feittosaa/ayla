//! Comandos do Odin: pesquisa profunda e busca reversa de imagens, com histórico próprio
//! (`odin/odin.db` nos dados da Ayla). A rede e a leitura das páginas ficam em `core::odin`; aqui
//! ficam o plano das consultas, as rodadas, o relatório e as medições.
//!
//! Privacidade (decisões do usuário, 06/12/2026): as consultas vão aos buscadores, porque pesquisar
//! é o pedido; a nuvem recebe o pedido anonimizado neste computador e os trechos públicos das
//! páginas; assunto sensível fica com o modelo local. A busca reversa só envia a imagem depois do
//! cartão de confirmação.
use super::*;
use crate::core::odin::{self as o, Achado, Fonte, Leitura, Motor, Nivel, Pagina};
use crate::core::odin_reversa::{self as rev, Site};
use futures_util::StreamExt;
use std::collections::{HashMap as Mapa, HashSet};
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};

// ---------------------------------------------------------------------------------------------
// Histórico

pub(super) fn banco(state: &Core) -> Result<rusqlite::Connection, String> {
    let dir = state.root.join("odin");
    fs::create_dir_all(&dir).map_err(|_| "Não foi possível abrir os dados do Odin")?;
    let db = rusqlite::Connection::open(dir.join("odin.db")).map_err(|_| "Não foi possível abrir o histórico do Odin")?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=3000;
        CREATE TABLE IF NOT EXISTS itens(id TEXT PRIMARY KEY, tipo TEXT NOT NULL, titulo TEXT NOT NULL, criada INTEGER NOT NULL, estado TEXT NOT NULL, dados TEXT NOT NULL);")
        .map_err(|_| "Não foi possível preparar o histórico do Odin")?;
    let versao: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0);
    if versao < 1 { nomear_musicas_antigas(&db, &dir); }
    Ok(db)
}

/// Versão 1 (09/12/2026): buscas de música que acertaram passam a ter o nome da música. Antes de
/// mexer, uma cópia do histórico fica em `odin/odin-antes-v1.db`. Só o título muda.
fn nomear_musicas_antigas(db: &rusqlite::Connection, dir: &std::path::Path) {
    let copia = dir.join("odin-antes-v1.db");
    if !copia.exists() && db.execute("VACUUM INTO ?1", [copia.to_string_lossy()]).is_err() { return; }
    let Ok(mut q) = db.prepare("SELECT id,titulo,dados FROM itens WHERE tipo='musica'") else { return };
    let linhas: Vec<(String, String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map(|l| l.filter_map(Result::ok).collect()).unwrap_or_default();
    drop(q);
    for (id, titulo, dados) in linhas {
        let Ok(mut item) = serde_json::from_str::<Value>(&dados) else { continue };
        let Some(nome) = super::musica::nome_guardado(&item) else { continue };
        if nome == titulo { continue; }
        item["titulo"] = json!(nome);
        let _ = db.execute("UPDATE itens SET titulo=?1, dados=?2 WHERE id=?3", rusqlite::params![nome, item.to_string(), id]);
    }
    let _ = db.execute_batch("PRAGMA user_version=1");
}

pub(super) fn guardar(state: &Core, item: &Value) -> Result<(), String> {
    banco(state)?.execute("INSERT OR REPLACE INTO itens(id,tipo,titulo,criada,estado,dados) VALUES(?1,?2,?3,?4,?5,?6)", rusqlite::params![
        item["id"].as_str().unwrap_or_default(), item["tipo"].as_str().unwrap_or_default(), item["titulo"].as_str().unwrap_or_default(),
        item["criada"].as_i64().unwrap_or_default(), item["estado"].as_str().unwrap_or_default(), item.to_string()]).map_err(|_| "Não foi possível guardar no histórico")?;
    Ok(())
}

pub(super) fn novo_id(prefixo: &str) -> String {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    format!("{prefixo}-{}-{}", store::now(), b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}

pub(super) fn titulo_de(texto: &str) -> String {
    let t = texto.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 90 { format!("{}…", t.chars().take(90).collect::<String>()) } else { t }
}

/// Pesquisas e buscas reversas, da mais nova para a mais antiga.
#[tauri::command]
pub fn odin_lista(state: tauri::State<'_, Core>) -> Result<Vec<Value>, String> {
    let db = banco(&state)?;
    // `pergunta`: o que foi digitado, para a busca no histórico achar a música renomeada pelo trecho.
    let mut q = db.prepare("SELECT id,tipo,titulo,criada,estado,json_extract(dados,'$.pergunta') FROM itens ORDER BY criada DESC LIMIT 500").map_err(|_| "Histórico ilegível")?;
    let lista = q.query_map([], |r| Ok(json!({"id":r.get::<_, String>(0)?,"tipo":r.get::<_, String>(1)?,"titulo":r.get::<_, String>(2)?,"criada":r.get::<_, i64>(3)?,"estado":r.get::<_, String>(4)?,"pergunta":r.get::<_, Option<String>>(5).ok().flatten()})))
        .map_err(|_| "Histórico ilegível")?.filter_map(Result::ok).collect();
    Ok(lista)
}

#[tauri::command]
pub fn odin_abrir(state: tauri::State<'_, Core>, id: String) -> Result<Value, String> {
    let dados: String = banco(&state)?.query_row("SELECT dados FROM itens WHERE id=?1", [&id], |r| r.get(0)).map_err(|_| "Item não encontrado")?;
    serde_json::from_str(&dados).map_err(|_| "Item ilegível".into())
}

/// Apaga um item do histórico (a confirmação em dois passos fica na tela) e a cópia da imagem.
#[tauri::command]
pub fn odin_apagar(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    if id.contains(['/', '\\', '.']) { return Err("Item inválido".into()); }
    banco(&state)?.execute("DELETE FROM itens WHERE id=?1", [&id]).map_err(|_| "Não foi possível apagar")?;
    let _ = fs::remove_file(state.root.join("odin").join("imagens").join(format!("{id}.jpg")));
    let _ = fs::remove_file(state.root.join("odin").join("imagens").join(format!("{id}-lens.jpg")));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Pesquisa profunda

struct Nuvem { api: Api, base: String, secret: Secret, plataforma: String, rapido: String, escritor: String }

/// Nuvem para o Odin: só fora do modo 100% local e com uma conta conectada.
async fn nuvem(state: &Core, prefs: &Preferences) -> Option<Nuvem> {
    if prefs.usage_mode == UsageMode::LocalOnly { return None; }
    let plataforma = prefs.cloud_platform()?.to_string();
    let (api, base, secret, rapido) = state.nuvem_do_entendimento(prefs).await?;
    // Relatório e pesquisa da nuvem num modelo leve (terra, depois luna), para não gastar a cota
    // com o modelo principal (decisão do usuário, 07/12/2026).
    let escritor = rapido.clone();
    Some(Nuvem { api, base, secret, plataforma, rapido, escritor })
}

fn modelo_local(state: &Core, prefs: &Preferences) -> Option<Model> {
    state.models().ok().and_then(|m| models::choose(&m, Capability::Text, state.budget(prefs), prefs.context_tokens, None).ok())
}

const PLANO: &str = "Você é o Odin, o pesquisador da Ayla. Transforme o pedido em consultas para buscadores da web (DuckDuckGo, Bing). \
Cubra ângulos diferentes: definição, comparações, opiniões de usuários, dados oficiais, problemas conhecidos, novidades. \
Escreva em português e também em inglês quando o assunto tiver mais material em inglês. Use operadores quando ajudarem \
(site:reddit.com para opiniões, site:github.com para código, filetype:pdf para documentos, aspas para nomes exatos). \
Consultas curtas (2 a 8 palavras), sem repetir a mesma ideia. Marcadores entre colchetes, como [PESSOA_1], são dados trocados: deixe-os como estão. \
Responda só o JSON {\"consultas\": [\"...\"]}.";

fn esquema_plano() -> Value {
    json!({"type":"object","properties":{"consultas":{"type":"array","items":{"type":"string"}}},"required":["consultas"]})
}

fn ler_plano(raw: &str, quantas: usize) -> Vec<String> {
    let inicio = raw.find('{').unwrap_or(0);
    let fim = raw.rfind('}').map_or(raw.len(), |f| f + 1);
    let v: Value = serde_json::from_str(raw.get(inicio..fim).unwrap_or_default()).unwrap_or_default();
    let mut vistos = HashSet::new();
    v["consultas"].as_array().into_iter().flatten().filter_map(Value::as_str)
        .map(|c| c.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|c| c.chars().count() >= 2 && c.chars().count() <= 160)
        .filter(|c| vistos.insert(bases_fold(c))).take(quantas).collect()
}

fn bases_fold(c: &str) -> String { crate::core::bases::fold(c) }

/// Consultas pela nuvem (pedido anonimizado), senão pelo modelo local, senão variações simples.
#[allow(clippy::too_many_arguments)]
async fn planejar(state: &Core, prefs: &Preferences, nuvem: Option<&Nuvem>, anonimo: Option<&crate::core::anonimizar::Preparado>, local: Option<&Model>,
    pedido: &str, ja_lidas: &[String], quantas: usize, token: &CancellationToken) -> (Vec<String>, &'static str) {
    let contexto = if ja_lidas.is_empty() { format!("Gere {quantas} consultas.") } else {
        format!("Já li estas páginas:\n- {}\n\nGere {quantas} consultas NOVAS para o que ainda falta saber (detalhes, dados, outras visões), sem repetir o que essas páginas já cobrem.", ja_lidas.join("\n- "))
    };
    if let (Some(n), Some(a)) = (nuvem, anonimo.filter(|a| !a.sensivel)) {
        if let Ok(pedido_nuvem) = cloud::chat_request(n.api, &n.base, &n.secret, &n.rapido, None, PLANO, &[], &format!("Pedido: {}\n\n{contexto}", a.mensagem)) {
            if let Ok(raw) = cloud::stream(pedido_nuvem, n.api, token, |_| {}).await {
                let lista: Vec<String> = ler_plano(&raw, quantas).into_iter().map(|c| a.anonimo.restaurar(&c)).collect();
                if !lista.is_empty() { return (lista, "nuvem"); }
            }
        }
    }
    if let Some(m) = local {
        if let Ok(_gate) = state.take_gate(token, || {}).await {
            let mensagens = vec![json!({"role":"system","content":PLANO}), json!({"role":"user","content":format!("Pedido: {pedido}\n\n{contexto}")})];
            if let Ok(raw) = state.runtime.complete_json_sized(m, prefs, mensagens, esquema_plano(), 500, 0.3, token).await {
                let lista = ler_plano(&raw, quantas);
                if !lista.is_empty() { return (lista, "local"); }
            }
        }
    }
    // Sem IA: a primeira rodada sai por regras; as seguintes, pelo que já foi lido (em `pesquisar`).
    if !ja_lidas.is_empty() { return (Vec::new(), "nenhum"); }
    (o::consultas_por_regras(pedido, quantas), "regras")
}

/// Contadores das medições, atualizados pelas tarefas em paralelo.
#[derive(Default)]
struct Contas { bytes: AtomicU64, lidas: AtomicUsize, bloqueadas: AtomicUsize, falhas: AtomicUsize, ram_pico: AtomicU64, primeira_fonte: AtomicU64 }

/// Os buscadores de uma rodada, ao mesmo tempo: os da web em todas as consultas, os por API nas
/// duas primeiras. Um buscador que bloqueia duas vezes sai da pesquisa.
/// Com a chave da Brave, a API dela entra em todas as consultas. Devolve também as correções de
/// digitação que os buscadores sugeriram.
async fn buscar_todas(client: &reqwest::Client, consultas: &[String], fora: &Mapa<Motor, AtomicU8>, chave: Option<&str>, events: &Channel<Value>, token: &CancellationToken) -> (Vec<Achado>, Vec<Value>, Vec<String>) {
    let mut tarefas: Vec<(Motor, String)> = Vec::new();
    for (i, c) in consultas.iter().enumerate() {
        if chave.is_some() { for m in Motor::COM_CHAVE { tarefas.push((m, c.clone())); } }
        for m in Motor::WEB { tarefas.push((m, c.clone())); }
        if i < 2 { for m in Motor::APIS { tarefas.push((m, c.clone())); } }
    }
    let por_motor: Mapa<Motor, Arc<tokio::sync::Semaphore>> = Motor::WEB.iter().chain(Motor::APIS.iter()).chain(Motor::COM_CHAVE.iter()).map(|m| (*m, Arc::new(tokio::sync::Semaphore::new(if m.devagar() { 1 } else { 2 })))).collect();
    let mut fila = futures_util::stream::iter(tarefas).map(|(m, c)| {
        let sem = por_motor[&m].clone();
        async move {
            if fora.get(&m).is_some_and(|f| f.load(Ordering::Relaxed) >= 2) { return (m, 0, Err("fora".to_string())); }
            let _vez = sem.acquire().await;
            let inicio = Instant::now();
            let r = tokio::select! { _ = token.cancelled() => Err("interrompida".to_string()), r = o::buscar(client, m, &c, chave) => r };
            if let Err(e) = &r { if e.contains("bloqueou") { if let Some(f) = fora.get(&m) { f.fetch_add(1, Ordering::Relaxed); } } }
            let ms = inicio.elapsed().as_millis() as u64;
            // Os que pedem calma: intervalo antes da próxima busca no mesmo buscador.
            if m.devagar() { tokio::time::sleep(Duration::from_millis(700)).await; }
            (m, ms, r)
        }
    }).buffer_unordered(16);
    // A leitura não espera o buscador mais lento: com resultados suficientes, segue depois de 2,5 s;
    // sem eles, espera até 9 s.
    let inicio = tokio::time::Instant::now();
    let mut resultados: Vec<(Motor, u64, Result<(Vec<Achado>, Option<String>), String>)> = Vec::new();
    let mut quantos = 0;
    loop {
        let limite = inicio + Duration::from_millis(if quantos >= 20 { 2500 } else { 9000 });
        match tokio::time::timeout_at(limite, fila.next()).await {
            Ok(Some(r)) => {
                if let Ok((l, _)) = &r.2 { quantos += l.len(); }
                // A tela conta os buscadores conforme respondem.
                let do_motor: Vec<&(Motor, u64, Result<(Vec<Achado>, Option<String>), String>)> = resultados.iter().chain(std::iter::once(&r)).filter(|x| x.0 == r.0 && x.2.as_ref().err().is_none_or(|e| e != "fora")).collect();
                let ok = do_motor.iter().filter(|x| x.2.is_ok()).count();
                let itens: usize = do_motor.iter().filter_map(|x| x.2.as_ref().ok()).map(|(l, _)| l.len()).sum();
                let erro = do_motor.iter().rev().find_map(|x| x.2.as_ref().err().cloned());
                let _ = events.send(json!({"type":"motor","motor":{"motor":r.0.nome(),"ok":ok,"falhas":do_motor.len() - ok,"itens":itens,"erro":if ok == 0 { erro } else { None }}}));
                resultados.push(r);
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    drop(fila);
    let mut achados = Vec::new();
    let mut sugestoes = Vec::new();
    let mut resumo: Mapa<Motor, (usize, usize, usize, u64, Option<String>)> = Mapa::new();
    for (m, ms, r) in resultados {
        let e = resumo.entry(m).or_default();
        match r {
            Ok((l, sugestao)) => { e.0 += 1; e.2 += l.len(); e.3 += ms; achados.extend(l); sugestoes.extend(sugestao); }
            Err(erro) if erro != "fora" => { e.1 += 1; e.4 = Some(erro); }
            Err(_) => {}
        }
    }
    let motores: Vec<Value> = resumo.into_iter().map(|(m, (ok, falhas, itens, ms, erro))| {
        json!({"motor":m.nome(),"ok":ok,"falhas":falhas,"itens":itens,"ms_medio":if ok > 0 { ms / ok as u64 } else { 0 },"erro":erro})
    }).collect();
    (achados, motores, sugestoes)
}

/// Junta o resumo de uma rodada ao das anteriores: uma linha por buscador.
fn somar_motores(total: &mut Vec<Value>, rodada: Vec<Value>) {
    for m in rodada {
        let n = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0);
        match total.iter_mut().find(|t| t["motor"] == m["motor"]) {
            None => total.push(m),
            Some(t) => {
                let ok = n(t, "ok") + n(&m, "ok");
                let ms = (n(t, "ms_medio") * n(t, "ok") + n(&m, "ms_medio") * n(&m, "ok")).checked_div(ok).unwrap_or(0);
                let erro = if ok > 0 { Value::Null } else if m["erro"].is_null() { t["erro"].clone() } else { m["erro"].clone() };
                *t = json!({"motor":m["motor"],"ok":ok,"falhas":n(t, "falhas") + n(&m, "falhas"),"itens":n(t, "itens") + n(&m, "itens"),"ms_medio":ms,"erro":erro});
            }
        }
    }
}

/// Pesquisa da nuvem (ChatGPT ou OpenAI) como mais um buscador: só os endereços que ela citar.
async fn busca_da_nuvem(n: &Nuvem, a: &crate::core::anonimizar::Preparado, prazo: Duration, token: &CancellationToken) -> Result<Vec<Achado>, String> {
    let instrucoes = "Você ajuda o Odin, um pesquisador. Ache as melhores páginas da web sobre o pedido (variadas: oficiais, guias, discussões, dados) e cite cada uma.";
    let pedido = cloud::search_request(&n.plataforma, &n.secret, &n.escritor, None, instrucoes, &[], &a.mensagem)?;
    let texto = tokio::time::timeout(prazo, cloud::stream_search(pedido, token, false, |_| {})).await.map_err(|_| "a pesquisa da nuvem demorou demais".to_string())??;
    Ok(o::enderecos_no_texto(&texto))
}

/// Lê as páginas escolhidas ao mesmo tempo, no máximo duas por site de cada vez.
#[allow(clippy::too_many_arguments)]
async fn ler_todas(client: &reqwest::Client, fontes: Vec<Fonte>, paralelo: usize, por_site: &std::sync::Mutex<Mapa<String, Arc<tokio::sync::Semaphore>>>,
    contas: &Contas, relogio: &o::Relogio, total: usize, events: &Channel<Value>, token: &CancellationToken, prazo: Instant) -> Vec<(Fonte, Result<Pagina, (String, String)>, u64)> {
    futures_util::stream::iter(fontes).map(|f| {
        let sem = por_site.lock().map(|mut m| m.entry(f.dominio.clone()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(2))).clone()).unwrap_or_else(|_| Arc::new(tokio::sync::Semaphore::new(2)));
        async move {
            let _vez = sem.acquire().await;
            let inicio = Instant::now();
            let leitura = if Instant::now() >= prazo { Leitura::Falhou("sem tempo (limite do nível)".into()) } else {
                tokio::select! { _ = token.cancelled() => Leitura::Falhou("interrompida".into()), _ = tokio::time::sleep_until(prazo.into()) => Leitura::Falhou("sem tempo (limite do nível)".into()), l = o::ler(client, &f.url) => l }
            };
            let ms = inicio.elapsed().as_millis() as u64;
            let r = match leitura {
                Leitura::Lida(p) => {
                    contas.bytes.fetch_add(p.bytes as u64, Ordering::Relaxed);
                    contas.lidas.fetch_add(1, Ordering::Relaxed);
                    let _ = contas.primeira_fonte.compare_exchange(0, relogio.ms(), Ordering::Relaxed, Ordering::Relaxed);
                    Ok(p)
                }
                Leitura::Bloqueada(m) => { contas.bloqueadas.fetch_add(1, Ordering::Relaxed); Err(("bloqueada".to_string(), m)) }
                Leitura::Falhou(m) => { contas.falhas.fetch_add(1, Ordering::Relaxed); Err(("falhou".to_string(), m)) }
            };
            let feitas = contas.lidas.load(Ordering::Relaxed) + contas.bloqueadas.load(Ordering::Relaxed) + contas.falhas.load(Ordering::Relaxed);
            let (estado, motivo, titulo) = match &r { Ok(p) => ("lida", String::new(), p.titulo.clone()), Err((e, m)) => (e.as_str(), m.clone(), String::new()) };
            let _ = events.send(json!({"type":"fonte","url":f.url,"estado":estado,"motivo":motivo,"titulo":titulo,"ms":ms}));
            let _ = events.send(json!({"type":"progresso","feitas":feitas,"total":total}));
            (f, r, ms)
        }
    }).buffer_unordered(paralelo).collect().await
}

const ESCREVER: &str = "Você é o Odin, o pesquisador da Ayla. Escreva em português do Brasil um relatório completo e bem organizado que responda ao pedido, \
usando SOMENTE os trechos das fontes numeradas abaixo. Comece com um resumo direto de 2 a 4 frases. Depois, seções com títulos (##), listas e tabelas quando ajudarem. \
Cite cada afirmação com o número da fonte entre colchetes, como [3] ou [2][5]; nunca invente fontes, números ou links. Quando as fontes discordarem, mostre as versões e quem diz o quê. \
Se algo importante do pedido não aparecer nas fontes, diga isso numa seção final \"Lacunas\". Não escreva a lista de fontes no fim: a Ayla mostra a lista. \
Marcadores entre colchetes como [PESSOA_1] são dados trocados: use-os como estão.";

fn contexto_das_fontes(cited: &[(usize, &Pagina, Vec<String>)], limite: usize) -> String {
    let mut s = String::new();
    for (n, p, trechos) in cited {
        let titulo = if p.titulo.is_empty() { &p.url } else { &p.titulo };
        let cabecalho = format!("[{n}] {titulo} — {}\n", p.url);
        let mut separador = cabecalho.as_str();
        for trecho in trechos {
            if s.len() + separador.len() + trecho.len() + 2 > limite { break; }
            s.push_str(separador);
            s.push_str(trecho);
            separador = "\n…\n";
        }
        if separador != cabecalho { s.push_str("\n\n"); }
    }
    s
}

fn conferir_relatorio(texto: &str, fontes: &[(usize, &Pagina, Vec<String>)]) -> Result<(), String> {
    let inicio = bases_fold(texto.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '#' | '*' | '>' | '_')));
    let recusas = ["nao posso ajudar", "nao posso fornecer", "nao posso indicar", "nao posso compartilhar",
        "nao posso atender", "nao posso redigir", "nao posso disponibilizar", "nao consigo ajudar",
        "nao consigo fornecer", "i cannot assist", "i can t assist", "i cannot provide", "i can t provide"];
    let inicio = inicio.trim().trim_start_matches("sinto muito ").trim_start_matches("desculpe ").trim_start_matches("sorry ");
    if recusas.iter().any(|recusa| inicio.starts_with(recusa)) {
        return Err("o modelo recusou a redação".into());
    }
    if !fontes.iter().any(|(n, _, _)| texto.contains(&format!("[{n}]"))) {
        return Err("o modelo respondeu sem citar as fontes da pesquisa".into());
    }
    Ok(())
}

fn dominio_prioritario(dominio: &str, cadastrados: &HashSet<String>) -> bool {
    cadastrados.contains(dominio) || dominio.match_indices('.')
        .any(|(i, _)| cadastrados.contains(&dominio[i + 1..]))
}

fn escolher_fontes(fontes: &[Fonte], tentadas: &HashSet<String>, fatia: usize,
    limite: usize, por_dominio: &mut Mapa<String, usize>, cadastrados: &HashSet<String>) -> Vec<Fonte>
{
    if cadastrados.is_empty() {
        return o::escolher(fontes, tentadas, fatia, limite, por_dominio);
    }
    let (prioritarias, gerais): (Vec<_>, Vec<_>) = fontes.iter().cloned()
        .partition(|f| dominio_prioritario(&f.dominio, cadastrados));
    let mut escolhidas = o::escolher(&prioritarias, tentadas, fatia.div_ceil(2), limite, por_dominio);
    escolhidas.extend(o::escolher(&gerais, tentadas, fatia - escolhidas.len(), limite, por_dominio));
    if escolhidas.len() < fatia {
        let mut usadas = tentadas.clone();
        usadas.extend(escolhidas.iter().map(|f| o::chave(&f.url)));
        escolhidas.extend(o::escolher(&prioritarias, &usadas, fatia - escolhidas.len(), limite, por_dominio));
    }
    escolhidas
}

/// Pesquisa profunda: plano → rodadas de busca e leitura → relatório com fontes. Devolve o item
/// guardado no histórico (também quando interrompida: fica o que já foi lido).
#[tauri::command]
pub async fn odin_pesquisar(state: tauri::State<'_, Core>, request_id: String, pergunta: String, nivel: String, events: Channel<Value>) -> Result<Value, String> {
    let pergunta = pergunta.trim().to_string();
    if pergunta.is_empty() || pergunta.chars().count() > 4000 { return Err("Escreva o que pesquisar (até 4.000 caracteres)".into()); }
    let token = state.job(&request_id)?;
    let r = pesquisar(&state, &pergunta, Nivel::de(&nivel), &events, &token).await;
    state.finish(&request_id);
    r
}

async fn pesquisar(state: &Core, pergunta: &str, nivel: Nivel, events: &Channel<Value>, token: &CancellationToken) -> Result<Value, String> {
    let relogio = o::Relogio::default();
    let (cpu0, ram0) = (o::cpu_segundos(), o::ram_mb());
    let contas = Arc::new(Contas::default());
    contas.ram_pico.store(ram0 as u64, Ordering::Relaxed);
    let amostrador = CancellationToken::new();
    tokio::spawn({ let (contas, fim) = (contas.clone(), amostrador.clone()); async move {
        loop {
            contas.ram_pico.fetch_max(o::ram_mb() as u64, Ordering::Relaxed);
            tokio::select! { _ = fim.cancelled() => break, _ = tokio::time::sleep(Duration::from_millis(200)) => {} }
        }
    }});
    let _parar = amostrador.clone().drop_guard();
    let fase = |f: &str, texto: &str| { let _ = events.send(json!({"type":"fase","fase":f,"texto":texto})); };
    // Avisos vão para a tela e ficam guardados com a pesquisa.
    let mut avisos: Vec<String> = Vec::new();
    let avisar = |avisos: &mut Vec<String>, texto: String| { let _ = events.send(json!({"type":"aviso","texto":texto})); avisos.push(texto); };
    let id = novo_id("pesquisa");
    let prefs = state.prefs()?;
    let client = o::cliente()?;

    // 1. Plano: nuvem com o pedido anonimizado; assunto sensível fica no local.
    fase("plano", "Planejando as buscas…");
    let local = modelo_local(state, &prefs);
    let nuvem = nuvem(state, &prefs).await;
    let anonimo = match (&nuvem, &local) {
        (Some(_), Some(m)) => {
            let _gate = state.take_gate(token, || {}).await?;
            crate::core::anonimizar::preparar(state, m, &prefs, pergunta, "", token).await
        }
        // Sem modelo local para marcar nomes, só as trocas fixas (e-mail, telefone, documentos…) e
        // nenhum envio se o texto parecer pessoal.
        (Some(_), None) => Some(crate::core::anonimizar::Preparado { anonimo: crate::core::anonimizar::por_formato(pergunta), mensagem: crate::core::anonimizar::por_formato(pergunta).texto, recente: String::new(), sensivel: policy::suspect_content(pergunta) }),
        _ => None,
    };
    let usa_nuvem = nuvem.as_ref().filter(|_| anonimo.as_ref().is_some_and(|a| !a.sensivel));
    if anonimo.as_ref().is_some_and(|a| a.sensivel) { avisar(&mut avisos, "O pedido parece ter algo pessoal: o plano e o relatório ficam neste computador.".into()); }
    let (mut consultas, plano_por) = planejar(state, &prefs, usa_nuvem, anonimo.as_ref(), local.as_ref(), pergunta, &[], nivel.consultas(), token).await;
    consultas.insert(0, pergunta.chars().take(300).collect());
    let plano_ms = relogio.ms();
    let _ = events.send(json!({"type":"consultas","rodada":1,"lista":consultas,"por":plano_por}));

    // 2. Rodadas de busca e leitura.
    let prazo = Instant::now() + nivel.prazo();
    let fora: Mapa<Motor, AtomicU8> = Motor::WEB.iter().chain(Motor::APIS.iter()).chain(Motor::COM_CHAVE.iter()).map(|m| (*m, AtomicU8::new(0))).collect();
    // Testes automáticos não gastam o crédito da chave da Brave da pessoa.
    let chave = state.vault_get(Motor::CHAVE_BRAVE).filter(|_| std::env::var("AYLA_SEM_BRAVE").is_err());
    // O pedido para as buscas seguintes: com os erros de digitação corrigidos, quando houver.
    let mut pedido_busca = pergunta.to_string();
    let por_site = std::sync::Mutex::new(Mapa::new());
    let mut achados: Vec<Achado> = Vec::new();
    let mut tentadas: HashSet<String> = HashSet::new();
    let mut por_dominio: Mapa<String, usize> = Mapa::new();
    let mut lidas: Vec<(Fonte, Pagina, u64)> = Vec::new();
    let mut problemas: Vec<Value> = Vec::new();
    let mut todas_consultas = consultas.clone();
    let mut motores_resumo: Vec<Value> = Vec::new();
    let fontes_publicas = !policy::suspect_content(pergunta) && !crate::core::organs::finance_question(pergunta)
        && !anonimo.as_ref().is_some_and(|a| a.sensivel);
    let cadastrados: HashSet<_> = prefs.odin_sources.iter().filter(|_| fontes_publicas)
        .map(|dominio| dominio.trim().to_ascii_lowercase().trim_start_matches("www.").to_owned()).collect();
    let mut consultas_fontes = Vec::new();
    let (mut busca_ms, mut leitura_ms) = (0u64, 0u64);
    let mut pesos = o::pesos(pergunta, &consultas);
    for rodada in 0..nivel.rodadas() {
        if token.is_cancelled() || Instant::now() >= prazo { break; }
        let rodada_consultas = if rodada == 0 { consultas.clone() } else {
            fase("plano", &format!("Rodada {}: procurando o que faltou…", rodada + 1));
            let titulos: Vec<String> = lidas.iter().rev().take(40).map(|(f, p, _)| if p.titulo.is_empty() { f.url.clone() } else { p.titulo.clone() }).collect();
            let quantas = (nivel.consultas() / 2).max(3);
            let (mut novas, mut por) = planejar(state, &prefs, usa_nuvem, anonimo.as_ref(), local.as_ref(), &pedido_busca, &titulos, quantas, token).await;
            if novas.is_empty() {
                let paginas: Vec<&Pagina> = lidas.iter().map(|(_, p, _)| p).collect();
                novas = o::consultas_seguintes(&pedido_busca, &o::escolher_trechos(&paginas, &pesos, 60_000, 3), &todas_consultas, quantas);
                por = "regras";
            }
            let novas: Vec<String> = novas.into_iter().filter(|c| !todas_consultas.contains(c)).collect();
            if !novas.is_empty() { let _ = events.send(json!({"type":"consultas","rodada":rodada + 1,"lista":novas,"por":por})); }
            todas_consultas.extend(novas.clone());
            novas
        };
        fase("busca", &format!("Buscando em {} buscadores ({} consultas)…", Motor::WEB.len() + Motor::APIS.len() + usize::from(chave.is_some()) + usize::from(usa_nuvem.is_some() && rodada == 0), rodada_consultas.len()));
        let inicio = Instant::now();
        let nuvem_busca = async {
            match (rodada, usa_nuvem, anonimo.as_ref()) {
                (0, Some(n), Some(a)) if matches!(n.plataforma.as_str(), "chatgpt" | "openai") => {
                    let r = busca_da_nuvem(n, a, Duration::from_secs(if nivel == Nivel::Rapida { 30 } else { 75 }), token).await;
                    let _ = events.send(json!({"type":"motor","motor":{"motor":"Pesquisa da nuvem","ok":usize::from(r.is_ok()),"falhas":usize::from(r.is_err()),"itens":r.as_ref().map_or(0, Vec::len),"erro":r.as_ref().err()}}));
                    r.unwrap_or_default()
                }
                _ => Vec::new(),
            }
        };
        let busca_configurada = async {
            if rodada != 0 || cadastrados.is_empty() {
                return Vec::new();
            }
            super::super::odin_catalogos::buscar_configuradas(
                &prefs.odin_sources, &client, &consultas[0], token, prazo,
            ).await
        };
        let ((mut novos, motores, sugestoes), da_nuvem, das_fontes) = tokio::join!(
            buscar_todas(&client, &rodada_consultas, &fora, chave.as_deref(), events, token),
            nuvem_busca,
            busca_configurada,
        );
        somar_motores(&mut motores_resumo, motores);
        if rodada == 0 {
            // Erro de digitação: busca de novo, já na primeira rodada, pelo pedido corrigido.
            let trocas = o::correcoes(pergunta, &novos, &sugestoes);
            if !trocas.is_empty() && !token.is_cancelled() {
                pedido_busca = o::corrigir(pergunta, &trocas);
                avisar(&mut avisos, format!("Corrigi a digitação e busquei também por “{pedido_busca}”."));
                for (_, certa) in &trocas { let p = pesos.entry(certa.clone()).or_insert(0.0); *p = p.max(1.9); }
                let corrigida = vec![pedido_busca.chars().take(300).collect::<String>()];
                let _ = events.send(json!({"type":"consultas","rodada":1,"lista":corrigida,"por":"correção"}));
                todas_consultas.extend(corrigida.clone());
                let (mais, motores, _) = buscar_todas(&client, &corrigida, &fora, chave.as_deref(), events, token).await;
                somar_motores(&mut motores_resumo, motores);
                novos.extend(mais);
            }
            let mut web: Vec<&str> = Motor::WEB.iter().map(|m| m.nome()).collect();
            if chave.is_some() { web.extend(Motor::COM_CHAVE.iter().map(|m| m.nome())); }
            let responderam = motores_resumo.iter().filter(|m| web.contains(&m["motor"].as_str().unwrap_or_default()) && m["ok"].as_u64().unwrap_or(0) > 0).count();
            if responderam * 2 < web.len() {
                avisar(&mut avisos, format!("Só {responderam} de {} buscadores da web responderam à busca geral. Os resultados podem ficar incompletos.", web.len()));
            }
        }
        busca_ms += inicio.elapsed().as_millis() as u64;
        achados.extend(novos);
        achados.extend(da_nuvem);
        for consulta in &das_fontes {
            for (posicao, fonte) in consulta.itens.iter().enumerate() {
                achados.extend(fonte.motores.iter().map(|motor| Achado {
                    url: fonte.url.clone(), titulo: fonte.titulo.clone(), trecho: fonte.trecho.clone(), motor: motor.clone(), posicao,
                }));
            }
        }
        consultas_fontes.extend(das_fontes);
        if rodada > 0 {
            let paginas: Vec<&Pagina> = lidas.iter().map(|(_, p, _)| p).collect();
            achados.extend(o::links_promissores(&paginas, &pesos, &tentadas, nivel.paginas() / 4));
        }
        let mut fontes = o::juntar(achados.clone());
        o::relevancia(&mut fontes, &pesos);
        let restante = nivel.paginas().saturating_sub(tentadas.len());
        let fatia = match (nivel.rodadas(), rodada) { (1, _) => restante, (2, 0) => restante * 6 / 10, (3, 0) => restante / 2, (3, 1) => restante * 6 / 10, _ => restante };
        let escolhidas = escolher_fontes(&fontes, &tentadas, fatia, nivel.por_dominio() * (rodada + 1), &mut por_dominio, &cadastrados);
        if escolhidas.is_empty() { if rodada == 0 { problemas.push(json!({"aviso":"Nenhum buscador respondeu"})); } continue; }
        for f in &escolhidas { tentadas.insert(o::chave(&f.url)); }
        let _ = events.send(json!({"type":"fontes","lista":escolhidas.iter().map(|f| json!({"url":f.url,"titulo":f.titulo,"dominio":f.dominio,"motores":f.motores,"estado":"fila"})).collect::<Vec<_>>()}));
        fase("leitura", &format!("Lendo {} páginas em paralelo…", escolhidas.len()));
        let inicio = Instant::now();
        for (f, r, ms) in ler_todas(&client, escolhidas, nivel.paralelo(), &por_site, &contas, &relogio, tentadas.len(), events, token, prazo).await {
            match r {
                Ok(p) => lidas.push((f, p, ms)),
                Err((estado, motivo)) => match o::pagina_do_buscador(&f, &motivo) {
                    Some(p) => lidas.push((f, p, ms)),
                    None => problemas.push(json!({"url":f.url,"titulo":f.titulo,"dominio":f.dominio,"motores":f.motores,"estado":estado,"motivo":motivo})),
                },
            }
        }
        leitura_ms += inicio.elapsed().as_millis() as u64;
    }

    // 3. Trechos e relatório.
    let pontos: Mapa<String, f64> = o::juntar(achados).into_iter().map(|f| (o::chave(&f.url), f.pontos)).collect();
    lidas.sort_by(|a, b| dominio_prioritario(&b.0.dominio, &cadastrados).cmp(&dominio_prioritario(&a.0.dominio, &cadastrados))
        .then_with(|| pontos.get(&o::chave(&b.0.url)).unwrap_or(&0.0).total_cmp(pontos.get(&o::chave(&a.0.url)).unwrap_or(&0.0))));
    let paginas: Vec<&Pagina> = lidas.iter().map(|(_, p, _)| p).collect();
    let videos = crate::core::odin_video::ordenar(paginas.iter().filter_map(|p| {
        p.video.as_ref().map(|video| (p.url.as_str(), video))
    })).into_iter().map(|(url, video)| json!({
        "url":url, "titulo":video.titulo, "duracao_s":video.duracao_s, "altura":video.altura,
    })).collect::<Vec<_>>();
    let orcamento_local = local.as_ref().map_or(nivel.orcamento_nuvem(), |m| {
        (state.runtime.context_for(m, &prefs) as usize).saturating_sub(3500).max(1500) * 3
    }).min(nivel.orcamento_nuvem());
    let orcamento = if usa_nuvem.is_none() { orcamento_local } else { nivel.orcamento_nuvem() };
    let trechos = o::escolher_trechos(&paginas, &pesos, orcamento, nivel.trechos_por_fonte());
    let mut numero: Mapa<usize, usize> = Mapa::new();
    let mut por_fonte: Vec<(usize, &Pagina, Vec<String>)> = Vec::new();
    for t in &trechos {
        let n = *numero.entry(t.fonte).or_insert_with(|| { por_fonte.push((por_fonte.len() + 1, paginas[t.fonte], Vec::new())); por_fonte.len() });
        por_fonte[n - 1].2.push(t.texto.clone());
    }
    let citadas: HashSet<usize> = numero.keys().copied().collect();
    let mut fontes: Vec<Value> = numero.iter().map(|(&i, &n)| (n, i)).collect::<std::collections::BTreeMap<_, _>>().into_iter().map(|(n, i)| {
        let (f, p, ms) = &lidas[i];
        json!({"n":n,"url":p.url,"titulo":if p.titulo.is_empty() { f.titulo.clone() } else { p.titulo.clone() },"dominio":f.dominio,"motores":f.motores,"estado":"citada","ms":ms,"trechos":por_fonte[n - 1].2.len(),"motivo":p.pelo_buscador.as_ref().map(|m| format!("texto do buscador ({m})"))})
    }).collect();
    fontes.extend(lidas.iter().enumerate().filter(|(i, _)| !citadas.contains(i)).map(|(_, (f, p, ms))| json!({"url":p.url,"titulo":if p.titulo.is_empty() { f.titulo.clone() } else { p.titulo.clone() },"dominio":f.dominio,"motores":f.motores,"estado":"lida","ms":ms,"motivo":p.pelo_buscador.as_ref().map(|m| format!("texto do buscador ({m})"))})));
    fontes.extend(problemas.iter().filter(|p| p.get("url").is_some()).cloned());

    // Relatório sem IA, pronto logo depois da leitura; a IA, se houver, redige uma versão a mais.
    let citadas_extrato: Vec<o::Citada<'_>> = por_fonte.iter().map(|(n, p, ts)| o::Citada { n: *n, titulo: &p.titulo, dominio: &lidas[*numero.iter().find(|(_, &m)| m == *n).map(|(i, _)| i).unwrap_or(&0)].0.dominio, trechos: ts }).collect();
    let extrato = o::relatorio_extrativo(pergunta, &pesos, &citadas_extrato);
    let extrato_ms = if extrato.is_empty() { 0 } else { relogio.ms() };
    if !extrato.is_empty() { let _ = events.send(json!({"type":"extrato","texto":extrato,"fontes":fontes})); }
    let mut relatorio = String::new();
    let mut origem = String::new();
    let mut escrita_ms = 0;
    let mut primeira_palavra = 0u64;
    let interrompida = token.is_cancelled();
    if !interrompida && !por_fonte.is_empty() {
        if usa_nuvem.is_some() || local.is_some() { fase("escrita", "Escrevendo o relatório…"); }
        let inicio = Instant::now();
        let relay = |e: Value, relatorio: &mut String, primeira_palavra: &mut u64| {
            if let Some(t) = e["text"].as_str().filter(|_| e["type"] == "token") {
                if *primeira_palavra == 0 { *primeira_palavra = relogio.ms(); }
                relatorio.push_str(t);
                let _ = events.send(json!({"type":"token","text":t}));
            }
        };
        let mut feito = false;
        if let (Some(n), Some(a)) = (usa_nuvem, anonimo.as_ref()) {
            let mut restaurador = crate::core::anonimizar::Restaurador::new(a.anonimo.clone());
            let contexto = contexto_das_fontes(&por_fonte, usize::MAX);
            let r = match cloud::chat_request(n.api, &n.base, &n.secret, &n.escritor, None, ESCREVER, &[], &format!("Pedido: {}\n\nFontes:\n\n{contexto}", a.mensagem)) {
                Ok(pedido) => cloud::stream(pedido, n.api, token, |mut e| {
                    if let Some(t) = e["text"].as_str() { let t = restaurador.empurrar(t); e["text"] = json!(t); }
                    relay(e, &mut relatorio, &mut primeira_palavra);
                }).await.and_then(|texto| conferir_relatorio(&texto, &por_fonte)),
                Err(e) => Err(e),
            };
            match r {
                Ok(_) => {
                    let resto = restaurador.terminar();
                    if !resto.is_empty() { relay(json!({"type":"token","text":resto}), &mut relatorio, &mut primeira_palavra); }
                    feito = true;
                    origem = format!("Relatório pela nuvem ({}){}", n.escritor, if a.anonimo.trocas.is_empty() { "" } else { " · pedido anonimizado" });
                }
                Err(e) if token.is_cancelled() => { origem = format!("Interrompido ({e})"); feito = true; }
                Err(e) => {
                    let proximo = if local.is_some() { "Tentando com o modelo local." } else { "Os trechos das fontes estão disponíveis." };
                    avisar(&mut avisos, format!("A redação pela nuvem falhou ({e}). {proximo}"));
                    relatorio.clear();
                    primeira_palavra = 0;
                    let _ = events.send(json!({"type":"limpar"}));
                }
            }
        }
        if !feito {
            if let Some(m) = &local {
                fase("escrita", "Escrevendo o relatório neste computador…");
                let contexto = contexto_das_fontes(&por_fonte, orcamento_local);
                if let Ok(_gate) = state.take_gate(token, || {}).await {
                    let mensagens = vec![json!({"role":"system","content":ESCREVER}), json!({"role":"user","content":format!("Pedido: {pergunta}\n\nFontes:\n\n{contexto}")})];
                    match state.runtime.local_chat(m, Capability::Text, &prefs, mensagens, token, |e| relay(e, &mut relatorio, &mut primeira_palavra)).await {
                        Ok(_) if !relatorio.trim().is_empty() => origem = format!("Relatório neste computador ({})", m.name),
                        Ok(_) => origem = "Resumo sem IA: trechos copiados das fontes.".into(),
                        Err(e) if token.is_cancelled() => origem = format!("Interrompido ({e})"),
                        Err(e) => {
                            avisar(&mut avisos, format!("O modelo local não terminou o relatório ({e}). Os trechos das fontes estão disponíveis."));
                            relatorio.clear();
                            origem = "Resumo sem IA: trechos copiados das fontes.".into();
                        }
                    }
                } else {
                    origem = "Relatório interrompido.".into();
                }
            } else {
                origem = "Resumo sem IA: trechos copiados das fontes.".into();
            }
        }
        escrita_ms = inicio.elapsed().as_millis() as u64;
    } else if !videos.is_empty() && !interrompida {
        origem = "Vídeos encontrados pelos metadados das páginas.".into();
    } else if !interrompida {
        origem = "Nenhuma página com texto sobre o pedido; veja as fontes bloqueadas para abrir no navegador.".into();
    }
    let interrompida = interrompida || token.is_cancelled();

    let total_ms = relogio.ms();
    let cpu = o::cpu_segundos() - cpu0;
    let medidas = json!({
        "total_ms":total_ms,"plano_ms":plano_ms,"busca_ms":busca_ms,"leitura_ms":leitura_ms,"escrita_ms":escrita_ms,
        "primeira_fonte_ms":contas.primeira_fonte.load(Ordering::Relaxed),"extrato_ms":extrato_ms,"primeira_palavra_ms":primeira_palavra,
        "consultas":todas_consultas.len(),"tentadas":tentadas.len(),"lidas":contas.lidas.load(Ordering::Relaxed),
        "bloqueadas":contas.bloqueadas.load(Ordering::Relaxed),"falhas":contas.falhas.load(Ordering::Relaxed),
        "citadas":por_fonte.len(),"trechos":trechos.len(),"mb_baixados":(contas.bytes.load(Ordering::Relaxed) as f64 / 1_048_576.0 * 10.0).round() / 10.0,
        "paralelo":nivel.paralelo(),"cpu_s":(cpu * 100.0).round() / 100.0,"cpu_pct":if total_ms > 0 { (cpu * 1000.0 / total_ms as f64 * 100.0).round() } else { 0.0 },
        "ram_inicio_mb":ram0.round(),"ram_pico_mb":contas.ram_pico.load(Ordering::Relaxed),"motores":motores_resumo,
    });
    let _ = events.send(json!({"type":"medidas","medidas":medidas}));
    let item = json!({"id":id,"tipo":"pesquisa","titulo":titulo_de(pergunta),"criada":store::now(),"pergunta":pergunta,"nivel":nivel.nome(),
        "estado":if interrompida { "interrompida" } else if relatorio.trim().is_empty() && extrato.is_empty() && videos.is_empty() { "sem_relatorio" } else { "pronta" },
        "relatorio":relatorio,"extrato":extrato,"videos":videos,"origem":origem,"avisos":avisos,"consultas":todas_consultas,
        "consultas_fontes":consultas_fontes,"fontes":fontes,"medidas":medidas});
    guardar(state, &item)?;
    fase("fim", "Pronto");
    Ok(item)
}

// ---------------------------------------------------------------------------------------------
// Busca reversa

/// Escolher uma imagem do computador.
#[tauri::command]
pub async fn odin_escolher_imagem(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let p = crate::seletor::Pedido::arquivo().titulo("Escolher imagem").filtro("Imagens", &["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif", "tif", "tiff"]);
    Ok(crate::seletor::um(&app, p).await?.map(|p| p.to_string_lossy().into_owned()))
}

/// Imagem colada ou arrastada (base64) ou de um endereço público: vira um arquivo temporário do Odin.
#[tauri::command]
pub async fn odin_imagem_recebida(state: tauri::State<'_, Core>, dados: Option<String>, url: Option<String>) -> Result<String, String> {
    let bytes = match (dados, url) {
        (Some(d), _) => base64::engine::general_purpose::STANDARD.decode(d.split_once(',').map_or(d.as_str(), |(_, b)| b)).map_err(|_| "Imagem inválida")?,
        (None, Some(u)) => {
            let u = u.trim();
            if !crate::core::hand_abas::endereco_publico(u) { return Err("Use um endereço público (http ou https)".into()); }
            let r = o::cliente()?.get(u).send().await.map_err(|_| "O endereço não respondeu")?;
            if !r.status().is_success() { return Err(format!("O endereço respondeu {}", r.status().as_u16())); }
            crate::core::http_body::complete(r, 40 << 20, "Imagem grande demais (máximo 40 MB)", "O download parou").await?
        }
        _ => return Err("Nenhuma imagem recebida".into()),
    };
    if bytes.len() > 40 * 1024 * 1024 { return Err("Imagem grande demais (máximo 40 MB)".into()); }
    let dir = state.root.join("odin").join("recebidas");
    fs::create_dir_all(&dir).map_err(|_| "Não foi possível guardar a imagem")?;
    // As antigas (mais de um dia) saem.
    if let Ok(lista) = fs::read_dir(&dir) {
        for e in lista.flatten() { if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > Duration::from_secs(86_400)) { let _ = fs::remove_file(e.path()); } }
    }
    let caminho = dir.join(format!("{}.img", novo_id("recebida")));
    fs::write(&caminho, &bytes).map_err(|_| "Não foi possível guardar a imagem")?;
    Ok(caminho.to_string_lossy().into_owned())
}

/// Antes do cartão: a imagem como vai sair (sem metadados, reduzida) e, com um modelo de visão
/// local, se ela mostra rosto ou documento (aviso a mais no cartão). Nada sai do computador.
#[tauri::command]
pub async fn odin_reversa_conferir(state: tauri::State<'_, Core>, caminho: String) -> Result<Value, String> {
    let origem = PathBuf::from(&caminho);
    if !origem.is_file() { return Err("Imagem não encontrada".into()); }
    let pronta = tauri::async_runtime::spawn_blocking(move || rev::preparar(&origem)).await.map_err(|_| "A conversão parou")??;
    let previa = format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&pronta.miniatura));
    let prefs = state.prefs()?;
    let visao = state.models().ok().and_then(|m| models::choose(&m, Capability::Vision, state.budget(&prefs), prefs.context_tokens, None).ok());
    let mut conferida = Value::Null;
    if let Some(m) = visao {
        let token = CancellationToken::new();
        let imagem = format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&pronta.miniatura));
        let mensagens = vec![json!({"role":"user","content":[
            {"type":"text","text":"Responda só o JSON. rosto: a imagem mostra o rosto de uma pessoa real (foto, não desenho)? documento: mostra um documento pessoal, cartão, receita, tela com dados pessoais ou placa de carro?"},
            {"type":"image_url","image_url":{"url":imagem}}]})];
        let esquema = json!({"type":"object","properties":{"rosto":{"type":"boolean"},"documento":{"type":"boolean"}},"required":["rosto","documento"]});
        if let Ok(_gate) = state.take_gate(&token, || {}).await {
            if let Ok(raw) = tokio::time::timeout(Duration::from_secs(60), state.runtime.complete_json_sized(&m, &prefs, mensagens, esquema, 60, 0.0, &token)).await.unwrap_or(Err(String::new())) {
                conferida = serde_json::from_str(&raw).unwrap_or(Value::Null);
            }
        }
    }
    Ok(json!({"previa":previa,"largura":pronta.largura,"altura":pronta.altura,"kb":pronta.jpeg.len() / 1024,"conferida":conferida,
        "sites":Site::TODOS.iter().map(|s| json!({"id":s.id(),"nome":s.nome()})).collect::<Vec<_>>()}))
}

/// Envia a imagem aos sites marcados no cartão, todos ao mesmo tempo; cada resposta chega à tela
/// quando fica pronta. Guarda a miniatura e os resultados no histórico.
/// Prefixo do "abrir" do Lens: a interface chama `odin_abrir_lens` com o id da busca.
const LENS: &str = "ayla-lens:";

/// Abre o Google Lens no navegador: uma página local envia a imagem da busca pela sessão dele.
#[tauri::command]
pub fn odin_abrir_lens(state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("Busca inválida".into()); }
    let imagem = state.root.join("odin").join("imagens").join(format!("{id}-lens.jpg"));
    let jpeg = fs::read(&imagem).map_err(|_| "A imagem desta busca não está mais guardada; faça a busca de novo")?;
    let (_, largura, altura) = gdk_pixbuf::Pixbuf::file_info(&imagem).ok_or("A imagem desta busca não abriu")?;
    let pagina = state.root.join("cache").join("odin-lens.html");
    fs::create_dir_all(pagina.parent().unwrap_or(&state.root)).map_err(|_| "Não foi possível preparar o envio")?;
    fs::write(&pagina, rev::pagina_lens(&jpeg, largura, altura)).map_err(|_| "Não foi possível preparar o envio")?;
    crate::core::cloud::open_url(&format!("file://{}", pagina.display()))
}

/// O Google pediu verificação ao leitor oculto: abre o Lens com a imagem desta busca numa janela
/// visível da Ayla, para a pessoa resolver. A verificação fica guardada nos cookies da Ayla e vale
/// para as próximas leituras ocultas; nada é resolvido sozinho.
#[tauri::command]
pub fn odin_lens_verificar<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: tauri::State<'_, Core>, id: String) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("Busca inválida".into()); }
    let imagem = state.root.join("odin").join("imagens").join(format!("{id}-lens.jpg"));
    let jpeg = fs::read(&imagem).map_err(|_| "A imagem desta busca não está mais guardada; faça a busca de novo")?;
    let (_, largura, altura) = gdk_pixbuf::Pixbuf::file_info(&imagem).ok_or("A imagem desta busca não abriu")?;
    let pagina = state.root.join("cache").join(format!("odin-lens-verificar-{id}.html"));
    fs::create_dir_all(pagina.parent().unwrap_or(&state.root)).map_err(|_| "Não foi possível preparar o envio")?;
    fs::write(&pagina, rev::pagina_lens(&jpeg, largura, altura)).map_err(|_| "Não foi possível preparar o envio")?;
    let url = tauri::Url::from_file_path(&pagina).map_err(|_| "Endereço inválido")?;
    tauri::WebviewWindowBuilder::new(&app, format!("{}verificar-{}", crate::core::leitor::PREFIXO, crate::core::store::id()), tauri::WebviewUrl::External(url))
        .title("Verificação do Google · Odin")
        .inner_size(1100.0, 850.0)
        .build()
        .map(|_| ())
        .map_err(|_| "Não foi possível abrir a janela".into())
}

#[tauri::command]
pub async fn odin_reversa<R: tauri::Runtime>(app: tauri::AppHandle<R>, state: tauri::State<'_, Core>, request_id: String, caminho: String, sites: Vec<String>, confirmado: bool, events: Channel<Value>) -> Result<Value, String> {
    if !confirmado { return Err("Confirme o envio da imagem no cartão".into()); }
    let sites: Vec<Site> = sites.iter().filter_map(|s| Site::de(s)).collect();
    if sites.is_empty() { return Err("Marque pelo menos um site".into()); }
    let origem = PathBuf::from(&caminho);
    if !origem.is_file() { return Err("Imagem não encontrada".into()); }
    let token = state.job(&request_id)?;
    let resultado = async {
        let relogio = o::Relogio::default();
        let (cpu0, ram0) = (o::cpu_segundos(), o::ram_mb());
        let pronta = tauri::async_runtime::spawn_blocking(move || rev::preparar(&origem)).await.map_err(|_| "A conversão parou")??;
        let preparo_ms = relogio.ms();
        let client = o::cliente()?;
        let id = novo_id("reversa");
        let dir = state.root.join("odin").join("imagens");
        fs::create_dir_all(&dir).map_err(|_| "Não foi possível guardar a miniatura")?;
        // O Lens abre no navegador, que envia esta cópia (a mesma preparada, sem metadados).
        let lens = sites.contains(&Site::Lens) && fs::write(dir.join(format!("{id}-lens.jpg")), &pronta.jpeg).is_ok();
        // Página local que envia a imagem ao Lens: aberta na janela oculta do leitor (e no navegador, em "Abrir").
        let pagina_lens = state.root.join("cache").join(format!("odin-lens-{id}.html"));
        let lens_lido = lens && fs::create_dir_all(pagina_lens.parent().unwrap_or(&state.root)).is_ok()
            && fs::write(&pagina_lens, rev::pagina_lens(&pronta.jpeg, pronta.largura, pronta.altura)).is_ok();
        let (token, events, id_lens, app, pagina_lens) = (&token, &events, &id, &app, &pagina_lens);
        let resultados: Vec<rev::Resultado> = futures_util::stream::iter(sites.clone()).map(|s| {
            let (client, pronta) = (&client, &pronta);
            async move {
                let mut r = tokio::select! { _ = token.cancelled() => rev::Resultado { site: s.id().into(), nome: s.nome().into(), estado: "erro".into(), mensagem: "interrompida".into(), ..Default::default() }, r = rev::buscar(client, s, pronta) => r };
                // Lens e Bing mostram o resultado só numa página montada em JavaScript: lida na janela oculta.
                let inicio = match s {
                    Site::Lens if r.estado == "abrir" && lens_lido => tauri::Url::from_file_path(pagina_lens).ok(),
                    Site::Bing if r.estado == "abrir" => r.abrir.as_deref().and_then(|u| tauri::Url::parse(u).ok()),
                    _ => None,
                };
                if let Some(inicio) = inicio {
                    let _ = events.send(json!({"type":"fase","texto":format!("Lendo o resultado do {}…", s.nome())}));
                    let lido = crate::core::leitor::ler(app, inicio, token).await;
                    rev::com_lidos(&mut r, lido);
                }
                if s == Site::Lens && matches!(r.estado.as_str(), "abrir" | "ok") { r.abrir = lens.then(|| format!("{LENS}{id_lens}")); }
                let _ = events.send(json!({"type":"site","resultado":r}));
                r
            }
        }).buffer_unordered(sites.len()).collect().await;
        // Resumo: provável original, o que é e quem é (lendo as páginas achadas, sem enviar a imagem).
        let _ = events.send(json!({"type":"fase","texto":"Lendo as páginas achadas…"}));
        let resumo = crate::core::odin_resumo::montar(&client, &resultados, token).await;
        let _ = events.send(json!({"type":"resumo","resumo":resumo}));
        let _ = fs::remove_file(pagina_lens);
        let _ = fs::write(dir.join(format!("{id}.jpg")), &pronta.miniatura);
        let nome = PathBuf::from(&caminho).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.ends_with(".img")).unwrap_or_else(|| "Imagem colada".into());
        let ordem: Vec<rev::Resultado> = sites.iter().filter_map(|s| resultados.iter().find(|r| r.site == s.id()).cloned()).collect();
        let total_ms = relogio.ms();
        let item = json!({"id":id,"tipo":"reversa","titulo":format!("Busca reversa · {nome}"),"criada":store::now(),"estado":if token.is_cancelled() { "interrompida" } else { "pronta" },
            "nome":nome,"miniatura":format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(&pronta.miniatura)),
            "resultados":ordem,"resumo":resumo,"medidas":{"total_ms":total_ms,"preparo_ms":preparo_ms,"resumo_ms":resumo.ms,"paginas_lidas":resumo.paginas_lidas,"kb_enviados":pronta.jpeg.len() / 1024,"sites":sites.len(),
                "cpu_s":((o::cpu_segundos() - cpu0) * 100.0).round() / 100.0,"ram_inicio_mb":ram0.round(),"ram_fim_mb":o::ram_mb().round()}});
        guardar(&state, &item)?;
        Ok::<Value, String>(item)
    }.await;
    state.finish(&request_id);
    resultado
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn musicas_antigas_ganham_o_nome_com_copia_antes() {
        let dir = std::env::temp_dir().join(format!("odin-v1-{}", store::id()));
        fs::create_dir_all(&dir).unwrap();
        let db = rusqlite::Connection::open(dir.join("odin.db")).unwrap();
        db.execute_batch("CREATE TABLE itens(id TEXT PRIMARY KEY, tipo TEXT NOT NULL, titulo TEXT NOT NULL, criada INTEGER NOT NULL, estado TEXT NOT NULL, dados TEXT NOT NULL);").unwrap();
        let por = |id: &str, tipo: &str, titulo: &str, pontos: u64| {
            let dados = json!({"id":id,"tipo":tipo,"titulo":titulo,"pergunta":"snap back to reality","resultados":[{"titulo":"Lose Yourself","artista":"Eminem","pontos":pontos,"shazam":null}]});
            db.execute("INSERT INTO itens VALUES(?1,?2,?3,1,'pronta',?4)", rusqlite::params![id, tipo, titulo, dados.to_string()]).unwrap();
        };
        por("certa", "musica", "Gravação de 0:04", 82);
        por("fraca", "musica", "Gravação de 0:08", 40);
        por("outra", "pesquisa", "Gravação de 0:04", 90);
        nomear_musicas_antigas(&db, &dir);
        let titulo = |id: &str| db.query_row("SELECT titulo, json_extract(dados,'$.titulo') FROM itens WHERE id=?1", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap();
        assert_eq!(titulo("certa"), ("Lose Yourself – Eminem".into(), "Lose Yourself – Eminem".into()));
        assert_eq!(titulo("fraca").0, "Gravação de 0:04".replace("4", "8"));
        assert_eq!(titulo("outra").0, "Gravação de 0:04");
        assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        let copia = rusqlite::Connection::open(dir.join("odin-antes-v1.db")).unwrap();
        assert_eq!(copia.query_row("SELECT titulo FROM itens WHERE id='certa'", [], |r| r.get::<_, String>(0)).unwrap(), "Gravação de 0:04");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn plano_le_o_json_sem_repetir() {
        let l = ler_plano("Claro: {\"consultas\": [\"café coado\", \"Café   Coado\", \"\", \"cafe coado temperatura\", \"pour over site:reddit.com\"]}", 3);
        assert_eq!(l, vec!["café coado", "cafe coado temperatura", "pour over site:reddit.com"]);
        assert!(ler_plano("sem json", 3).is_empty());
    }

    #[test]
    fn motores_das_rodadas_numa_linha_so() {
        let mut t = Vec::new();
        somar_motores(&mut t, vec![json!({"motor":"Bing","ok":2,"falhas":0,"itens":10,"ms_medio":100,"erro":null}), json!({"motor":"Brave","ok":0,"falhas":2,"itens":0,"ms_medio":0,"erro":"bloqueou"})]);
        somar_motores(&mut t, vec![json!({"motor":"Bing","ok":2,"falhas":1,"itens":4,"ms_medio":300,"erro":null}), json!({"motor":"Brave","ok":0,"falhas":0,"itens":0,"ms_medio":0,"erro":null})]);
        assert_eq!(t.len(), 2);
        assert_eq!((t[0]["ok"].as_u64(), t[0]["falhas"].as_u64(), t[0]["itens"].as_u64(), t[0]["ms_medio"].as_u64()), (Some(4), Some(1), Some(14), Some(200)));
        assert_eq!(t[1]["erro"], "bloqueou");
    }

    #[test]
    fn contexto_numera_as_fontes() {
        let p = Pagina { url: "https://a.com".into(), titulo: "A".into(), ..Default::default() };
        let c = contexto_das_fontes(&[(1, &p, vec!["um".into(), "dois".into()])], usize::MAX);
        assert_eq!(c, "[1] A — https://a.com\num\n…\ndois\n\n");
        assert_eq!(contexto_das_fontes(&[(3, &p, vec!["um".into(), "dois".into()])], 30), "[3] A — https://a.com\num\n\n");
    }

    #[test]
    fn recusa_em_texto_nao_vira_relatorio() {
        let p = Pagina::default();
        let fontes = [(1, &p, vec![])];
        assert!(conferir_relatorio("Desculpe, não posso ajudar com esse pedido. [1]", &fontes).is_err());
        assert!(conferir_relatorio("A página foi acessada. [9]", &fontes).is_err());
        assert!(conferir_relatorio("A página foi acessada. [1]\n\n## Lacunas\nA fonte não fornece links.", &fontes).is_ok());
    }

    #[test]
    fn cadastradas_tem_prioridade_com_espaco_para_a_busca_geral() {
        let fonte = |dominio: &str, caminho: &str| Fonte {
            dominio: dominio.into(), url: format!("https://{dominio}/{caminho}"), ..Default::default()
        };
        let fontes = [fonte("busca.net", "a"), fonte("falsoexemplo.org", "b"), fonte("sub.exemplo.org", "c"),
            fonte("exemplo.org", "d"), fonte("exemplo.org", "e")];
        let cadastrados = HashSet::from(["exemplo.org".to_string()]);
        let escolhidas = escolher_fontes(&fontes, &HashSet::new(), 3, 4, &mut Mapa::new(), &cadastrados);
        assert_eq!(escolhidas.iter().map(|f| f.dominio.as_str()).collect::<Vec<_>>(), ["sub.exemplo.org", "exemplo.org", "busca.net"]);
        let escolhidas = escolher_fontes(&fontes[2..], &HashSet::new(), 3, 4, &mut Mapa::new(), &cadastrados);
        assert_eq!(escolhidas.len(), 3);
    }

    #[test]
    fn historico_guarda_lista_e_apaga() {
        let dir = std::env::temp_dir().join(format!("odin-hist-{}", std::process::id()));
        let core = Core::open(dir.clone()).unwrap();
        let item = json!({"id":"pesquisa-1-ab","tipo":"pesquisa","titulo":"Café","criada":10,"estado":"pronta","relatorio":"x"});
        guardar(&core, &item).unwrap();
        let db = banco(&core).unwrap();
        let n: i64 = db.query_row("SELECT count(*) FROM itens", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        let dados: String = db.query_row("SELECT dados FROM itens WHERE id='pesquisa-1-ab'", [], |r| r.get(0)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&dados).unwrap()["relatorio"], "x");
        db.execute("DELETE FROM itens WHERE id=?1", ["pesquisa-1-ab"]).unwrap();
        core.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    fn canal() -> (Channel<Value>, Arc<Mutex<Vec<Value>>>) {
        let eventos = Arc::new(Mutex::new(Vec::new()));
        let guarda = eventos.clone();
        let canal = Channel::new(move |corpo| {
            if let tauri::ipc::InvokeResponseBody::Json(texto) = corpo { if let Ok(v) = serde_json::from_str::<Value>(&texto) { guarda.lock().unwrap().push(v); } }
            Ok(())
        });
        (canal, eventos)
    }

    /// Pesquisa real na internet, num perfil descartável (100% local e sem modelos: o caminho sem
    /// IA). Só uma consulta pública e fictícia. `AYLA_ODIN_NIVEL` escolhe o nível (padrão: rápida).
    #[tokio::test]
    #[ignore = "usa a internet (buscadores e páginas públicas)"]
    async fn pesquisa_real_sem_ia() {
        let dir = std::env::temp_dir().join(format!("odin-real-{}", store::id()));
        let core = Core::open(dir.clone()).unwrap();
        let (canal, eventos) = canal();
        let nivel = Nivel::de(&std::env::var("AYLA_ODIN_NIVEL").unwrap_or_else(|_| "rapida".into()));
        let pergunta = std::env::var("AYLA_ODIN_PERGUNTA").unwrap_or_else(|_| "temperatura ideal da água para café coado".into());
        let item = pesquisar(&core, &pergunta, nivel, &canal, &CancellationToken::new()).await.unwrap();
        println!("AVISOS {}", item["avisos"]);
        let fontes = item["fontes"].as_array().unwrap();
        println!("MEDIDAS {}", serde_json::to_string_pretty(&item["medidas"]).unwrap());
        println!("CONSULTAS {}", item["consultas"]);
        println!("ORIGEM {}", item["origem"]);
        for f in fontes.iter().take(60) { println!("FONTE {} {} {} {}", f["n"], f["estado"], f["url"], f["motivo"]); }
        println!("EXTRATO\n{}", item["extrato"].as_str().unwrap_or_default());
        println!("EVENTOS {}", eventos.lock().unwrap().len());
        assert_eq!(item["estado"], "pronta");
        assert!(item["extrato"].as_str().unwrap().contains("[1]"));
        core.shutdown();
        let _ = fs::remove_dir_all(dir);
    }

    /// Busca reversa real com uma imagem pública de domínio público (`AYLA_ODIN_IMAGEM`).
    #[tokio::test]
    #[ignore = "envia uma imagem de teste de domínio público aos sites de busca reversa"]
    async fn reversa_real() {
        let imagem = PathBuf::from(std::env::var("AYLA_ODIN_IMAGEM").expect("AYLA_ODIN_IMAGEM"));
        let pronta = rev::preparar(&imagem).unwrap();
        let client = o::cliente().unwrap();
        let inicio = Instant::now();
        let lista: Vec<rev::Resultado> = futures_util::future::join_all(Site::TODOS.iter().map(|s| rev::buscar(&client, *s, &pronta))).await;
        println!("TOTAL {} ms, {} KB", inicio.elapsed().as_millis(), pronta.jpeg.len() / 1024);
        for r in &lista {
            println!("SITE {} {} {} ms {} itens · {} · abrir={:?}", r.nome, r.estado, r.ms, r.itens.len(), r.mensagem, r.abrir.as_deref().map(|a| a.chars().take(90).collect::<String>()));
            for i in r.itens.iter().take(4) { println!("   - {} | {} | {:?}", i.titulo, i.url, i.semelhanca); }
        }
    }
}

/// Exporta as fontes de consulta do Odin para um JSON escolhido pela pessoa.
#[tauri::command]
pub async fn odin_fontes_exportar(app: tauri::AppHandle, state: tauri::State<'_, Core>) -> Result<Value, String> {
    let fontes = state.prefs()?.odin_sources;
    let pedido = crate::seletor::Pedido::salvar("fontes-odin.json").titulo("Exportar as fontes do Odin").filtro("JSON", &["json"]);
    let Some(destino) = crate::seletor::um(&app, pedido).await? else { return Ok(json!({"cancelled": true})) };
    fs::write(&destino, crate::core::odin_catalogos::exportar(&fontes)).map_err(|_| "Não foi possível salvar o arquivo")?;
    Ok(json!({"total": fontes.len()}))
}

/// Importa fontes de um JSON (o exportado ou só a lista): soma às atuais, sem apagar nenhuma.
#[tauri::command]
pub async fn odin_fontes_importar(app: tauri::AppHandle, state: tauri::State<'_, Core>) -> Result<Value, String> {
    let pedido = crate::seletor::Pedido::arquivo().titulo("Importar fontes do Odin").filtro("JSON", &["json"]);
    let Some(origem) = crate::seletor::um(&app, pedido).await? else { return Ok(json!({"cancelled": true})) };
    if fs::metadata(&origem).map(|m| m.len()).unwrap_or(0) > 1024 * 1024 { return Err("Arquivo grande demais para uma lista de fontes".into()); }
    let texto = fs::read_to_string(&origem).map_err(|_| "Não foi possível ler o arquivo")?;
    let store = state.preferences.lock().map_err(|_| "Configuração ocupada")?;
    let mut prefs = store.load().map_err(|_| "Não foi possível ler a configuração")?;
    let (novas, ignoradas) = crate::core::odin_catalogos::importar(&texto, &prefs.odin_sources)?;
    prefs.odin_sources.extend(novas.iter().cloned());
    store.save(&prefs).map_err(|_| "Não foi possível salvar as fontes")?;
    Ok(json!({"novas": novas.len(), "ignoradas": ignoradas, "fontes": prefs.odin_sources}))
}

// ---------------------------------------------------------------------------------------------
// Trecho em PDF (pedido do usuário, 17/12/2026)

/// Procura na web os PDFs em que o trecho aparece e diz a página (a impressa, quando dá).
#[tauri::command]
pub async fn odin_trecho_pdf(state: tauri::State<'_, Core>, request_id: String, trecho: String, events: Channel<Value>) -> Result<Value, String> {
    use crate::core::odin_pdf as p;
    let trecho = trecho.split_whitespace().collect::<Vec<_>>().join(" ");
    if trecho.chars().count() > p::MAX_TRECHO { return Err("Escreva até 2.000 caracteres".into()); }
    if p::normalizar(&trecho).split(' ').filter(|w| w.chars().count() >= 3).count() < 3 { return Err("Escreva um trecho com pelo menos três palavras".into()); }
    let token = state.job(&request_id)?;
    let r = trecho_pdf(&state, &trecho, &events, &token).await;
    state.finish(&request_id);
    r
}

/// Baixa um PDF público (até 20 MB) e confere pelo conteúdo que é mesmo PDF.
async fn baixar_pdf(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let mut r = client.get(url).timeout(Duration::from_secs(25)).send().await.map_err(|_| "não respondeu".to_string())?;
    if !r.status().is_success() { return Err(format!("respondeu {}", r.status().as_u16())); }
    let mut bytes = Vec::new();
    while let Some(parte) = r.chunk().await.map_err(|_| "parou de responder".to_string())? {
        bytes.extend_from_slice(&parte);
        if bytes.len() > 20 * 1024 * 1024 { return Err("PDF grande demais".into()); }
    }
    if !bytes.iter().take(1024).collect::<Vec<_>>().windows(4).any(|w| w == [&b'%', &b'P', &b'D', &b'F']) { return Err("não é um PDF".into()); }
    Ok(bytes)
}

async fn trecho_pdf(state: &Core, trecho: &str, events: &Channel<Value>, token: &CancellationToken) -> Result<Value, String> {
    use crate::core::odin_pdf as p;
    let inicio = Instant::now();
    let client = o::cliente()?;
    let chave = state.vault_get(Motor::CHAVE_BRAVE).filter(|_| std::env::var("AYLA_SEM_BRAVE").is_err());
    let consultas = p::consultas(trecho);
    let _ = events.send(json!({"type":"consultas","lista":consultas}));
    let _ = events.send(json!({"type":"fase","texto":"Procurando PDFs com o trecho…"}));
    let motores: Vec<Motor> = Motor::WEB.into_iter().chain(chave.as_ref().map(|_| Motor::BraveApi)).collect();
    let tarefas: Vec<(Motor, String)> = consultas.iter().flat_map(|c| motores.iter().map(move |m| (*m, c.clone()))).collect();
    let respostas: Vec<Vec<Achado>> = futures_util::stream::iter(tarefas).map(|(m, c)| {
        let (client, chave) = (&client, chave.as_deref());
        async move { o::buscar(client, m, &c, chave).await.map(|(itens, _)| itens).unwrap_or_default() }
    }).buffer_unordered(8).take_until(token.cancelled()).collect().await;
    // Candidatos: PDFs, sem repetir, primeiro os mais bem colocados nos buscadores.
    let mut vistos = HashSet::new();
    let mut candidatos: Vec<Achado> = respostas.into_iter().flatten().filter(|a| p::parece_pdf(&a.url)).collect();
    candidatos.sort_by_key(|a| a.posicao);
    candidatos.retain(|a| vistos.insert(o::sem_rastreio(&a.url)));
    candidatos.truncate(p::MAX_PDFS);
    let total = candidatos.len();
    let _ = events.send(json!({"type":"fase","texto":if total == 0 { "Nenhum PDF encontrado".to_string() } else { format!("Lendo {total} PDFs…") }}));
    let lidos = AtomicUsize::new(0);
    let feitos: Vec<(Achado, Result<Option<(p::Encontro, Option<i64>)>, String>)> = futures_util::stream::iter(candidatos).map(|achado| {
        let (client, lidos) = (&client, &lidos);
        async move {
            let r = async {
                let bytes = baixar_pdf(client, &achado.url).await?;
                let paginas = tokio::task::spawn_blocking(move || std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(&bytes)))
                    .await.ok().and_then(|r| r.ok()).and_then(|r| r.ok()).ok_or("não deu para ler o PDF")?;
                if paginas.iter().all(|t| t.trim().is_empty()) { return Err("PDF sem texto (só imagem)".to_string()); }
                let impressa = crate::core::trechos::deslocamento(&paginas);
                Ok(p::localizar(&paginas, trecho).map(|e| { let i = impressa.map(|d| e.pagina as i64 + d).filter(|n| *n > 0); (e, i) }))
            }.await;
            let n = lidos.fetch_add(1, Ordering::Relaxed) + 1;
            let _ = events.send(json!({"type":"lido","n":n,"total":total}));
            (achado, r)
        }
    }).buffer_unordered(p::PARALELO).take_until(token.cancelled()).collect().await;
    let mut resultados: Vec<Value> = Vec::new();
    let mut falhas: Vec<Value> = Vec::new();
    for (achado, r) in feitos {
        match r {
            Ok(Some((e, impressa))) => resultados.push(json!({"url":achado.url,"titulo":achado.titulo,"pagina":e.pagina,"impressa":impressa,"exato":e.exato,"cobertura":e.cobertura,"contexto":e.contexto})),
            Ok(None) => falhas.push(json!({"url":achado.url,"motivo":"o trecho não aparece"})),
            Err(motivo) => falhas.push(json!({"url":achado.url,"motivo":motivo})),
        }
    }
    resultados.sort_by(|a, b| b["exato"].as_bool().cmp(&a["exato"].as_bool()).then(b["cobertura"].as_f64().unwrap_or(0.0).total_cmp(&a["cobertura"].as_f64().unwrap_or(0.0))));
    let interrompida = token.is_cancelled();
    let item = json!({"id":novo_id("pdf"),"tipo":"pdf","titulo":titulo_de(trecho),"criada":store::now(),
        "estado":if interrompida { "interrompida" } else if resultados.is_empty() { "sem_relatorio" } else { "pronta" },
        "pergunta":trecho,"consultas":consultas,"resultados":resultados,"falhas":falhas,"lidos":total,"medidas":{"total_ms":inicio.elapsed().as_millis() as u64}});
    guardar(state, &item)?;
    let _ = events.send(json!({"type":"fase","texto":"Pronto"}));
    Ok(item)
}

#[cfg(test)]
mod trecho_pdf_real {
    use super::*;
    /// Fluxo inteiro com a web (fora da bateria): `AYLA_SEM_BRAVE=1 AYLA_TRECHO="…" cargo test --lib trecho_em_pdf_na_web -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "usa a web"]
    async fn trecho_em_pdf_na_web() {
        let root = std::env::temp_dir().join(format!("ayla-trecho-pdf-{}", store::id()));
        let core = Core::open(root.clone()).unwrap();
        let trecho = std::env::var("AYLA_TRECHO").unwrap();
        let client = o::cliente().unwrap();
        // Um PDF conhecido: baixar, ler por páginas e localizar, sem depender dos buscadores.
        if let Ok(url) = std::env::var("AYLA_PDF_URL") {
            let t = Instant::now();
            let bytes = baixar_pdf(&client, &url).await.unwrap();
            let paginas = pdf_extract::extract_text_from_mem_by_pages(&bytes).unwrap();
            let e = crate::core::odin_pdf::localizar(&paginas, &trecho);
            eprintln!("PDF {} KB, {} páginas, deslocamento {:?}, {:?} ms → {:?}", bytes.len() / 1024, paginas.len(), crate::core::trechos::deslocamento(&paginas), t.elapsed().as_millis(), e.map(|e| (e.pagina, e.exato, e.cobertura, e.contexto.chars().take(160).collect::<String>())));
            return;
        }
        for c in crate::core::odin_pdf::consultas(&trecho) {
            for m in Motor::WEB {
                match o::buscar(&client, m, &c, None).await {
                    Ok((itens, _)) => eprintln!("{m:?} [{c}] → {} itens: {:?}", itens.len(), itens.iter().take(4).map(|a| a.url.clone()).collect::<Vec<_>>()),
                    Err(e) => eprintln!("{m:?} [{c}] → erro {e}"),
                }
            }
        }
        let item = trecho_pdf(&core, &trecho, &Channel::new(|_| Ok(())), &CancellationToken::new()).await.unwrap();
        eprintln!("{} PDFs lidos em {} ms", item["lidos"], item["medidas"]["total_ms"]);
        for r in item["resultados"].as_array().unwrap() { eprintln!("ACHOU {} p.{} (impressa {}) exato={} cob={:.2}\n   {}", r["url"], r["pagina"], r["impressa"], r["exato"], r["cobertura"].as_f64().unwrap(), r["contexto"].as_str().unwrap().chars().take(200).collect::<String>()); }
        for f in item["falhas"].as_array().unwrap() { eprintln!("falha {} — {}", f["url"], f["motivo"]); }
        drop(core);
        let _ = fs::remove_dir_all(root);
    }
}
