use super::files::Kind;
use super::memory::{self, Fact, Privacy, Turn};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn id() -> String {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{:x}-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct ProjectSource {
    #[serde(default)]
    pub id: String,
    pub kind: String,
    pub root: String,
    pub path: String,
    pub name: String,
    /// De onde vem a raiz (computador, cofre, projeto), só para a lista de escolha; não é salvo.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
}

pub struct Store {
    conn: Connection,
}

#[derive(Clone, Debug, Serialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub cloud_consent: bool,
    pub project_id: Option<String>,
    /// Tem resposta privada (de uma extensão local): a lateral mostra o ícone de sensível.
    #[serde(default)]
    pub private: bool,
    /// Marcada como não lida (pela pessoa, ou por uma resposta que terminou com ela em outra
    /// conversa): a lateral destaca até ela abrir a conversa.
    #[serde(default)]
    pub unread: bool,
}
/// Espaço focado em algo específico, com conversas e memórias próprias.
#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// "Sobre o projeto": entra no contexto das respostas locais do projeto.
    pub description: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub conversations: i64,
    pub memories: i64,
    /// Pasta do projeto em `athena/Projetos/` (no repositório da Athena).
    pub folder: Option<String>,
    /// Ícone do Lucide (nome), do pacote de recursos da Iris.
    pub icon: Option<String>,
    /// Cor de fundo: `None` automática, "none" sem cor, ou "#rrggbb".
    pub color: Option<String>,
}
/// Quais memórias uma operação enxerga: as do projeto, opcionalmente as gerais e, na conversa
/// geral que se lembra de tudo, as de todos os projetos.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub project: Option<&'a str>,
    pub include_general: bool,
    pub all_projects: bool,
}
impl<'a> Scope<'a> {
    /// O projeto vê as memórias dele e as gerais; a conversa geral, só as gerais.
    pub fn visible(project: Option<&'a str>) -> Self {
        Self { project, include_general: true, all_projects: false }
    }
    /// Respostas neste computador (decisão do usuário, 16/12/2026): fora de um projeto, a Ayla se
    /// lembra também do que é de cada projeto (marcado com o nome dele); dentro de um projeto,
    /// as memórias de outro projeto não entram, para não misturar assuntos.
    pub fn recall(project: Option<&'a str>) -> Self {
        Self { project, include_general: true, all_projects: project.is_none() }
    }
    /// Extração e painel: só o escopo exato; o que se aprende no projeto fica nele.
    pub fn exact(project: Option<&'a str>) -> Self {
        Self { project, include_general: false, all_projects: false }
    }
}
/// Lembrete agendado.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Reminder {
    pub id: String,
    pub text: String,
    /// Próxima vez, em segundos Unix.
    pub due: i64,
    pub repeat: String,
    pub conversation_id: Option<String>,
    /// Início da série (primeira ocorrência), em segundos Unix.
    pub start: i64,
    pub all_day: bool,
    /// Avisa por notificação (é um lembrete); sem aviso, é só um evento do calendário.
    pub notify: bool,
    /// Único que já avisou: continua no calendário, sem novo aviso.
    pub fired: bool,
    /// Antecedências dos avisos, em minutos (0 = na hora). Vazio quando não avisa.
    pub alerts: Vec<i64>,
    /// Quantos dias cada ocorrência ocupa (1 = um dia; mais, um período de dia todo).
    pub days: i64,
    /// Período livre (folga, férias, descanso): pinta os dias no calendário.
    pub free: bool,
    /// Urgente: cada aviso abre um modal grande na tela, que volta a cada início até o Feito.
    pub urgent: bool,
}
/// Trecho de um arquivo guardado (Iris).
#[derive(Clone, Debug, Serialize)]
pub struct Chunk {
    pub id: i64,
    pub file_id: String,
    pub file_name: String,
    pub page: Option<u32>,
    pub text: String,
}
/// `?n,?n+1,…` para uma lista `IN` com `count` valores a partir do parâmetro `first`.
fn in_list(count: usize, first: usize) -> String {
    (first..first + count).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",")
}
const SCHEMA: u32 = 22;
/// Tipos de memória que pertencem ao trabalho de um projeto (os demais são pessoais).
const MEMORIAS_DO_PROJETO: &str = "'trabalho','projeto','objetivo'";
const FACT_COLUMNS: &str = "id,content,kind,privacy,origin,conversation_id,created_at,updated_at,project_id";
const SCOPE_FILTER: &str = "(project_id IS ?S1 OR (?S2 AND project_id IS NULL) OR (?S3 AND project_id IS NOT NULL))";
/// Título de uma conversa encontrada fora do escopo atual: marcado com o projeto dela.
const TITULO_NO_ESCOPO: &str = "CASE WHEN c.project_id IS NULL OR c.project_id IS ?S1 THEN c.title ELSE 'Projeto ' || p.name || ' › ' || c.title END";
fn scoped(sql: &str) -> String {
    sql.replace("{scope}", SCOPE_FILTER)
}
#[derive(Clone, Debug, Serialize)]
pub struct Message {
    pub id: i64,
    pub role: String,
    pub content: String,
    pub complete: bool,
    pub origin: Option<String>,
    /// Imagens encontradas e fontes da resposta (`{"images": …, "sources": […]}`).
    pub extras: Option<serde_json::Value>,
    /// Arquivos enviados com esta mensagem.
    pub attachments: Vec<FileInfo>,
    /// Versões desta mensagem (ela e as irmãs, em ordem), para alternar entre elas.
    pub versions: Vec<i64>,
}

/// Onde entra o próximo turno: depois de `parent` (o pai da pergunta). `user`: pergunta já
/// gravada que ganha outra resposta (gerar de novo). `files_from`: mensagem cujos anexos a
/// pergunta nova reaproveita (editar).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    pub parent: Option<i64>,
    pub user: Option<i64>,
    pub files_from: Option<i64>,
}

/// Caminho de uma mensagem até a primeira da conversa (recursivo pelo `parent_id`).
const PATH_CTE: &str = "WITH RECURSIVE path(id) AS (SELECT ?2 UNION ALL SELECT m.parent_id FROM messages m JOIN path ON m.id=path.id WHERE m.parent_id IS NOT NULL)";
/// Uma mensagem anterior da conversa, como a nuvem a veria (ver `history_turns`).
#[derive(Clone, Debug)]
pub struct HistoryTurn { pub role: String, pub content: String, pub origin: Option<String>, pub extras: Option<String>, pub files: bool }
/// Arquivo guardado pela Ayla (cópia em `files/<id>/`).
#[derive(Clone, Debug, Serialize)]
pub struct FileInfo {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub bytes: i64,
    pub created_at: i64,
    pub conversation_id: Option<String>,
    pub project_id: Option<String>,
    pub message_id: Option<i64>,
    /// Caminho relativo à pasta de dados.
    #[serde(skip)]
    pub path: String,
    #[serde(skip)]
    pub extracted: Option<String>,
}
const FILE_COLUMNS: &str = "id,name,kind,bytes,created_at,conversation_id,project_id,message_id,path,extracted";

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if !path.exists() {
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(path)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        }
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if version == 0 {
            let tx = conn.transaction()?;
            tx.execute_batch("CREATE TABLE conversations(id TEXT PRIMARY KEY, title TEXT NOT NULL, cloud_consent INTEGER NOT NULL DEFAULT 0);
                CREATE TABLE messages(id INTEGER PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, role TEXT NOT NULL, content TEXT NOT NULL, complete INTEGER NOT NULL);
                CREATE INDEX messages_conversation ON messages(conversation_id,id);
                CREATE TABLE models(id TEXT PRIMARY KEY, definition TEXT NOT NULL);
                CREATE TABLE metrics(id INTEGER PRIMARY KEY, model_id TEXT NOT NULL, first_token_ms INTEGER, duration_ms INTEGER NOT NULL, tokens INTEGER NOT NULL, cancelled INTEGER NOT NULL);
                CREATE TABLE memories(id TEXT PRIMARY KEY, content TEXT NOT NULL, model_id TEXT NOT NULL, vector TEXT NOT NULL);
                PRAGMA user_version=1;")?;
            tx.commit()?;
        }
        if (1..SCHEMA).contains(&version) {
            // Backup consistente antes de alterar um banco com dados do usuário.
            let backups = path.parent().unwrap_or(Path::new(".")).join("backups");
            std::fs::create_dir_all(&backups)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            Self { conn }.backup(&backups.join(format!("ayla-antes-v{SCHEMA}-{}.db", id())))?;
            conn = Connection::open(path)?;
            conn.busy_timeout(std::time::Duration::from_secs(5))?;
            conn.pragma_update(None, "foreign_keys", "ON")?;
        }
        if version <= 1 {
            Self::migrate_v2(&mut conn)?;
        }
        if version <= 2 {
            Self::migrate_v3(&mut conn)?;
        }
        if version <= 3 {
            Self::migrate_v4(&mut conn)?;
        }
        if version <= 4 {
            Self::migrate_v5(&mut conn)?;
        }
        if version <= 5 {
            Self::migrate_v6(&mut conn)?;
        }
        if version <= 6 {
            Self::migrate_v7(&mut conn)?;
        }
        if version <= 7 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE messages ADD COLUMN origin TEXT; PRAGMA user_version=8;")?;
            tx.commit()?;
        }
        // v9: imagens encontradas e fontes da resposta (JSON), para reaparecerem ao reabrir a conversa.
        if version <= 8 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE messages ADD COLUMN extras TEXT; PRAGMA user_version=9;")?;
            tx.commit()?;
        }
        // v10: leitura do prompt e geração medidas separadamente (tempos informados pelo llama.cpp).
        if version <= 9 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE metrics ADD COLUMN prompt_tokens INTEGER; ALTER TABLE metrics ADD COLUMN cache_tokens INTEGER;
                ALTER TABLE metrics ADD COLUMN prompt_ms REAL; ALTER TABLE metrics ADD COLUMN decode_tokens INTEGER;
                ALTER TABLE metrics ADD COLUMN decode_ms REAL; PRAGMA user_version=10;")?;
            tx.commit()?;
        }
        // v11: calendário da Athena. Lembretes viram itens do calendário: início da série (`start`),
        // dia todo, aviso opcional (`notify`) e `fired` para o único que já avisou (fica no
        // calendário em vez de sair da tabela). `due` continua sendo o próximo aviso.
        if version <= 10 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE reminders ADD COLUMN start INTEGER; ALTER TABLE reminders ADD COLUMN all_day INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE reminders ADD COLUMN notify INTEGER NOT NULL DEFAULT 1; ALTER TABLE reminders ADD COLUMN fired INTEGER NOT NULL DEFAULT 0;
                UPDATE reminders SET start=due; PRAGMA user_version=11;")?;
            tx.commit()?;
        }
        // v12: vários avisos por item (antecedência em minutos; 0 = na hora), em JSON.
        if version <= 11 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE reminders ADD COLUMN alerts TEXT;
                UPDATE reminders SET alerts=CASE notify WHEN 1 THEN '[0]' ELSE '[]' END; PRAGMA user_version=12;")?;
            tx.commit()?;
        }
        // v13: versões de mensagens (editar e gerar de novo). Cada mensagem aponta para a anterior
        // do caminho (`parent_id`) e a conversa guarda a última do caminho mostrado (`leaf_id`; sem
        // ela, a mais recente). `files_from`: mensagem cujos anexos a versão editada reaproveita.
        // As conversas antigas viram um caminho só, na ordem em que foram gravadas.
        if version <= 12 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE messages ADD COLUMN parent_id INTEGER;
                ALTER TABLE messages ADD COLUMN files_from INTEGER;
                ALTER TABLE conversations ADD COLUMN leaf_id INTEGER;
                UPDATE messages SET parent_id=(SELECT MAX(p.id) FROM messages p WHERE p.conversation_id=messages.conversation_id AND p.id<messages.id);
                CREATE INDEX messages_parent ON messages(conversation_id,parent_id);
                PRAGMA user_version=13;")?;
            tx.commit()?;
        }
        if version < 14 {
            let tx = conn.transaction()?;
            tx.execute_batch("CREATE TABLE IF NOT EXISTS project_sources(
                id TEXT PRIMARY KEY, project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                kind TEXT NOT NULL, root TEXT NOT NULL, path TEXT NOT NULL, name TEXT NOT NULL,
                UNIQUE(project,kind,root,path)); PRAGMA user_version=14;")?;
            tx.commit()?;
        }
        // v15: projeto como pasta no repositório da Athena (`folder`, em `athena/Projetos/`), com
        // ícone do Lucide (`icon`, pelo nome) e cor de fundo (`color`: NULL automática, "none" ou #rrggbb).
        if version < 15 {
            let tx = conn.transaction()?;
            tx.execute_batch("ALTER TABLE projects ADD COLUMN folder TEXT;
                ALTER TABLE projects ADD COLUMN icon TEXT;
                ALTER TABLE projects ADD COLUMN color TEXT;
                PRAGMA user_version=15;")?;
            tx.commit()?;
        }
        // v16: título dado pela pessoa (renomear): editar a primeira mensagem não o troca.
        if version < 16 {
            let tx = conn.transaction()?;
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversations') WHERE name='title_manual')", [], |r| r.get(0))?;
            if !exists { tx.execute_batch("ALTER TABLE conversations ADD COLUMN title_manual INTEGER NOT NULL DEFAULT 0;")?; }
            tx.execute_batch("PRAGMA user_version=16;")?;
            tx.commit()?;
        }
        // v17: itens de vários dias (`days`, a partir do início) e período livre (`free`: folga, férias).
        if version < 17 {
            let tx = conn.transaction()?;
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('reminders') WHERE name='days')", [], |r| r.get(0))?;
            if !exists { tx.execute_batch("ALTER TABLE reminders ADD COLUMN days INTEGER NOT NULL DEFAULT 1; ALTER TABLE reminders ADD COLUMN free INTEGER NOT NULL DEFAULT 0;")?; }
            tx.execute_batch("PRAGMA user_version=17;")?;
            tx.commit()?;
        }
        // v18: anexos por referência. Uma mensagem aponta para arquivos (`message_files`); a mesma
        // imagem pode estar em várias mensagens sem cópia. `files.message_id` fica como a mensagem
        // dona (a que trouxe o arquivo). Registro com caminho absoluto: arquivo levado para uma
        // pasta do sistema (a Iris mostra como "Sistema"; o anexo continua abrindo).
        if version < 18 {
            let tx = conn.transaction()?;
            tx.execute_batch("CREATE TABLE IF NOT EXISTS message_files(message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE, PRIMARY KEY(message_id,file_id));
                CREATE INDEX IF NOT EXISTS message_files_file ON message_files(file_id);
                INSERT OR IGNORE INTO message_files(message_id,file_id) SELECT message_id,id FROM files WHERE message_id IS NOT NULL;
                CREATE INDEX IF NOT EXISTS files_sha ON files(sha256);
                PRAGMA user_version=18;")?;
            tx.commit()?;
        }
        // v19: conversa marcada como não lida.
        if version < 19 {
            let tx = conn.transaction()?;
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversations') WHERE name='unread')", [], |r| r.get(0))?;
            if !exists { tx.execute_batch("ALTER TABLE conversations ADD COLUMN unread INTEGER NOT NULL DEFAULT 0;")?; }
            tx.execute_batch("PRAGMA user_version=19;")?;
            tx.commit()?;
        }
        // v20: resumo local de cada conversa (memória entre conversas), com vetor por modelo.
        if version < 20 {
            let tx = conn.transaction()?;
            tx.execute_batch("CREATE TABLE IF NOT EXISTS conversation_summaries(conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
                    summary TEXT NOT NULL, cursor INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS summary_vectors(conversation_id TEXT NOT NULL REFERENCES conversation_summaries(conversation_id) ON DELETE CASCADE,
                    model_id TEXT NOT NULL, vector BLOB NOT NULL, PRIMARY KEY(conversation_id, model_id));
                PRAGMA user_version=20;")?;
            tx.commit()?;
        }
        // v21: índice de palavras de todo o histórico de mensagens, para lembrar conversas antigas
        // que não têm resumo (decisão do usuário, 12/12/2026: "daqui a 6 meses ela deve lembrar").
        if version < 21 {
            let tx = conn.transaction()?;
            tx.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(content, content='messages', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
                CREATE TRIGGER IF NOT EXISTS messages_fts_ai AFTER INSERT ON messages BEGIN INSERT INTO messages_fts(rowid,content) VALUES(new.id,new.content); END;
                CREATE TRIGGER IF NOT EXISTS messages_fts_ad AFTER DELETE ON messages BEGIN INSERT INTO messages_fts(messages_fts,rowid,content) VALUES('delete',old.id,old.content); END;
                CREATE TRIGGER IF NOT EXISTS messages_fts_au AFTER UPDATE OF content ON messages BEGIN INSERT INTO messages_fts(messages_fts,rowid,content) VALUES('delete',old.id,old.content); INSERT INTO messages_fts(rowid,content) VALUES(new.id,new.content); END;
                INSERT INTO messages_fts(messages_fts) VALUES('rebuild');
                PRAGMA user_version=21;")?;
            tx.commit()?;
        }
        // v22: lembrete urgente (pedido do usuário, 21/12/2026): modal grande na tela até marcar Feito.
        // `urgent_pending` é a ocorrência que avisou e ainda espera o Feito; `urgent_snooze`, quando
        // o modal volta depois de adiado.
        if version < 22 {
            let tx = conn.transaction()?;
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('reminders') WHERE name='urgent')", [], |r| r.get(0))?;
            if !exists { tx.execute_batch("ALTER TABLE reminders ADD COLUMN urgent INTEGER NOT NULL DEFAULT 0; ALTER TABLE reminders ADD COLUMN urgent_pending INTEGER; ALTER TABLE reminders ADD COLUMN urgent_snooze INTEGER;")?; }
            tx.execute_batch("PRAGMA user_version=22;")?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }
    /// v7 (Athena): índice das notas Markdown. O arquivo continua sendo a fonte de verdade; o
    /// índice guarda trechos (FTS5 e vetores) e a data/tamanho para reindexar só o que mudou.
    /// `note` é o caminho absoluto, então trocar de pasta não mistura notas.
    fn migrate_v7(conn: &mut Connection) -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        tx.execute_batch("CREATE TABLE note_index(note TEXT PRIMARY KEY, modified INTEGER NOT NULL, bytes INTEGER NOT NULL);
            CREATE TABLE note_chunks(id INTEGER PRIMARY KEY, note TEXT NOT NULL REFERENCES note_index(note) ON DELETE CASCADE, ord INTEGER NOT NULL, text TEXT NOT NULL);
            CREATE INDEX note_chunks_note ON note_chunks(note, ord);
            CREATE VIRTUAL TABLE note_chunks_fts USING fts5(text, content='note_chunks', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
            CREATE TRIGGER note_chunks_ai AFTER INSERT ON note_chunks BEGIN INSERT INTO note_chunks_fts(rowid,text) VALUES(new.id,new.text); END;
            CREATE TRIGGER note_chunks_ad AFTER DELETE ON note_chunks BEGIN INSERT INTO note_chunks_fts(note_chunks_fts,rowid,text) VALUES('delete',old.id,old.text); END;
            CREATE TABLE note_vectors(chunk_id INTEGER NOT NULL REFERENCES note_chunks(id) ON DELETE CASCADE, model_id TEXT NOT NULL, vector BLOB NOT NULL, PRIMARY KEY(chunk_id, model_id));
            PRAGMA user_version=7;")?;
        tx.commit()
    }
    /// v6: lembretes. `due` em segundos Unix; `repeat` none/daily/weekly/monthly. Um lembrete
    /// sem repetição sai da tabela depois de avisar; os repetidos avançam para a próxima vez.
    fn migrate_v6(conn: &mut Connection) -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        tx.execute_batch("CREATE TABLE reminders(id TEXT PRIMARY KEY, text TEXT NOT NULL, due INTEGER NOT NULL, repeat TEXT NOT NULL,
                created_at INTEGER NOT NULL, conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL);
            CREATE INDEX reminders_due ON reminders(due);
            PRAGMA user_version=6;")?;
        tx.commit()
    }
    /// v5 (Iris): trechos dos arquivos guardados, com índice FTS5 e vetores por modelo, para
    /// responder com o que está nos arquivos do projeto e da conversa. `file_index` marca o que
    /// já foi dividido (inclusive arquivos sem texto). Apagar o arquivo apaga os trechos.
    fn migrate_v5(conn: &mut Connection) -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        tx.execute_batch("CREATE TABLE file_chunks(id INTEGER PRIMARY KEY, file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE, ord INTEGER NOT NULL, page INTEGER, text TEXT NOT NULL);
            CREATE INDEX file_chunks_file ON file_chunks(file_id, ord);
            CREATE VIRTUAL TABLE file_chunks_fts USING fts5(text, content='file_chunks', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
            CREATE TRIGGER file_chunks_ai AFTER INSERT ON file_chunks BEGIN INSERT INTO file_chunks_fts(rowid,text) VALUES(new.id,new.text); END;
            CREATE TRIGGER file_chunks_ad AFTER DELETE ON file_chunks BEGIN INSERT INTO file_chunks_fts(file_chunks_fts,rowid,text) VALUES('delete',old.id,old.text); END;
            CREATE TABLE chunk_vectors(chunk_id INTEGER NOT NULL REFERENCES file_chunks(id) ON DELETE CASCADE, model_id TEXT NOT NULL, vector BLOB NOT NULL, PRIMARY KEY(chunk_id, model_id));
            CREATE TABLE file_index(file_id TEXT PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE, chunks INTEGER NOT NULL);
            PRAGMA user_version=5;")?;
        tx.commit()
    }
    /// v4: arquivos inseridos (cópias guardadas pela Ayla), ligados à conversa, ao
    /// projeto e à mensagem em que foram enviados; texto extraído fica em cache.
    /// `kept` marca o que já foi enviado ou adicionado em Arquivos; o resto é um
    /// anexo ainda na caixa de mensagem, descartado se nunca for enviado.
    fn migrate_v4(conn: &mut Connection) -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        tx.execute_batch("CREATE TABLE files(id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL,
                conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE, project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
                message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL, path TEXT NOT NULL, extracted TEXT, sha256 TEXT NOT NULL,
                kept INTEGER NOT NULL DEFAULT 0);
            CREATE INDEX files_conversation ON files(conversation_id);
            CREATE INDEX files_project ON files(project_id);
            CREATE INDEX files_message ON files(message_id);
            PRAGMA user_version=4;")?;
        tx.commit()
    }
    /// v3: projetos. Conversas e memórias ganham um projeto opcional; sem projeto,
    /// continuam gerais. Apagar um projeto apaga suas conversas e memórias.
    fn migrate_v3(conn: &mut Connection) -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        tx.execute_batch("CREATE TABLE projects(id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
            ALTER TABLE conversations ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE CASCADE;
            ALTER TABLE facts ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE CASCADE;
            CREATE INDEX conversations_project ON conversations(project_id);
            CREATE INDEX facts_project ON facts(project_id);
            PRAGMA user_version=3;")?;
        tx.commit()
    }
    /// v2: memória longa (fatos, vetores binários por modelo, índice FTS5) e
    /// cursor de extração por conversa. Notas antigas viram fatos manuais.
    fn migrate_v2(conn: &mut Connection) -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        tx.execute_batch("CREATE TABLE facts(id TEXT PRIMARY KEY, content TEXT NOT NULL, kind TEXT NOT NULL, privacy TEXT NOT NULL, origin TEXT NOT NULL, conversation_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
            CREATE INDEX facts_conversation ON facts(conversation_id);
            CREATE TABLE fact_vectors(fact_id TEXT NOT NULL REFERENCES facts(id) ON DELETE CASCADE, model_id TEXT NOT NULL, vector BLOB NOT NULL, PRIMARY KEY(fact_id, model_id));
            CREATE VIRTUAL TABLE facts_fts USING fts5(content, content='facts', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
            CREATE TRIGGER facts_ai AFTER INSERT ON facts BEGIN INSERT INTO facts_fts(rowid,content) VALUES(new.rowid,new.content); END;
            CREATE TRIGGER facts_ad AFTER DELETE ON facts BEGIN INSERT INTO facts_fts(facts_fts,rowid,content) VALUES('delete',old.rowid,old.content); END;
            CREATE TRIGGER facts_au AFTER UPDATE OF content ON facts BEGIN INSERT INTO facts_fts(facts_fts,rowid,content) VALUES('delete',old.rowid,old.content); INSERT INTO facts_fts(rowid,content) VALUES(new.rowid,new.content); END;
            ALTER TABLE conversations ADD COLUMN memory_cursor INTEGER NOT NULL DEFAULT 0;")?;
        let now = now();
        // Vetores antigos foram gerados sem os prefixos de busca; o worker de memória
        // recalcula todos com o modelo atual (backfill), mantendo o texto original.
        tx.execute(
            "INSERT INTO facts SELECT id,content,'nota','uncertain','manual',NULL,?1,?1 FROM memories ORDER BY rowid",
            [now],
        )?;
        // Conversas anteriores não são reprocessadas: memória automática vale daqui em diante.
        tx.execute_batch("UPDATE conversations SET memory_cursor=COALESCE((SELECT MAX(id) FROM messages WHERE conversation_id=conversations.id),0); PRAGMA user_version=2;")?;
        tx.commit()
    }
    pub fn create_conversation(&self, title: &str, project: Option<&str>) -> rusqlite::Result<Conversation> {
        let conversation = Conversation {
            id: id(),
            title: title.chars().take(120).collect(),
            cloud_consent: false,
            project_id: project.map(Into::into),
            private: false,
            unread: false,
        };
        self.conn.execute(
            "INSERT INTO conversations(id,title,project_id) VALUES(?1,?2,?3)",
            params![conversation.id, conversation.title, conversation.project_id],
        )?;
        Ok(conversation)
    }
    /// Conversas de um projeto, ou as gerais quando `project` é `None`.
    pub fn conversations(&self, project: Option<&str>) -> rusqlite::Result<Vec<Conversation>> {
        self.conn
            // Modificada mais recente primeiro: a última mensagem (ids crescem com o tempo); as
            // recém-criadas, ainda sem mensagens, ficam no topo.
            .prepare("SELECT c.id,c.title,c.cloud_consent,c.project_id,EXISTS(SELECT 1 FROM messages p WHERE p.conversation_id=c.id AND p.origin='privado'),c.unread FROM conversations c WHERE c.project_id IS ?1
                ORDER BY (SELECT MAX(id) FROM messages WHERE conversation_id=c.id) IS NOT NULL, (SELECT MAX(id) FROM messages WHERE conversation_id=c.id) DESC, c.rowid DESC")?
            .query_map([project], |r| {
                Ok(Conversation {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    cloud_consent: r.get(2)?,
                    project_id: r.get(3)?,
                    private: r.get(4)?,
                    unread: r.get(5)?,
                })
            })?
            .collect()
    }
    /// Título escolhido pela pessoa (1 a 120 caracteres).
    /// Marca (ou desmarca) a conversa como não lida.
    pub fn set_unread(&self, id: &str, unread: bool) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE conversations SET unread=?2 WHERE id=?1", params![id, unread])? > 0)
    }
    /// Move a conversa para um projeto (ou para o geral, com `None`). As memórias criadas nela
    /// (não as salvas à mão) seguem pelo tipo: trabalho, projeto e objetivo vão junto; as pessoais
    /// ficam no geral, para valer em todas as conversas (decisão do usuário, 21/12/2026). Os
    /// anexos da conversa acompanham. Devolve `false` se a conversa não existe.
    pub fn move_conversation(&self, id: &str, project: Option<&str>) -> rusqlite::Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.execute("UPDATE conversations SET project_id=?2 WHERE id=?1", params![id, project])? == 0 {
            return Ok(false);
        }
        tx.execute(&format!("UPDATE facts SET project_id=CASE WHEN kind IN ({MEMORIAS_DO_PROJETO}) THEN ?2 END WHERE conversation_id=?1 AND origin<>'manual'"), params![id, project])?;
        tx.execute("UPDATE files SET project_id=?2 WHERE conversation_id=?1", params![id, project])?;
        tx.commit()?;
        Ok(true)
    }
    pub fn rename_conversation(&self, id: &str, title: &str) -> rusqlite::Result<bool> {
        let title: String = title.trim().chars().take(120).collect();
        Ok(self.conn.execute("UPDATE conversations SET title=?2, title_manual=1 WHERE id=?1", params![id, title])? == 1)
    }
    /// Apaga a conversa, as mensagens e os arquivos dela; devolve os caminhos das cópias
    /// para apagar do disco. Memórias aprendidas nela ficam (sem o vínculo com a conversa).
    /// Apaga conversas sem mensagens nem arquivos (`only`: só essa). Devolve quantas apagou.
    pub fn delete_empty_conversations(&self, only: Option<&str>) -> rusqlite::Result<usize> {
        const EMPTY: &str = "(?1 IS NULL OR id=?1) AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.conversation_id=conversations.id)
            AND NOT EXISTS(SELECT 1 FROM files f WHERE f.conversation_id=conversations.id)";
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(&format!("UPDATE facts SET conversation_id=NULL WHERE conversation_id IN (SELECT id FROM conversations WHERE {EMPTY})"), [only])?;
        let deleted = tx.execute(&format!("DELETE FROM conversations WHERE {EMPTY}"), [only])?;
        tx.commit()?;
        Ok(deleted)
    }
    pub fn delete_conversation(&self, id: &str) -> rusqlite::Result<Option<Vec<String>>> {
        let tx = self.conn.unchecked_transaction()?;
        let paths: Vec<String> = tx.prepare("SELECT path FROM files WHERE conversation_id=?1")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        tx.execute("UPDATE facts SET conversation_id=NULL WHERE conversation_id=?1", [id])?;
        let deleted = tx.execute("DELETE FROM conversations WHERE id=?1", [id])? == 1;
        tx.commit()?;
        Ok(deleted.then_some(paths))
    }
    pub fn conversation_title(&self, conversation: &str) -> rusqlite::Result<String> {
        self.conn.query_row("SELECT title FROM conversations WHERE id=?1", [conversation], |r| r.get(0))
    }
    /// Renomeia só se o título ainda for `from` (não sobrescreve outra mudança).
    /// Título automático refeito (a primeira mensagem foi editada); um título dado pela pessoa fica.
    pub fn retitle_auto(&self, conversation: &str, to: &str) -> rusqlite::Result<bool> {
        let to: String = to.chars().take(120).collect();
        Ok(self.conn.execute("UPDATE conversations SET title=?2 WHERE id=?1 AND title_manual=0 AND title<>?2", params![conversation, to])? == 1)
    }
    pub fn retitle(&self, conversation: &str, from: &str, to: &str) -> rusqlite::Result<bool> {
        let to: String = to.chars().take(120).collect();
        Ok(self.conn.execute("UPDATE conversations SET title=?3 WHERE id=?1 AND title=?2", params![conversation, from, to])? == 1)
    }
    pub fn conversation_project(&self, conversation: &str) -> rusqlite::Result<Option<String>> {
        self.conn.query_row("SELECT project_id FROM conversations WHERE id=?1", [conversation], |r| r.get(0))
    }
    pub fn create_project(&self, name: &str, description: &str) -> rusqlite::Result<Project> {
        let (id, now) = (id(), now());
        self.conn.execute(
            "INSERT INTO projects(id,name,description,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",
            params![id, name.trim().chars().take(80).collect::<String>(), description.trim().chars().take(2000).collect::<String>(), now],
        )?;
        self.project(&id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)
    }
    pub fn update_project(&self, id: &str, name: &str, description: &str) -> rusqlite::Result<()> {
        let changed = self.conn.execute(
            "UPDATE projects SET name=?2, description=?3, updated_at=?4 WHERE id=?1",
            params![id, name.trim().chars().take(80).collect::<String>(), description.trim().chars().take(2000).collect::<String>(), now()],
        )?;
        if changed == 0 { Err(rusqlite::Error::QueryReturnedNoRows) } else { Ok(()) }
    }
    pub fn clear_project_folder(&self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE projects SET folder=NULL WHERE id=?1", params![id])?;
        Ok(())
    }
    pub fn set_project_folder(&self, id: &str, folder: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE projects SET folder=?2 WHERE id=?1", params![id, folder])?;
        Ok(())
    }
    pub fn set_project_look(&self, id: &str, icon: Option<&str>, color: Option<&str>) -> rusqlite::Result<()> {
        let changed = self.conn.execute("UPDATE projects SET icon=?2, color=?3, updated_at=?4 WHERE id=?1", params![id, icon, color, now()])?;
        if changed == 0 { Err(rusqlite::Error::QueryReturnedNoRows) } else { Ok(()) }
    }
    /// Apaga o projeto com suas conversas, mensagens e memórias.
    pub fn delete_project(&self, id: &str) -> rusqlite::Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM facts WHERE project_id=?1", [id])?;
        tx.execute("DELETE FROM conversations WHERE project_id=?1", [id])?;
        let deleted = tx.execute("DELETE FROM projects WHERE id=?1", [id])? == 1;
        tx.commit()?;
        Ok(deleted)
    }
    fn project_row(r: &rusqlite::Row) -> rusqlite::Result<Project> {
        Ok(Project { id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, created_at: r.get(3)?, updated_at: r.get(4)?, conversations: r.get(5)?, memories: r.get(6)?, folder: r.get(7)?, icon: r.get(8)?, color: r.get(9)? })
    }
    const PROJECT_SELECT: &'static str = "SELECT p.id,p.name,p.description,p.created_at,p.updated_at,(SELECT count(*) FROM conversations WHERE project_id=p.id),(SELECT count(*) FROM facts WHERE project_id=p.id),p.folder,p.icon,p.color FROM projects p";
    pub fn project_sources(&self, project: &str) -> rusqlite::Result<Vec<ProjectSource>> {
        self.conn.prepare("SELECT id,kind,root,path,name FROM project_sources WHERE project=? ORDER BY rowid")?
            .query_map([project], |r| Ok(ProjectSource { id:r.get(0)?, kind:r.get(1)?, root:r.get(2)?, path:r.get(3)?, name:r.get(4)?, origin:String::new() }))?.collect()
    }
    pub fn link_source(&self, project: &str, s: &ProjectSource) -> rusqlite::Result<()> {
        self.conn.execute("INSERT INTO project_sources(id,project,kind,root,path,name) VALUES(?,?,?,?,?,?) ON CONFLICT(project,kind,root,path) DO NOTHING",
            params![s.id,project,s.kind,s.root,s.path,s.name])?;
        Ok(())
    }
    pub fn unlink_source(&self, project: &str, id: &str) -> rusqlite::Result<usize> {
        self.conn.execute("DELETE FROM project_sources WHERE project=? AND id=?", params![project,id])
    }
    pub fn project(&self, id: &str) -> rusqlite::Result<Option<Project>> {
        let mut rows = self.conn.prepare(&format!("{} WHERE p.id=?1", Self::PROJECT_SELECT))?.query_map([id], Self::project_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.pop())
    }
    pub fn projects(&self) -> rusqlite::Result<Vec<Project>> {
        self.conn.prepare(&format!("{} ORDER BY p.created_at, p.rowid", Self::PROJECT_SELECT))?.query_map([], Self::project_row)?.collect()
    }
    pub fn consent(&self, id: &str) -> rusqlite::Result<bool> {
        self.conn.query_row(
            "SELECT cloud_consent FROM conversations WHERE id=?1",
            [id],
            |r| r.get(0),
        )
    }
    pub fn set_consent(&self, id: &str, consent: bool) -> rusqlite::Result<()> {
        if self.conn.execute(
            "UPDATE conversations SET cloud_consent=?2 WHERE id=?1",
            params![id, consent],
        )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }
    /// Última mensagem do caminho mostrado (a escolhida nas versões, ou a mais recente).
    pub fn leaf(&self, conversation: &str) -> rusqlite::Result<Option<i64>> {
        match self.conn.query_row("SELECT COALESCE(c.leaf_id,(SELECT MAX(id) FROM messages WHERE conversation_id=c.id)) FROM conversations c WHERE c.id=?1", [conversation], |r| r.get(0)) {
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            other => other,
        }
    }
    /// Mensagens do caminho mostrado, com as versões de cada uma (as 200 últimas).
    pub fn messages(&self, id: &str) -> rusqlite::Result<Vec<Message>> {
        let Some(leaf) = self.leaf(id)? else { return Ok(Vec::new()) };
        let mut rows: Vec<(Message, Option<i64>, Option<i64>)> = self.conn.prepare(&format!("{PATH_CTE} SELECT m.id,m.role,m.content,m.complete,m.origin,m.extras,m.parent_id,m.files_from FROM messages m JOIN path ON m.id=path.id WHERE m.conversation_id=?1 ORDER BY m.id DESC LIMIT 200"))?
            .query_map(params![id, leaf], |r| Ok((Message { id: r.get(0)?, role: r.get(1)?, content: r.get(2)?, complete: r.get(3)?, origin: r.get(4)?,
                extras: r.get::<_, Option<String>>(5)?.and_then(|e| serde_json::from_str(&e).ok()), attachments: Vec::new(), versions: Vec::new() }, r.get(6)?, r.get(7)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows.reverse();
        let attached = self.linked_files(id)?;
        let mut siblings = self.conn.prepare("SELECT id FROM messages WHERE conversation_id=?1 AND role=?2 AND parent_id IS ?3 ORDER BY id")?;
        let mut out = Vec::with_capacity(rows.len());
        for (mut message, parent, files_from) in rows {
            let owner = files_from.unwrap_or(message.id);
            message.attachments = attached.iter().filter(|(m, _)| *m == owner).map(|(_, f)| f.clone()).collect();
            message.versions = siblings.query_map(params![id, message.role, parent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            out.push(message);
        }
        Ok(out)
    }
    /// Mensagens anteriores, para o modelo: o caminho até `upto` (inclusive), só as completas,
    /// dentro dos limites. Sem `upto`, nada (começo da conversa). Versões fora do caminho não entram.
    pub fn context(
        &self,
        id: &str,
        upto: Option<i64>,
        limit: usize,
        chars: usize,
    ) -> rusqlite::Result<Vec<serde_json::Value>> {
        let Some(upto) = upto else { return Ok(Vec::new()) };
        // Limitar no SQL antes de alocar; nunca misturar conversas ou respostas parciais.
        let mut rows: Vec<(String,String)> = self.conn.prepare(&format!("{PATH_CTE} SELECT m.role,m.content FROM messages m JOIN path ON m.id=path.id WHERE m.conversation_id=?1 AND m.complete=1 ORDER BY m.id DESC LIMIT ?3"))?
            .query_map(params![id, upto, limit as i64], |r| Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut remaining = chars;
        rows.retain(|(_, content)| {
            let count = content.chars().count();
            if count > remaining {
                remaining = 0;
                false
            } else {
                remaining -= count;
                true
            }
        });
        rows.reverse();
        Ok(rows
            .into_iter()
            .map(|(role, content)| serde_json::json!({"role":role,"content":content}))
            .collect())
    }
    /// Mensagens recentes no caminho até `upto`, com o que a nuvem precisa conferir antes de
    /// recebê-las: origem da resposta, extras (notas, fichas, fontes…) e arquivos anexados.
    pub fn history_turns(&self, id: &str, upto: Option<i64>, limit: usize, chars: usize) -> rusqlite::Result<Vec<HistoryTurn>> {
        let Some(upto) = upto else { return Ok(Vec::new()) };
        let mut rows: Vec<HistoryTurn> = self.conn.prepare(&format!("{PATH_CTE} SELECT m.role,m.content,m.origin,m.extras,EXISTS(SELECT 1 FROM message_files mf WHERE mf.message_id=m.id) OR m.files_from IS NOT NULL FROM messages m JOIN path ON m.id=path.id WHERE m.conversation_id=?1 AND m.complete=1 ORDER BY m.id DESC LIMIT ?3"))?
            .query_map(params![id, upto, limit as i64], |r| Ok(HistoryTurn { role: r.get(0)?, content: r.get(1)?, origin: r.get(2)?, extras: r.get(3)?, files: r.get(4)? }))?
            .collect::<rusqlite::Result<_>>()?;
        let mut remaining = chars;
        rows.retain(|turn| {
            let count = turn.content.chars().count();
            if count > remaining { remaining = 0; false } else { remaining -= count; true }
        });
        rows.reverse();
        Ok(rows)
    }
    /// Extras de uma mensagem da conversa (a resposta anterior, para continuar uma busca de imagens).
    pub fn message_extras(&self, id: &str, message: i64) -> rusqlite::Result<Option<serde_json::Value>> {
        let text: Option<String> = self.conn.query_row("SELECT extras FROM messages WHERE conversation_id=?1 AND id=?2", params![id, message], |r| r.get(0)).optional()?.flatten();
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }
    /// Extras das respostas no caminho até `upto` (a mais recente primeiro): fichas e notas que a
    /// conversa acabou de criar ou propor, para um pedido seguinte que não diga o nome ("altera ele").
    pub fn recent_extras(&self, id: &str, upto: Option<i64>, limit: usize) -> rusqlite::Result<Vec<serde_json::Value>> {
        let Some(upto) = upto else { return Ok(Vec::new()) };
        let rows: Vec<String> = self.conn.prepare(&format!("{PATH_CTE} SELECT m.extras FROM messages m JOIN path ON m.id=path.id WHERE m.conversation_id=?1 AND m.role='assistant' AND m.extras IS NOT NULL ORDER BY m.id DESC LIMIT ?3"))?
            .query_map(params![id, upto, limit as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows.iter().filter_map(|t| serde_json::from_str(t).ok()).collect())
    }
    /// Guarda no cartão da ficha (em `extras.ficha.situacao`) que ele foi aplicado ou cancelado,
    /// para voltar assim ao reabrir a conversa. Acha a resposta mais recente com a mesma proposta.
    pub fn mark_ficha(&self, conversation: &str, root: &str, path: &str, primeira: u32, valores: &serde_json::Value, situacao: serde_json::Value) -> rusqlite::Result<bool> {
        let rows: Vec<(i64, String)> = self.conn.prepare("SELECT id, extras FROM messages WHERE conversation_id=?1 AND role='assistant' AND extras IS NOT NULL ORDER BY id DESC")?
            .query_map(params![conversation], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, text) in rows {
            let Ok(mut extras) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            let ficha = &extras["ficha"];
            if ficha["root"].as_str() != Some(root) || ficha["path"].as_str() != Some(path)
                || ficha["primeira"].as_u64() != Some(primeira as u64) || &ficha["valores"] != valores || ficha["situacao"].is_object() { continue; }
            extras["ficha"]["situacao"] = situacao;
            self.conn.execute("UPDATE messages SET extras=?2 WHERE id=?1", params![id, extras.to_string()])?;
            return Ok(true);
        }
        Ok(false)
    }
    /// Onde entra o próximo turno. Sem `edit_of` nem `regenerate`: depois do caminho mostrado.
    /// `edit_of`: nova versão dessa pergunta (irmã dela). `regenerate`: outra resposta para essa
    /// pergunta (devolve também o texto dela). Só perguntas desta conversa.
    pub fn placement(&self, conversation: &str, edit_of: Option<i64>, regenerate: Option<i64>) -> rusqlite::Result<(Placement, Option<String>)> {
        let question = |id: i64| self.conn.query_row("SELECT parent_id,files_from,content FROM messages WHERE id=?1 AND conversation_id=?2 AND role='user'",
            params![id, conversation], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?)));
        match (edit_of, regenerate) {
            (Some(_), Some(_)) => Err(rusqlite::Error::InvalidQuery),
            (Some(id), None) => { let (parent, files_from, _) = question(id)?; Ok((Placement { parent, user: None, files_from: Some(files_from.unwrap_or(id)) }, None)) }
            (None, Some(id)) => { let (parent, _, content) = question(id)?; Ok((Placement { parent, user: Some(id), files_from: None }, Some(content))) }
            (None, None) => Ok((Placement { parent: self.leaf(conversation)?, user: None, files_from: None }, None)),
        }
    }
    /// Notas criadas pelas outras versões desta resposta (gerar de novo: respostas da mesma pergunta;
    /// editar: respostas das outras versões da pergunta), como ficaram em `extras.created`.
    pub fn sibling_notes(&self, conversation: &str, placement: &Placement) -> rusqlite::Result<Vec<serde_json::Value>> {
        let rows: Vec<Option<String>> = match placement.user {
            Some(question) => {
                let mut statement = self.conn.prepare("SELECT extras FROM messages WHERE conversation_id=?1 AND role='assistant' AND parent_id=?2")?;
                let rows = statement.query_map(params![conversation, question], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                rows
            }
            None => {
                let mut statement = self.conn.prepare("SELECT a.extras FROM messages a JOIN messages q ON a.parent_id=q.id WHERE q.conversation_id=?1 AND q.role='user' AND q.parent_id IS ?2 AND a.role='assistant'")?;
                let rows = statement.query_map(params![conversation, placement.parent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                rows
            }
        };
        Ok(rows.into_iter().flatten()
            .filter_map(|extras| serde_json::from_str::<serde_json::Value>(&extras).ok())
            .flat_map(|extras| extras["created"].as_array().cloned().unwrap_or_default())
            .collect())
    }
    /// Arquivos de uma pergunta (os da versão original, quando ela os reaproveita).
    pub fn message_files(&self, conversation: &str, message: i64) -> rusqlite::Result<Vec<FileInfo>> {
        let owner: i64 = self.conn.query_row("SELECT COALESCE(files_from,id) FROM messages WHERE id=?1 AND conversation_id=?2", params![message, conversation], |r| r.get(0))?;
        Ok(self.linked_files(conversation)?.into_iter().filter(|(m, _)| *m == owner).map(|(_, f)| f).collect())
    }
    /// Mostra esta versão: o caminho passa por ela e segue pelas respostas mais recentes abaixo.
    pub fn select_version(&self, conversation: &str, message: i64) -> rusqlite::Result<()> {
        let mut leaf: i64 = self.conn.query_row("SELECT id FROM messages WHERE id=?1 AND conversation_id=?2", params![message, conversation], |r| r.get(0))?;
        let mut child = self.conn.prepare("SELECT MAX(id) FROM messages WHERE conversation_id=?1 AND parent_id=?2")?;
        while let Some(next) = child.query_row(params![conversation, leaf], |r| r.get::<_, Option<i64>>(0))? { leaf = next; }
        self.conn.execute("UPDATE conversations SET leaf_id=?2 WHERE id=?1", params![conversation, leaf])?;
        Ok(())
    }
    /// Grava a pergunta e a resposta; os anexos passam a pertencer à pergunta e os
    /// arquivos criados (ex.: imagens geradas), à resposta.
    pub fn save_turn(
        &self,
        id: &str,
        placement: Placement,
        user: &str,
        assistant: &str,
        complete: bool,
        attachments: &[String],
        created: &[String],
        origin: Option<&str>,
    ) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let message = match placement.user {
            Some(existing) => existing,
            None => {
                tx.execute(
                    "INSERT INTO messages(conversation_id,role,content,complete,parent_id,files_from) VALUES(?1,'user',?2,1,?3,?4)",
                    params![id, user, placement.parent, placement.files_from],
                )?;
                let message = tx.last_insert_rowid();
                // Anexos reaproveitados continuam da pergunta original.
                if placement.files_from.is_none() {
                    for file in attachments {
                        // Anexo novo (da caixa de mensagem) passa a ser da conversa; um arquivo que já
                        // estava na Iris só ganha a referência.
                        tx.execute("UPDATE files SET conversation_id=?2, message_id=?3, kept=1 WHERE id=?1 AND kept=0 AND message_id IS NULL", params![file, id, message])?;
                        tx.execute("INSERT OR IGNORE INTO message_files(message_id,file_id) SELECT ?2,id FROM files WHERE id=?1", params![file, message])?;
                    }
                }
                message
            }
        };
        tx.execute("INSERT INTO messages(conversation_id,role,content,complete,origin,parent_id) VALUES(?1,'assistant',?2,?3,?4,?5)",params![id,assistant,complete,origin,message])?;
        let reply = tx.last_insert_rowid();
        for file in created {
            tx.execute("UPDATE files SET conversation_id=?2, message_id=?3, kept=1 WHERE id=?1 AND message_id IS NULL", params![file, id, reply])?;
            tx.execute("INSERT OR IGNORE INTO message_files(message_id,file_id) SELECT ?2,id FROM files WHERE id=?1", params![file, reply])?;
        }
        tx.execute("UPDATE conversations SET leaf_id=?2 WHERE id=?1", params![id, reply])?;
        tx.commit()
    }
    /// A resposta mais recente com a nota reescrita ainda esperando a escolha: (id, extras).
    pub fn nota_escolha_pendente(&self, conversation: &str, original: &str) -> rusqlite::Result<Option<(i64, serde_json::Value)>> {
        let rows: Vec<(i64, String)> = self.conn.prepare("SELECT id, extras FROM messages WHERE conversation_id=?1 AND role='assistant' AND extras LIKE '%nota_escolha%' ORDER BY id DESC")?
            .query_map(params![conversation], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows.into_iter().filter_map(|(id, t)| Some((id, serde_json::from_str::<serde_json::Value>(&t).ok()?)))
            .find(|(_, e)| e["nota_escolha"]["original"] == original && e["nota_escolha"]["estado"].is_null()))
    }
    /// A resposta mais recente com a ação MCP `indice` ainda sem decisão: (id, extras).
    pub fn mcp_acao_pendente(&self, conversation: &str, indice: usize) -> rusqlite::Result<Option<(i64, serde_json::Value)>> {
        let rows: Vec<(i64, String)> = self.conn.prepare("SELECT id, extras FROM messages WHERE conversation_id=?1 AND role='assistant' AND extras LIKE '%mcp_acoes%' ORDER BY id DESC")?
            .query_map(params![conversation], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows.into_iter().filter_map(|(id, t)| Some((id, serde_json::from_str::<serde_json::Value>(&t).ok()?)))
            .find(|(_, e)| e["mcp_acoes"][indice].is_object() && e["mcp_acoes"][indice]["estado"].is_null()))
    }
    pub fn set_message_extras(&self, conversation: &str, message: i64, extras: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE messages SET extras=?3 WHERE conversation_id=?1 AND id=?2", params![conversation, message, extras])?;
        Ok(())
    }
    /// Guarda imagens e fontes na última resposta da conversa (a que `save_turn` acabou de gravar).
    pub fn set_last_reply_extras(&self, conversation: &str, extras: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE messages SET extras=?2 WHERE id=(SELECT MAX(id) FROM messages WHERE conversation_id=?1 AND role='assistant')", params![conversation, extras])?;
        Ok(())
    }
    fn file_row(r: &rusqlite::Row) -> rusqlite::Result<FileInfo> {
        let kind: String = r.get(2)?;
        Ok(FileInfo {
            id: r.get(0)?, name: r.get(1)?, kind: Kind::parse(&kind).unwrap_or(Kind::Text), bytes: r.get(3)?, created_at: r.get(4)?,
            conversation_id: r.get(5)?, project_id: r.get(6)?, message_id: r.get(7)?, path: r.get(8)?, extracted: r.get(9)?,
        })
    }
    /// `kept`: adicionado direto em Arquivos (fica); senão é anexo pendente da caixa de mensagem.
    pub fn insert_file(&self, file: &FileInfo, sha256: &str, kept: bool) -> rusqlite::Result<()> {
        self.conn.execute(
            &format!("INSERT INTO files({FILE_COLUMNS},sha256,kept) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"),
            params![file.id, file.name, file.kind.as_str(), file.bytes, file.created_at, file.conversation_id, file.project_id, file.message_id, file.path, file.extracted, sha256, kept],
        )?;
        Ok(())
    }
    /// Nome mostrado de um arquivo guardado na Ayla (o arquivo no disco não muda).
    pub fn rename_file(&self, id: &str, name: &str) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE files SET name=?2 WHERE id=?1", params![id, name])? > 0)
    }
    pub fn file(&self, id: &str) -> rusqlite::Result<Option<FileInfo>> {
        let mut rows = self.conn.prepare(&format!("SELECT {FILE_COLUMNS} FROM files WHERE id=?1"))?.query_map([id], Self::file_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.pop())
    }
    /// Arquivos já enviados numa conversa (próprios ou referências), do mais recente ao mais antigo.
    pub fn conversation_files(&self, conversation: &str) -> rusqlite::Result<Vec<FileInfo>> {
        let mut seen = std::collections::HashSet::new();
        Ok(self.linked_files(conversation)?.into_iter().map(|(_, f)| f).filter(|f| seen.insert(f.id.clone())).collect())
    }
    /// Anexos de cada mensagem da conversa: (mensagem, arquivo).
    fn linked_files(&self, conversation: &str) -> rusqlite::Result<Vec<(i64, FileInfo)>> {
        let columns = FILE_COLUMNS.split(',').map(|c| format!("f.{c}")).collect::<Vec<_>>().join(",");
        self.conn.prepare(&format!("SELECT {columns}, mf.message_id FROM message_files mf JOIN files f ON f.id=mf.file_id JOIN messages m ON m.id=mf.message_id
                WHERE m.conversation_id=?1 ORDER BY mf.message_id DESC, f.rowid"))?
            .query_map([conversation], |r| Ok((r.get(10)?, Self::file_row(r)?)))?.collect()
    }
    /// Arquivo já guardado com o mesmo conteúdo (nos dados da Ayla), para não guardar de novo.
    pub fn file_by_sha(&self, sha256: &str) -> rusqlite::Result<Option<(FileInfo, bool)>> {
        let mut rows = self.conn.prepare(&format!("SELECT {FILE_COLUMNS}, kept FROM files WHERE sha256=?1 AND path LIKE 'files/%' ORDER BY kept DESC, rowid LIMIT 1"))?
            .query_map([sha256], |r| Ok((Self::file_row(r)?, r.get(10)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.pop())
    }
    /// Anexo que foi para o lugar de um arquivo já guardado: passa a apontar para ele.
    pub fn mark_kept(&self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE files SET kept=1 WHERE id=?1", [id])?;
        Ok(())
    }
    /// Arquivo levado para outra pasta (sistema) ou de volta: o registro passa a apontar para lá.
    pub fn set_file_path(&self, id: &str, path: &str) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE files SET path=?2 WHERE id=?1", params![id, path])? > 0)
    }
    /// Iris: imagens, GIFs, vídeos e PDFs guardados (anexos enviados, imagens geradas pelo chat
    /// e arquivos adicionados direto), com a origem: quem enviou, a conversa e o projeto.
    /// Anexos ainda na caixa de mensagem (não enviados) ficam de fora.
    pub fn media_files(&self) -> rusqlite::Result<Vec<(FileInfo, Option<String>, Option<String>, Option<(String, String)>)>> {
        let columns = FILE_COLUMNS.split(',').map(|c| format!("f.{c}")).collect::<Vec<_>>().join(",");
        self.conn
            .prepare(&format!("SELECT {columns}, m.role, c.title, p.id, p.name FROM files f
                LEFT JOIN messages m ON m.id=f.message_id LEFT JOIN conversations c ON c.id=f.conversation_id
                LEFT JOIN projects p ON p.id=CASE WHEN c.id IS NOT NULL THEN c.project_id ELSE f.project_id END
                WHERE f.kind IN ('image','gif','video','pdf') AND (f.message_id IS NOT NULL OR f.kept=1) AND f.path LIKE 'files/%'
                ORDER BY f.created_at DESC, f.rowid DESC"))?
            .query_map([], |row| {
                let project = match row.get::<_, Option<String>>(12)? {
                    Some(id) => Some((id, row.get(13)?)),
                    None => None,
                };
                Ok((Self::file_row(row)?, row.get(10)?, row.get(11)?, project))
            })?
            .collect()
    }
    /// Arquivos de um projeto (ou gerais), enviados ou adicionados direto em Arquivos.
    pub fn project_files(&self, project: Option<&str>) -> rusqlite::Result<Vec<FileInfo>> {
        self.conn.prepare(&format!("SELECT {FILE_COLUMNS} FROM files WHERE project_id IS ?1 AND kept=1 AND path LIKE 'files/%' ORDER BY created_at DESC, rowid DESC"))?.query_map([project], Self::file_row)?.collect()
    }
    /// Athena: data e tamanho indexados de cada nota (caminho absoluto).
    pub fn note_stamps(&self) -> rusqlite::Result<std::collections::HashMap<String, (i64, i64)>> {
        self.conn.prepare("SELECT note,modified,bytes FROM note_index")?.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect()
    }
    #[cfg(test)]
    pub fn index_note(&self, note: &str, modified: i64, bytes: i64, chunks: &[String]) -> rusqlite::Result<()> {
        self.index_notes(&[(note.to_string(), modified, bytes, chunks.to_vec())], &[])
    }
    /// Reindexa as notas que mudaram e esquece as que sumiram, numa transação só: a primeira
    /// leitura de um cofre grande (ou um pull que muda muitas notas) não paga uma gravação em disco
    /// por nota, e quem consulta nunca vê o índice pela metade.
    pub fn index_notes(&self, changed: &[(String, i64, i64, Vec<String>)], gone: &[String]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut delete = tx.prepare_cached("DELETE FROM note_index WHERE note=?1")?;
            let mut insert = tx.prepare_cached("INSERT INTO note_index VALUES(?1,?2,?3)")?;
            let mut chunk = tx.prepare_cached("INSERT INTO note_chunks(note,ord,text) VALUES(?1,?2,?3)")?;
            for (note, modified, bytes, chunks) in changed {
                delete.execute([note])?;
                insert.execute(params![note, modified, bytes])?;
                for (ord, text) in chunks.iter().enumerate() {
                    chunk.execute(params![note, ord as i64, text])?;
                }
            }
            for note in gone {
                delete.execute([note])?;
            }
        }
        tx.commit()
    }
    #[cfg(test)]
    pub fn forget_note(&self, note: &str) -> rusqlite::Result<()> {
        self.index_notes(&[], &[note.to_string()])
    }
    pub fn indexed_note_paths(&self, root: &str) -> rusqlite::Result<Vec<String>> {
        self.conn
            .prepare("SELECT note FROM note_index WHERE substr(note,1,length(?1))=?1")?
            .query_map([root], |r| r.get(0))?
            .collect()
    }
    /// Um trecho inicial por nota, para quando o tópico vem do nome da pasta.
    pub fn note_openings(&self, folder: &str, limit: usize) -> rusqlite::Result<Vec<i64>> {
        self.conn
            .prepare("SELECT coalesce(body.id,c.id) FROM note_index n
                JOIN note_chunks c ON c.note=n.note AND c.ord=0
                LEFT JOIN note_chunks body ON body.note=n.note AND body.ord=1 AND instr(c.text,char(10))=0
                WHERE substr(n.note,1,length(?1))=?1 ORDER BY n.modified DESC,n.note LIMIT ?2")?
            .query_map(params![folder, limit as i64], |r| r.get(0))?
            .collect()
    }
    /// Busca por palavras nas notas de uma pasta: (nota, trecho com destaque), uma linha por nota.
    pub fn search_notes(&self, query: &str, root: &str, limit: usize) -> rusqlite::Result<Vec<(String, String)>> {
        let mut seen = std::collections::HashSet::new();
        let rows: Vec<(String, String)> = self.conn
            .prepare("SELECT c.note, snippet(note_chunks_fts, 0, '«', '»', '…', 14) FROM note_chunks_fts JOIN note_chunks c ON c.id=note_chunks_fts.rowid WHERE note_chunks_fts MATCH ?1 AND substr(c.note,1,length(?2))=?2 ORDER BY bm25(note_chunks_fts) LIMIT 200")?
            .query_map(params![query, root], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows.into_iter().filter(|(note, _)| seen.insert(note.clone())).take(limit).collect())
    }
    /// Trechos com links wiki (`[[`) das notas de uma pasta, para os backlinks.
    pub fn notes_with_links(&self, root: &str) -> rusqlite::Result<Vec<(String, String)>> {
        self.conn
            .prepare("SELECT note,text FROM note_chunks WHERE substr(note,1,length(?1))=?1 AND instr(text,'[[')>0 ORDER BY note,ord")?
            .query_map([root], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }
    /// Trechos (id) que contêm as palavras, para a conversa.
    pub fn search_note_chunks(&self, query: &str, root: &str, limit: usize) -> rusqlite::Result<Vec<i64>> {
        self.conn
            .prepare(&format!("SELECT c.id FROM note_chunks_fts JOIN note_chunks c ON c.id=note_chunks_fts.rowid WHERE note_chunks_fts MATCH ?1 AND substr(c.note,1,length(?2))=?2 ORDER BY bm25(note_chunks_fts) LIMIT {limit}"))?
            .query_map(params![query, root], |r| r.get(0))?
            .collect()
    }
    pub fn note_chunks_without_vector(&self, model: &str, root: &str, limit: usize) -> rusqlite::Result<Vec<(i64, String)>> {
        self.conn
            .prepare(&format!("SELECT id,text FROM note_chunks WHERE substr(note,1,length(?2))=?2 AND NOT EXISTS(SELECT 1 FROM note_vectors WHERE chunk_id=note_chunks.id AND model_id=?1) ORDER BY id LIMIT {limit}"))?
            .query_map(params![model, root], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }
    #[cfg(test)]
    pub fn set_note_vector(&self, chunk: i64, model: &str, vector: &[f32]) -> rusqlite::Result<()> {
        self.set_note_vectors(model, &[(chunk, vector.to_vec())])
    }
    /// Vetores de vários trechos numa transação (uma gravação em disco por lote, não por trecho).
    pub fn set_note_vectors(&self, model: &str, vectors: &[(i64, Vec<f32>)]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT OR REPLACE INTO note_vectors VALUES(?1,?2,?3)")?;
            for (chunk, vector) in vectors {
                insert.execute(params![chunk, model, memory::encode(vector)])?;
            }
        }
        tx.commit()
    }
    /// Vetores dos trechos de uma raiz com a nota de cada um: (trecho, nota, vetor).
    pub fn note_vectors_by_note(&self, model: &str, root: &str) -> rusqlite::Result<Vec<(i64, String, Vec<f32>)>> {
        self.conn
            .prepare("SELECT v.chunk_id,c.note,v.vector FROM note_vectors v JOIN note_chunks c ON c.id=v.chunk_id WHERE v.model_id=?1 AND substr(c.note,1,length(?2))=?2")?
            .query_map(params![model, root], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?)))?
            .filter_map(|row| match row {
                Ok((id, note, raw)) => memory::decode(&raw).map(|v| Ok((id, note, v))),
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
    /// Busca textual (BM25) nos trechos de uma raiz, com a nota de cada trecho, melhores antes.
    pub fn search_note_chunks_by_note(&self, query: &str, root: &str, limit: usize) -> rusqlite::Result<Vec<(i64, String)>> {
        self.conn
            .prepare("SELECT c.id,c.note FROM note_chunks_fts JOIN note_chunks c ON c.id=note_chunks_fts.rowid WHERE note_chunks_fts MATCH ?1 AND substr(c.note,1,length(?2))=?2 ORDER BY bm25(note_chunks_fts) LIMIT ?3")?
            .query_map(params![query, root, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }
    /// Fração dos trechos de notas que têm a palavra (raridade no texto das notas).
    pub fn note_word_fraction(&self, word: &str) -> f64 {
        let total: i64 = self.conn.query_row("SELECT count(*) FROM note_chunks", [], |r| r.get(0)).unwrap_or(0);
        if total == 0 || word.is_empty() || word.contains('"') { return 0.0; }
        let com: i64 = self.conn.query_row("SELECT count(*) FROM note_chunks_fts WHERE note_chunks_fts MATCH ?1", [format!("\"{word}\"")], |r| r.get(0)).unwrap_or(0);
        com as f64 / total as f64
    }
    /// Textos de até `limite` trechos de notas que têm a palavra (para ver como ela é escrita).
    pub fn note_texts_with_word(&self, word: &str, limite: usize) -> Vec<String> {
        if word.is_empty() || word.contains('"') { return Vec::new(); }
        self.conn.prepare("SELECT c.text FROM note_chunks_fts JOIN note_chunks c ON c.id=note_chunks_fts.rowid WHERE note_chunks_fts MATCH ?1 LIMIT ?2")
            .and_then(|mut st| st.query_map(params![format!("\"{word}\""), limite as i64], |r| r.get(0)).and_then(|rows| rows.collect()))
            .unwrap_or_default()
    }
    /// O primeiro trecho de cada nota de uma raiz (título e começo, com os apelidos): (nota, trecho, texto).
    pub fn note_first_chunks(&self, root: &str) -> rusqlite::Result<Vec<(String, i64, String)>> {
        self.conn
            .prepare("SELECT note,id,text FROM note_chunks WHERE ord=0 AND substr(note,1,length(?1))=?1")?
            .query_map([root], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }
    /// (nota, texto) dos trechos, na ordem pedida.
    pub fn note_chunks_by_ids(&self, ids: &[i64]) -> rusqlite::Result<Vec<(String, String)>> {
        let mut statement = self.conn.prepare("SELECT note,text FROM note_chunks WHERE id=?1")?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(row) = statement.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.next() {
                out.push(row?);
            }
        }
        Ok(out)
    }
    /// Lembrete pedido na conversa: avisa em `due`, que também é o início da série.
    pub fn add_reminder(&self, text: &str, due: i64, repeat: &str, conversation: Option<&str>) -> rusqlite::Result<Reminder> {
        let reminder = Reminder { id: id(), text: text.to_string(), due, repeat: repeat.to_string(), conversation_id: conversation.map(String::from), start: due, all_day: false, notify: true, fired: false, alerts: vec![0], days: 1, free: false, urgent: false };
        self.save_event(&reminder)?;
        Ok(reminder)
    }
    /// Cria ou substitui um item do calendário (mantém a data de criação e a conversa de origem).
    pub fn save_event(&self, item: &Reminder) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO reminders(id,text,due,repeat,created_at,conversation_id,start,all_day,notify,fired,alerts,days,free,urgent) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
             ON CONFLICT(id) DO UPDATE SET text=excluded.text, due=excluded.due, repeat=excluded.repeat, start=excluded.start,
               all_day=excluded.all_day, notify=excluded.notify, fired=excluded.fired, alerts=excluded.alerts, days=excluded.days, free=excluded.free,
               urgent=excluded.urgent, urgent_pending=CASE WHEN excluded.urgent THEN urgent_pending END, urgent_snooze=CASE WHEN excluded.urgent THEN urgent_snooze END",
            params![item.id, item.text, item.due, item.repeat, now(), item.conversation_id, item.start, item.all_day, !item.alerts.is_empty(), item.fired,
                serde_json::to_string(&item.alerts).unwrap_or_else(|_| "[]".into()), item.days.max(1), item.free, item.urgent && !item.alerts.is_empty()],
        )?;
        Ok(())
    }
    fn read_reminders(&self, filter: &str, until: Option<i64>) -> rusqlite::Result<Vec<Reminder>> {
        self.conn
            .prepare(&format!("SELECT id,text,due,repeat,conversation_id,COALESCE(start,due),all_day,notify,fired,alerts,days,free,urgent FROM reminders WHERE {filter} ORDER BY due, rowid"))?
            .query_map([until], |r| Ok(Reminder {
                id: r.get(0)?, text: r.get(1)?, due: r.get(2)?, repeat: r.get(3)?, conversation_id: r.get(4)?,
                start: r.get(5)?, all_day: r.get(6)?, notify: r.get(7)?, fired: r.get(8)?,
                alerts: r.get::<_, Option<String>>(9)?.and_then(|a| serde_json::from_str(&a).ok()).unwrap_or_default(),
                days: r.get::<_, i64>(10)?.max(1), free: r.get(11)?, urgent: r.get(12)?,
            }))?
            .collect()
    }
    /// Lembretes com aviso pendente, em ordem de horário; com `until`, só os que já venceram.
    pub fn reminders(&self, until: Option<i64>) -> rusqlite::Result<Vec<Reminder>> {
        self.read_reminders("notify=1 AND fired=0 AND (?1 IS NULL OR due<=?1)", until)
    }
    /// Todos os itens do calendário (eventos, lembretes e os únicos que já avisaram).
    pub fn events(&self) -> rusqlite::Result<Vec<Reminder>> {
        self.read_reminders("?1 IS NULL", None)
    }
    /// O único que avisou fica no calendário, sem novo aviso.
    pub fn mark_fired(&self, id: &str) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE reminders SET fired=1 WHERE id=?1", [id])? > 0)
    }
    pub fn reschedule_reminder(&self, id: &str, due: i64) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE reminders SET due=?2 WHERE id=?1", params![id, due])? > 0)
    }
    /// Urgente que avisou: a ocorrência fica à espera do Feito (o modal aparece já).
    pub fn urgent_fired(&self, id: &str, occurrence: i64) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE reminders SET urgent_pending=?2, urgent_snooze=NULL WHERE id=?1 AND urgent=1", params![id, occurrence])? > 0)
    }
    /// Urgentes à espera do Feito: (lembrete, ocorrência). Com `now`, só os que não estão adiados.
    /// Vem com a ocorrência e o fim do adiamento (se houve).
    pub fn urgent_pending(&self, now: Option<i64>) -> rusqlite::Result<Vec<(Reminder, i64, Option<i64>)>> {
        let list = self.read_reminders("urgent=1 AND urgent_pending IS NOT NULL AND (?1 IS NULL OR urgent_snooze IS NULL OR urgent_snooze<=?1)", now)?;
        let mut out = Vec::new();
        for item in list {
            let (at, snooze) = self.conn.query_row("SELECT urgent_pending,urgent_snooze FROM reminders WHERE id=?1", [&item.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            out.push((item, at, snooze));
        }
        out.sort_by_key(|(_, at, _)| *at);
        Ok(out)
    }
    /// Feito: encerra só a ocorrência que avisou (as repetições seguem).
    pub fn urgent_done(&self, id: &str) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE reminders SET urgent_pending=NULL, urgent_snooze=NULL WHERE id=?1", [id])? > 0)
    }
    /// Adia o modal até `until` (segundos Unix); fechar a Ayla antes não o perde.
    pub fn urgent_snooze(&self, id: &str, until: i64) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE reminders SET urgent_snooze=?2 WHERE id=?1 AND urgent_pending IS NOT NULL", params![id, until])? > 0)
    }
    pub fn delete_reminder(&self, id: &str) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("DELETE FROM reminders WHERE id=?1", [id])? > 0)
    }
    /// Iris: arquivo já dividido em trechos.
    pub fn indexed(&self, file: &str) -> rusqlite::Result<bool> {
        self.conn.query_row("SELECT EXISTS(SELECT 1 FROM file_index WHERE file_id=?1)", [file], |r| r.get(0))
    }
    /// Troca os trechos de um arquivo (página opcional, texto).
    pub fn index_file(&self, file: &str, chunks: &[(Option<u32>, String)]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM file_chunks WHERE file_id=?1", [file])?;
        for (ord, (page, text)) in chunks.iter().enumerate() {
            tx.execute("INSERT INTO file_chunks(file_id,ord,page,text) VALUES(?1,?2,?3,?4)", params![file, ord as i64, page, text])?;
        }
        tx.execute("INSERT OR REPLACE INTO file_index VALUES(?1,?2)", params![file, chunks.len() as i64])?;
        tx.commit()
    }
    /// Trechos que contêm as palavras da consulta FTS, dentro dos arquivos indicados.
    pub fn search_chunks(&self, query: &str, files: &[String], limit: usize) -> rusqlite::Result<Vec<i64>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!("SELECT c.id FROM file_chunks_fts JOIN file_chunks c ON c.id=file_chunks_fts.rowid WHERE file_chunks_fts MATCH ?1 AND c.file_id IN ({}) ORDER BY bm25(file_chunks_fts) LIMIT {limit}", in_list(files.len(), 2));
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&query];
        values.extend(files.iter().map(|f| f as &dyn rusqlite::ToSql));
        self.conn.prepare(&sql)?.query_map(values.as_slice(), |r| r.get(0))?.collect()
    }
    pub fn chunks_without_vector(&self, model: &str, files: &[String], limit: usize) -> rusqlite::Result<Vec<(i64, String)>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!("SELECT id,text FROM file_chunks WHERE file_id IN ({}) AND NOT EXISTS(SELECT 1 FROM chunk_vectors WHERE chunk_id=file_chunks.id AND model_id=?1) ORDER BY id LIMIT {limit}", in_list(files.len(), 2));
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&model];
        values.extend(files.iter().map(|f| f as &dyn rusqlite::ToSql));
        self.conn.prepare(&sql)?.query_map(values.as_slice(), |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }
    pub fn set_chunk_vector(&self, chunk: i64, model: &str, vector: &[f32]) -> rusqlite::Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO chunk_vectors VALUES(?1,?2,?3)", params![chunk, model, memory::encode(vector)])?;
        Ok(())
    }
    pub fn chunk_vectors(&self, model: &str, files: &[String]) -> rusqlite::Result<Vec<(i64, Vec<f32>)>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!("SELECT v.chunk_id,v.vector FROM chunk_vectors v JOIN file_chunks c ON c.id=v.chunk_id WHERE v.model_id=?1 AND c.file_id IN ({})", in_list(files.len(), 2));
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&model];
        values.extend(files.iter().map(|f| f as &dyn rusqlite::ToSql));
        self.conn.prepare(&sql)?
            .query_map(values.as_slice(), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .filter_map(|row| match row {
                Ok((id, raw)) => memory::decode(&raw).map(|v| Ok((id, v))),
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
    /// Trechos na ordem pedida, com o nome do arquivo.
    pub fn chunks_by_ids(&self, ids: &[i64]) -> rusqlite::Result<Vec<Chunk>> {
        let mut out = Vec::new();
        let mut statement = self.conn.prepare("SELECT c.id,c.file_id,f.name,c.page,c.text FROM file_chunks c JOIN files f ON f.id=c.file_id WHERE c.id=?1")?;
        for id in ids {
            if let Some(chunk) = statement.query_map([id], |r| Ok(Chunk { id: r.get(0)?, file_id: r.get(1)?, file_name: r.get(2)?, page: r.get(3)?, text: r.get(4)? }))?.next() {
                out.push(chunk?);
            }
        }
        Ok(out)
    }
    pub fn set_extracted(&self, id: &str, text: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE files SET extracted=?2 WHERE id=?1", params![id, text])?;
        Ok(())
    }
    /// Remove o registro e devolve o caminho relativo para apagar a cópia.
    /// Conteúdo trocado no lugar (editor da Iris): novo tamanho e hash; a extração antiga deixa de valer.
    pub fn replace_file_content(&self, id: &str, bytes: i64, sha256: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE files SET bytes=?2, sha256=?3, extracted=NULL WHERE id=?1", params![id, bytes, sha256])?;
        Ok(())
    }
    pub fn delete_file(&self, id: &str) -> rusqlite::Result<Option<String>> {
        let path: Option<String> = self.conn.query_row("SELECT path FROM files WHERE id=?1", [id], |r| r.get(0)).ok();
        self.conn.execute("DELETE FROM files WHERE id=?1", [id])?;
        Ok(path)
    }
    pub fn project_file_paths(&self, project: &str) -> rusqlite::Result<Vec<String>> {
        self.conn.prepare("SELECT path FROM files WHERE project_id=?1")?.query_map([project], |r| r.get(0))?.collect()
    }
    /// Caminhos de todos os arquivos registrados (para limpar cópias órfãs).
    pub fn file_paths(&self) -> rusqlite::Result<Vec<String>> {
        self.conn.prepare("SELECT path FROM files")?.query_map([], |r| r.get(0))?.collect()
    }
    /// Anexos escolhidos mas nunca enviados, mais antigos que `before`.
    pub fn forget_unsent_files(&self, before: i64) -> rusqlite::Result<usize> {
        self.conn.execute("DELETE FROM files WHERE kept=0 AND created_at<?1", [before])
    }
    #[cfg(test)]
    pub fn add_message(
        &self,
        id: &str,
        role: &str,
        content: &str,
        complete: bool,
    ) -> rusqlite::Result<()> {
        let parent = self.leaf(id)?;
        self.conn.execute(
            "INSERT INTO messages(conversation_id,role,content,complete,parent_id) VALUES(?1,?2,?3,?4,?5)",
            params![id, role, content, complete, parent],
        )?;
        self.conn.execute("UPDATE conversations SET leaf_id=?2 WHERE id=?1", params![id, self.conn.last_insert_rowid()])?;
        Ok(())
    }
    pub fn save_model(&self, id: &str, definition: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO models VALUES(?1,?2)",
            params![id, definition],
        )?;
        Ok(())
    }
    pub fn models(&self) -> rusqlite::Result<Vec<String>> {
        self.conn
            .prepare("SELECT definition FROM models ORDER BY rowid")?
            .query_map([], |r| r.get(0))?
            .collect()
    }
    pub fn remove_model(&self, id: &str) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM models WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn metric(
        &self,
        model: &str,
        first: Option<u64>,
        duration: u64,
        tokens: u64,
        cancelled: bool,
        timings: &serde_json::Value,
    ) -> rusqlite::Result<()> {
        let count = |key: &str| timings[key].as_i64();
        let ms = |key: &str| timings[key].as_f64();
        self.conn.execute("INSERT INTO metrics(model_id,first_token_ms,duration_ms,tokens,cancelled,prompt_tokens,cache_tokens,prompt_ms,decode_tokens,decode_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![model,first.map(|v|v as i64),duration as i64,tokens as i64,cancelled,count("prompt_n"),count("cache_n"),ms("prompt_ms"),count("predicted_n"),ms("predicted_ms")])?;
        self.conn.execute("DELETE FROM metrics WHERE id NOT IN (SELECT id FROM metrics ORDER BY id DESC LIMIT 1000)",[])?;
        Ok(())
    }
    pub fn metrics(&self) -> rusqlite::Result<Vec<serde_json::Value>> {
        let rate = |n: Option<i64>, ms: Option<f64>| match (n, ms) { (Some(n), Some(ms)) if ms > 0.0 => Some((n as f64 * 1000.0 / ms * 10.0).round() / 10.0), _ => None };
        self.conn.prepare("SELECT model_id,first_token_ms,duration_ms,tokens,cancelled,prompt_tokens,cache_tokens,prompt_ms,decode_tokens,decode_ms FROM metrics ORDER BY id DESC LIMIT 50")?.query_map([],|r| {
            let (prompt, cache, prompt_ms, decode, decode_ms) = (r.get::<_,Option<i64>>(5)?, r.get::<_,Option<i64>>(6)?, r.get::<_,Option<f64>>(7)?, r.get::<_,Option<i64>>(8)?, r.get::<_,Option<f64>>(9)?);
            Ok(serde_json::json!({"model":r.get::<_,String>(0)?,"first_token_ms":r.get::<_,Option<i64>>(1)?,"duration_ms":r.get::<_,i64>(2)?,"chunks":r.get::<_,i64>(3)?,"cancelled":r.get::<_,bool>(4)?,
                "prompt_tokens":prompt,"cache_tokens":cache,"prompt_tps":rate(prompt,prompt_ms),"decode_tps":rate(decode,decode_ms)}))
        })?.collect()
    }
    pub fn insert_fact(
        &self,
        content: &str,
        kind: &str,
        privacy: Privacy,
        origin: &str,
        conversation: Option<&str>,
        project: Option<&str>,
    ) -> rusqlite::Result<Fact> {
        let now = now();
        let fact = Fact {
            id: id(),
            content: content.chars().take(1000).collect(),
            kind: kind.into(),
            privacy,
            origin: origin.into(),
            conversation_id: conversation.map(Into::into),
            created_at: now,
            updated_at: now,
            project_id: project.map(Into::into),
        };
        self.conn.execute(
            &format!("INSERT INTO facts({FACT_COLUMNS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?7,?8)"),
            params![fact.id, fact.content, fact.kind, privacy.as_str(), fact.origin, fact.conversation_id, now, fact.project_id],
        )?;
        Ok(fact)
    }
    pub fn insert_semantic_note(&self, content: &str, model: &str, vector: &[f32]) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let fact = self.insert_fact(content, "nota", Privacy::Uncertain, "manual", None, None)?;
        self.set_vector(&fact.id, model, vector)?;
        tx.commit()
    }

    /// Altera texto e/ou privacidade; mudar o texto descarta os vetores antigos.
    pub fn update_fact(&self, id: &str, content: Option<&str>, privacy: Option<Privacy>) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let mut changed = 0;
        if let Some(content) = content {
            let content: String = content.chars().take(1000).collect();
            changed += tx.execute("UPDATE facts SET content=?2, updated_at=?3 WHERE id=?1 AND content<>?2", params![id, content, now()])?;
            if changed > 0 {
                tx.execute("DELETE FROM fact_vectors WHERE fact_id=?1", [id])?;
            }
        }
        if let Some(privacy) = privacy {
            changed += tx.execute("UPDATE facts SET privacy=?2, updated_at=?3 WHERE id=?1", params![id, privacy.as_str(), now()])?;
        }
        if changed == 0 && !tx.query_row("SELECT EXISTS(SELECT 1 FROM facts WHERE id=?1)", [id], |r| r.get::<_, bool>(0))? {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        tx.commit()
    }
    pub fn delete_fact(&self, id: &str) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("DELETE FROM facts WHERE id=?1", [id])? == 1)
    }
    fn fact_row(r: &rusqlite::Row) -> rusqlite::Result<Fact> {
        Ok(Fact {
            id: r.get(0)?,
            content: r.get(1)?,
            kind: r.get(2)?,
            privacy: Privacy::parse(&r.get::<_, String>(3)?),
            origin: r.get(4)?,
            conversation_id: r.get(5)?,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
            project_id: r.get(8)?,
        })
    }
    /// Memórias de um escopo exato (painel): as gerais ou as de um projeto.
    pub fn facts(&self, project: Option<&str>) -> rusqlite::Result<Vec<Fact>> {
        self.conn
            .prepare(&format!("SELECT {FACT_COLUMNS} FROM facts WHERE project_id IS ?1 ORDER BY updated_at DESC, rowid DESC LIMIT 5000"))?
            .query_map([project], Self::fact_row)?
            .collect()
    }
    pub fn facts_by_ids(&self, ids: &[String]) -> rusqlite::Result<Vec<Fact>> {
        let mut out = Vec::new();
        let mut statement = self.conn.prepare(&format!("SELECT {FACT_COLUMNS} FROM facts WHERE id=?1"))?;
        for id in ids {
            if let Some(fact) = statement.query_map([id], Self::fact_row)?.next() {
                out.push(fact?);
            }
        }
        Ok(out)
    }
    /// Memórias criadas automaticamente ou a pedido nesta conversa (para a nota com desfazer).
    pub fn conversation_facts(&self, conversation: &str) -> rusqlite::Result<Vec<Fact>> {
        self.conn
            .prepare(&format!("SELECT {FACT_COLUMNS} FROM facts WHERE conversation_id=?1 AND origin<>'manual' ORDER BY rowid"))?
            .query_map([conversation], Self::fact_row)?
            .collect()
    }
    pub fn set_vector(&self, fact: &str, model: &str, vector: &[f32]) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO fact_vectors VALUES(?1,?2,?3)",
            params![fact, model, memory::encode(vector)],
        )?;
        Ok(())
    }
    pub fn vectors(&self, model: &str, scope: Scope) -> rusqlite::Result<Vec<(String, Vec<f32>)>> {
        self.conn
            .prepare(&scoped("SELECT fact_id,vector FROM fact_vectors JOIN facts ON facts.id=fact_vectors.fact_id WHERE model_id=?1 AND {scope}").replace("?S1", "?2").replace("?S2", "?3").replace("?S3", "?4"))?
            .query_map(params![model, scope.project, scope.include_general, scope.all_projects], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .filter_map(|row| match row {
                Ok((id, raw)) => memory::decode(&raw).map(|v| Ok((id, v))),
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
    pub fn facts_without_vector(&self, model: &str, limit: usize) -> rusqlite::Result<Vec<Fact>> {
        self.conn
            .prepare(&format!("SELECT {FACT_COLUMNS} FROM facts WHERE NOT EXISTS(SELECT 1 FROM fact_vectors WHERE fact_id=facts.id AND model_id=?1) ORDER BY rowid LIMIT ?2"))?
            .query_map(params![model, limit as i64], Self::fact_row)?
            .collect()
    }
    pub fn search_text(&self, query: &str, limit: usize, scope: Scope) -> rusqlite::Result<Vec<String>> {
        self.conn
            .prepare(&scoped("SELECT facts.id FROM facts_fts JOIN facts ON facts.rowid=facts_fts.rowid WHERE facts_fts MATCH ?1 AND {scope} ORDER BY bm25(facts_fts) LIMIT ?2").replace("?S1", "?3").replace("?S2", "?4").replace("?S3", "?5"))?
            .query_map(params![query, limit as i64, scope.project, scope.include_general, scope.all_projects], |r| r.get(0))?
            .collect()
    }
    /// Conversa com mensagens completas ainda não processadas pela extração.
    pub fn pending_extraction(&self) -> rusqlite::Result<Option<(String, i64, i64)>> {
        self.conn
            .query_row("SELECT c.id, c.memory_cursor, MAX(m.id) FROM conversations c JOIN messages m ON m.conversation_id=c.id AND m.complete=1 GROUP BY c.id HAVING MAX(m.id)>c.memory_cursor ORDER BY MAX(m.id) LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(Some)
            .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })
    }
    /// Textos que a pessoa escreveu (mensagens dela, mais recentes primeiro), para aprender o jeito
    /// de escrever. Fora: pedidos privados (extensões) e textos muito curtos ou longos (colagens).
    pub fn user_writing(&self, limit: usize) -> rusqlite::Result<Vec<String>> {
        self.conn.prepare("SELECT content FROM messages WHERE role='user' AND (origin IS NULL OR origin<>'privado') AND length(content) BETWEEN 15 AND 800 ORDER BY id DESC LIMIT ?1")?
            .query_map(params![limit as i64], |r| r.get(0))?.collect()
    }
    pub fn turns_between(&self, conversation: &str, after: i64, until: i64, limit: usize) -> rusqlite::Result<Vec<Turn>> {
        let mut turns: Vec<Turn> = self.conn
            // Trocas privadas (pergunta e resposta de uma extensão local) não viram memória.
            // `refeita`: outra versão da mesma pergunta ou resposta (pedido refeito ou pergunta reescrita).
            .prepare("SELECT role,content,EXISTS(SELECT 1 FROM messages s WHERE s.conversation_id=m.conversation_id AND s.role=m.role AND s.parent_id IS m.parent_id AND s.id<m.id)
                FROM messages m WHERE conversation_id=?1 AND id>?2 AND id<=?3 AND complete=1
                AND COALESCE(origin,'')<>'privado' AND NOT EXISTS(SELECT 1 FROM messages a WHERE a.conversation_id=m.conversation_id AND a.parent_id=m.id AND a.origin='privado')
                ORDER BY id DESC LIMIT ?4")?
            .query_map(params![conversation, after, until, limit as i64], |r| Ok(Turn { role: r.get(0)?, content: r.get(1)?, refeita: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?;
        turns.reverse();
        Ok(turns)
    }
    /// Conversa recente (entre as `recentes` com mensagens mais novas) cujo resumo está atrás da
    /// última mensagem completa, com pelo menos duas perguntas: (id, última mensagem).
    pub fn pending_summary(&self, recentes: usize) -> rusqlite::Result<Option<(String, i64)>> {
        self.conn.query_row("SELECT c.id, MAX(m.id) AS ultima FROM conversations c JOIN messages m ON m.conversation_id=c.id AND m.complete=1
                LEFT JOIN conversation_summaries s ON s.conversation_id=c.id
                GROUP BY c.id HAVING SUM(m.role='user')>=2 AND MAX(m.id)>COALESCE(MAX(s.cursor),0)
                    AND MAX(m.id)>=COALESCE((SELECT MIN(u) FROM (SELECT MAX(id) AS u FROM messages WHERE complete=1 GROUP BY conversation_id ORDER BY u DESC LIMIT ?1)),0)
                ORDER BY ultima DESC LIMIT 1", [recentes as i64], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(Some)
            .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })
    }
    /// Resumos do escopo exato (painel): (conversa, título, resumo, atualizado em).
    pub fn summaries(&self, project: Option<&str>) -> rusqlite::Result<Vec<(String, String, String, i64)>> {
        self.conn.prepare("SELECT c.id,c.title,s.summary,s.updated_at FROM conversation_summaries s JOIN conversations c ON c.id=s.conversation_id
                WHERE s.summary<>'' AND c.project_id IS ?1 ORDER BY s.updated_at DESC LIMIT 500")?
            .query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect()
    }
    /// Esquece o resumo: fica vazio até a conversa ter mensagens novas.
    pub fn forget_summary(&self, conversation: &str) -> rusqlite::Result<bool> {
        self.conn.execute("DELETE FROM summary_vectors WHERE conversation_id=?1", [conversation])?;
        Ok(self.conn.execute("UPDATE conversation_summaries SET summary='' WHERE conversation_id=?1 AND summary<>''", [conversation])? > 0)
    }
    #[cfg(test)]
    pub fn conn_resumo(&self, conversation: &str) -> String {
        self.conn.query_row("SELECT summary FROM conversation_summaries WHERE conversation_id=?1", [conversation], |r| r.get(0)).unwrap_or_default()
    }
    /// Trechos de conversas antigas que citam as palavras do pedido (sem a conversa atual, só do
    /// escopo visível, sem trocas privadas): (título, papel, trecho), das conversas mais parecidas.
    pub fn search_messages(&self, query: &str, scope: Scope, except: &str, limit: usize) -> rusqlite::Result<Vec<(String, String, String)>> {
        self.conn
            .prepare(&scoped(&format!("SELECT {TITULO_NO_ESCOPO}, m.role, snippet(messages_fts, 0, '', '', '…', 40) FROM messages_fts
                JOIN messages m ON m.id=messages_fts.rowid JOIN conversations c ON c.id=m.conversation_id LEFT JOIN projects p ON p.id=c.project_id
                WHERE messages_fts MATCH ?1 AND c.id<>?4 AND m.complete=1 AND COALESCE(m.origin,'')<>'privado'
                    AND NOT EXISTS(SELECT 1 FROM messages a WHERE a.conversation_id=m.conversation_id AND a.parent_id=m.id AND a.origin='privado')
                    AND {{scope}}
                ORDER BY bm25(messages_fts) LIMIT ?5")).replace("?S1", "?2").replace("?S2", "?3").replace("?S3", "?6"))?
            .query_map(params![query, scope.project, scope.include_general, except, limit as i64, scope.all_projects], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }
    pub fn save_summary(&self, conversation: &str, summary: &str, cursor: i64) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM summary_vectors WHERE conversation_id=?1", [conversation])?;
        tx.execute("INSERT INTO conversation_summaries(conversation_id,summary,cursor,updated_at) VALUES(?1,?2,?3,?4)
            ON CONFLICT(conversation_id) DO UPDATE SET summary=excluded.summary, cursor=excluded.cursor, updated_at=excluded.updated_at",
            params![conversation, summary, cursor, now()])?;
        tx.commit()
    }
    /// Resumos sem vetor deste modelo: (conversa, resumo).
    pub fn summaries_without_vector(&self, model: &str, limit: usize) -> rusqlite::Result<Vec<(String, String)>> {
        self.conn.prepare("SELECT conversation_id,summary FROM conversation_summaries s WHERE summary<>'' AND NOT EXISTS(SELECT 1 FROM summary_vectors v WHERE v.conversation_id=s.conversation_id AND v.model_id=?1) LIMIT ?2")?
            .query_map(params![model, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }
    pub fn set_summary_vector(&self, conversation: &str, model: &str, vector: &[f32]) -> rusqlite::Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO summary_vectors(conversation_id,model_id,vector) VALUES(?1,?2,?3)", params![conversation, model, memory::encode(vector)])?;
        Ok(())
    }
    /// Resumos visíveis a partir desta conversa (mesmo projeto e, com `include_general`, os gerais),
    /// sem ela mesma: (conversa, título, resumo, vetor).
    pub fn summary_vectors(&self, model: &str, scope: Scope, except: &str) -> rusqlite::Result<Vec<(String, String, String, Vec<f32>)>> {
        self.conn
            .prepare(&scoped(&format!("SELECT c.id,{TITULO_NO_ESCOPO},s.summary,v.vector FROM summary_vectors v JOIN conversation_summaries s ON s.conversation_id=v.conversation_id
                JOIN conversations c ON c.id=s.conversation_id LEFT JOIN projects p ON p.id=c.project_id WHERE v.model_id=?1 AND c.id<>?4 AND {{scope}}")).replace("?S1", "?2").replace("?S2", "?3").replace("?S3", "?5"))?
            .query_map(params![model, scope.project, scope.include_general, except, scope.all_projects], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Vec<u8>>(3)?)))?
            .filter_map(|row| match row {
                Ok((id, title, summary, raw)) => memory::decode(&raw).map(|v| Ok((id, title, summary, v))),
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
    pub fn extraction_range(&self, conversation: &str) -> rusqlite::Result<Option<(i64, i64)>> {
        self.conn.query_row("SELECT c.memory_cursor, MAX(m.id) FROM conversations c JOIN messages m ON m.conversation_id=c.id AND m.complete=1 WHERE c.id=?1 GROUP BY c.id HAVING MAX(m.id)>c.memory_cursor", [conversation], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(Some)
            .or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(None) } else { Err(e) })
    }
    pub fn set_memory_cursor(&self, conversation: &str, cursor: i64) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE conversations SET memory_cursor=MAX(memory_cursor,?2) WHERE id=?1", params![conversation, cursor])?;
        Ok(())
    }
    pub fn import_legacy(&self, source: &Path) -> rusqlite::Result<usize> {
        let legacy =
            Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut statement = legacy.prepare("SELECT role,content FROM messages ORDER BY id")?;
        let rows =
            statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let tx = self.conn.unchecked_transaction()?;
        let conversation = id();
        tx.execute(
            "INSERT INTO conversations(id,title) VALUES(?1,'Histórico importado')",
            [&conversation],
        )?;
        let mut count = 0;
        for row in rows {
            let (role, content) = row?;
            if !matches!(role.as_str(), "user" | "assistant") || content.trim().is_empty() {
                continue;
            }
            tx.execute(
                "INSERT INTO messages(conversation_id,role,content,complete) VALUES(?1,?2,?3,1)",
                params![conversation, role, content],
            )?;
            count += 1;
        }
        tx.commit()?;
        Ok(count)
    }
    pub fn backup(&self, destination: &Path) -> rusqlite::Result<()> {
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(destination)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.conn
            .backup("main", destination, rusqlite::backup::NO_PROGRESS)
    }
    #[cfg(test)]
    pub fn version(&self) -> rusqlite::Result<u32> {
        self.conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn historico_inteiro_e_buscado_por_palavras_no_escopo() {
        let root = std::env::temp_dir().join(format!("ayla-historico-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let turno = |c: &str, p: &str, r: &str, o: Option<&str>| db.save_turn(c, db.placement(c, None, None).unwrap().0, p, r, true, &[], &[], o).unwrap();
        let antiga = db.create_conversation("Jardim vertical", None).unwrap();
        turno(&antiga.id, "como faço um jardim vertical com garrafas pet?", "Use garrafas cortadas presas num estrado de madeira.", None);
        let privada = db.create_conversation("Segredo", None).unwrap();
        turno(&privada.id, "garrafas pet escondidas", "resposta privada", Some("privado"));
        let projeto = db.create_project("P", "").unwrap();
        let doprojeto = db.create_conversation("No projeto", Some(&projeto.id)).unwrap();
        turno(&doprojeto.id, "garrafas pet no projeto", "ok", None);
        let atual = db.create_conversation("Agora", None).unwrap();
        turno(&atual.id, "lembra das garrafas pet?", "…", None);
        let q = crate::core::memory::fts_query("lembra do jardim com garrafas pet").unwrap();
        let achados = db.search_messages(&q, Scope::visible(None), &atual.id, 8).unwrap();
        let titulos: std::collections::BTreeSet<&str> = achados.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(titulos.into_iter().collect::<Vec<_>>(), vec!["Jardim vertical"], "sem a atual, a privada e a do projeto");
        assert!(achados.iter().any(|a| a.2.to_lowercase().contains("garrafas")));
        // Dentro do projeto: as dele e as gerais.
        let no_projeto: std::collections::BTreeSet<String> = db.search_messages(&q, Scope::visible(Some(&projeto.id)), "x", 8).unwrap().into_iter().map(|a| a.0).collect();
        assert!(no_projeto.contains("No projeto") && no_projeto.contains("Jardim vertical") && !no_projeto.contains("Segredo"));
        // Respostas fora de projeto também acham as conversas dos projetos, com o nome do projeto.
        let lembradas: std::collections::BTreeSet<String> = db.search_messages(&q, Scope::recall(None), &atual.id, 8).unwrap().into_iter().map(|a| a.0).collect();
        assert!(lembradas.contains("Projeto P › No projeto") && lembradas.contains("Jardim vertical") && !lembradas.contains("Segredo"));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resumos_de_conversas_pendentes_escopo_e_vetores() {
        let root = std::env::temp_dir().join(format!("ayla-resumos-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let turno = |c: &str, p: &str| db.save_turn(c, db.placement(c, None, None).unwrap().0, p, "ok", true, &[], &[], None).unwrap();
        let curta = db.create_conversation("só oi", None).unwrap();
        turno(&curta.id, "oi");
        assert_eq!(db.pending_summary(200).unwrap(), None, "uma pergunta só não vira resumo");
        let geral = db.create_conversation("RPG", None).unwrap();
        turno(&geral.id, "habilidades sem traço"); turno(&geral.id, "e a do Barth?");
        let projeto = db.create_project("Wilderfeast", "").unwrap();
        let do_projeto = db.create_conversation("Mapa", Some(&projeto.id)).unwrap();
        turno(&do_projeto.id, "mapa da vila"); turno(&do_projeto.id, "e o rio?");
        // A mais recente primeiro; resumida, sai da fila até ter mensagem nova.
        let (c, ultima) = db.pending_summary(200).unwrap().unwrap();
        assert_eq!(c, do_projeto.id);
        db.save_summary(&c, "Mapa da vila e do rio.", ultima).unwrap();
        let (c2, ultima2) = db.pending_summary(200).unwrap().unwrap();
        assert_eq!(c2, geral.id);
        db.save_summary(&c2, "Habilidades sem traço; Vontade do Barth.", ultima2).unwrap();
        assert_eq!(db.pending_summary(200).unwrap(), None);
        // Só as mais recentes entram na fila.
        turno(&geral.id, "mais uma");
        assert_eq!(db.pending_summary(1).unwrap().map(|p| p.0), Some(geral.id.clone()));
        turno(&do_projeto.id, "mais outra");
        assert_eq!(db.pending_summary(1).unwrap().map(|p| p.0), Some(do_projeto.id.clone()));
        // Vetores: refeito o resumo, o vetor antigo sai.
        for (c, _) in db.summaries_without_vector("m", 10).unwrap() { db.set_summary_vector(&c, "m", &[1.0, 0.0]).unwrap(); }
        assert!(db.summaries_without_vector("m", 10).unwrap().is_empty());
        // Fora do projeto: só as gerais, sem a conversa atual; no projeto: as dele e as gerais.
        let fora: Vec<String> = db.summary_vectors("m", Scope::visible(None), "nenhuma").unwrap().into_iter().map(|r| r.1).collect();
        assert_eq!(fora, vec!["RPG".to_string()]);
        assert!(db.summary_vectors("m", Scope::visible(None), &geral.id).unwrap().is_empty());
        let mut dentro: Vec<String> = db.summary_vectors("m", Scope::visible(Some(&projeto.id)), "nenhuma").unwrap().into_iter().map(|r| r.1).collect();
        dentro.sort();
        assert_eq!(dentro, vec!["Mapa".to_string(), "RPG".to_string()]);
        let mut lembradas: Vec<String> = db.summary_vectors("m", Scope::recall(None), "nenhuma").unwrap().into_iter().map(|r| r.1).collect();
        lembradas.sort();
        assert_eq!(lembradas, vec![format!("Projeto {} › Mapa", projeto.name), "RPG".to_string()], "fora do projeto, marcada com o nome dele");
        assert_eq!(db.summaries(None).unwrap().iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), vec!["RPG"]);
        assert!(db.forget_summary(&do_projeto.id).unwrap());
        assert!(db.summaries(Some(&projeto.id)).unwrap().is_empty());
        db.save_summary(&geral.id, "novo", 99).unwrap();
        assert_eq!(db.summaries_without_vector("m", 10).unwrap(), vec![(geral.id.clone(), "novo".to_string())]);
        // Apagar a conversa leva o resumo.
        db.conn.execute("DELETE FROM conversations WHERE id=?1", [&geral.id]).unwrap();
        assert_eq!(db.conn.query_row("SELECT count(*) FROM conversation_summaries WHERE conversation_id=?1", [&geral.id], |r| r.get::<_, i64>(0)).unwrap(), 0);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn extracao_ve_resposta_refeita_e_pergunta_reescrita() {
        let root = std::env::temp_dir().join(format!("ayla-refeita-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let chat = db.create_conversation("t", None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "reescreve o gancho", "só o começo", true, &[], &[], None).unwrap();
        let pergunta: i64 = db.conn.query_row("SELECT id FROM messages WHERE role='user'", [], |r| r.get(0)).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, Some(pergunta)).unwrap().0, "reescreve o gancho", "o gancho inteiro", true, &[], &[], None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, Some(pergunta), None).unwrap().0, "reescreve o gancho inteiro", "inteiro", true, &[], &[], None).unwrap();
        let turnos = db.turns_between(&chat.id, 0, i64::MAX, 20).unwrap();
        let marcas: Vec<(&str, &str, bool)> = turnos.iter().map(|t| (t.role.as_str(), t.content.as_str(), t.refeita)).collect();
        assert_eq!(marcas, vec![
            ("user", "reescreve o gancho", false),
            ("assistant", "só o começo", false),
            ("assistant", "o gancho inteiro", true),
            ("user", "reescreve o gancho inteiro", true),
            ("assistant", "inteiro", false),
        ]);
        let pedido = crate::core::memory::extraction_request(&turnos, &[]);
        let conversa = pedido[1]["content"].as_str().unwrap();
        assert!(conversa.contains("Ayla [resposta refeita") && conversa.contains("Usuário [reescreveu a pergunta]"));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn metrics_keep_prompt_reading_and_generation_apart() {
        let root = std::env::temp_dir().join(format!("ayla-metrics-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        assert_eq!(db.version().unwrap(), SCHEMA);
        let timings = serde_json::json!({"cache_n":7423,"prompt_n":17,"prompt_ms":8.5,"predicted_n":256,"predicted_ms":3657.0});
        db.metric("gemma", Some(50), 3700, 200, false, &timings).unwrap();
        db.metric("nuvem", Some(900), 4000, 80, false, &serde_json::Value::Null).unwrap();
        let list = db.metrics().unwrap();
        assert_eq!(list[1]["prompt_tps"], 2000.0);
        assert_eq!(list[1]["decode_tps"], 70.0);
        assert_eq!(list[1]["cache_tokens"], 7423);
        assert!(list[0]["prompt_tps"].is_null() && list[0]["decode_tps"].is_null(), "resposta sem tempos do motor");
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_import_preserves_source_and_backup_restores_native_data() {
        let root = std::env::temp_dir().join(format!("ayla-store-contract-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("legacy.db");
        let legacy = Connection::open(&source).unwrap();
        legacy.execute_batch("CREATE TABLE messages(id INTEGER PRIMARY KEY,role TEXT,content TEXT); INSERT INTO messages VALUES(1,'user','legacy fixture'),(2,'assistant',''),(3,'assistant','answer');").unwrap();
        drop(legacy);
        let original = std::fs::read(&source).unwrap();
        let db = Store::open(&root.join("native.db")).unwrap();
        assert_eq!(db.import_legacy(&source).unwrap(), 2);
        assert_eq!(original, std::fs::read(&source).unwrap());
        let backup = root.join("backup.db");
        db.backup(&backup).unwrap();
        let restored = Store::open(&backup).unwrap();
        let count: i64 = restored
            .conn
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
        assert!(db.backup(&backup).is_err());
        drop(restored);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn migrations_are_idempotent_and_conversations_are_isolated() {
        let path = std::env::temp_dir().join(format!("ayla-store-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let a = db.create_conversation("A", None).unwrap();
        let b = db.create_conversation("B", None).unwrap();
        db.add_message(&a.id, "user", "apenas A", true).unwrap();
        db.add_message(&a.id, "assistant", "parcial", false)
            .unwrap();
        db.add_message(&b.id, "user", "apenas B", true).unwrap();
        assert_eq!(db.context(&a.id, db.leaf(&a.id).unwrap(), 10, 100).unwrap().len(), 1);
        assert!(!serde_json::to_string(&db.context(&a.id, db.leaf(&a.id).unwrap(), 10, 100).unwrap())
            .unwrap()
            .contains("B"));
        assert!(db.context(&a.id, db.leaf(&a.id).unwrap(), 10, 1).unwrap().is_empty());
        assert!(!db.consent(&a.id).unwrap());
        drop(db);
        assert_eq!(Store::open(&path).unwrap().version().unwrap(), SCHEMA);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn v1_database_is_backed_up_and_migrated_without_reprocessing_history() {
        let root = std::env::temp_dir().join(format!("ayla-v2-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("ayla.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE conversations(id TEXT PRIMARY KEY, title TEXT NOT NULL, cloud_consent INTEGER NOT NULL DEFAULT 0);
                CREATE TABLE messages(id INTEGER PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, role TEXT NOT NULL, content TEXT NOT NULL, complete INTEGER NOT NULL);
                CREATE TABLE models(id TEXT PRIMARY KEY, definition TEXT NOT NULL);
                CREATE TABLE metrics(id INTEGER PRIMARY KEY, model_id TEXT NOT NULL, first_token_ms INTEGER, duration_ms INTEGER NOT NULL, tokens INTEGER NOT NULL, cancelled INTEGER NOT NULL);
                CREATE TABLE memories(id TEXT PRIMARY KEY, content TEXT NOT NULL, model_id TEXT NOT NULL, vector TEXT NOT NULL);
                INSERT INTO conversations(id,title) VALUES('c','antiga');
                INSERT INTO messages(conversation_id,role,content,complete) VALUES('c','user','moro em Fortaleza',1);
                INSERT INTO memories VALUES('n','Nota antiga sobre café','m','[0.1,0.2]');
                PRAGMA user_version=1;").unwrap();
        }
        let db = Store::open(&path).unwrap();
        assert_eq!(db.version().unwrap(), SCHEMA);
        let backups: Vec<_> = std::fs::read_dir(root.join("backups")).unwrap().flatten().collect();
        assert_eq!(backups.len(), 1);
        let old = Connection::open(backups[0].path()).unwrap();
        assert_eq!(old.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)).unwrap(), 1);
        let facts = db.facts(None).unwrap();
        assert_eq!((facts.len(), facts[0].origin.as_str(), facts[0].privacy), (1, "manual", Privacy::Uncertain));
        // Vetores antigos não são reaproveitados; serão recalculados com o modelo atual.
        assert_eq!(db.facts_without_vector("m", 10).unwrap().len(), 1);
        assert!(db.pending_extraction().unwrap().is_none());
        db.add_message("c", "user", "lembre que tenho uma gata", true).unwrap();
        let (conversation, cursor, until) = db.pending_extraction().unwrap().unwrap();
        assert_eq!((conversation.as_str(), cursor), ("c", 1));
        assert_eq!(db.turns_between("c", cursor, until, 10).unwrap().len(), 1);
        db.set_memory_cursor("c", until).unwrap();
        db.set_memory_cursor("c", 0).unwrap();
        assert!(db.pending_extraction().unwrap().is_none() && db.extraction_range("c").unwrap().is_none());
        drop(db);
        assert_eq!(Store::open(&path).unwrap().version().unwrap(), SCHEMA);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn athena_indexa_busca_na_pasta_e_reindexa() {
        let path = std::env::temp_dir().join(format!("ayla-athena-idx-{}.db", id()));
        let db = Store::open(&path).unwrap();
        db.index_note("/notas/Treino.md", 10, 5, &["Agachamento e supino na segunda.".into()]).unwrap();
        db.index_note("/outra/Treino.md", 10, 5, &["Supino na outra pasta.".into()]).unwrap();
        let hits = db.search_notes("\"supino\"", "/notas/", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "/notas/Treino.md");
        assert!(hits[0].1.contains("«supino»"), "{}", hits[0].1);
        db.index_note("/notas/Treino.md", 20, 6, &["Corrida no sábado.".into()]).unwrap();
        assert!(db.search_notes("\"supino\"", "/notas/", 10).unwrap().is_empty(), "reindexada");
        assert_eq!(db.note_stamps().unwrap()["/notas/Treino.md"], (20, 6));
        let ids = db.search_note_chunks("\"corrida\"", "/notas/", 5).unwrap();
        db.set_note_vector(ids[0], "emb", &[1.0, 0.0]).unwrap();
        assert_eq!(db.note_vectors_by_note("emb", "/notas/").unwrap().len(), 1);
        assert_eq!(db.note_chunks_by_ids(&ids).unwrap()[0].1, "Corrida no sábado.");
        db.forget_note("/notas/Treino.md").unwrap();
        assert!(db.note_chunks_by_ids(&ids).unwrap().is_empty() && db.note_vectors_by_note("emb", "/notas/").unwrap().is_empty());
        drop(db);
        for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
    }
    #[test]
    fn urgente_espera_o_feito_e_volta_depois_de_adiado() {
        let path = std::env::temp_dir().join(format!("ayla-urgente-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let item = Reminder { id: id(), text: "remédio".into(), due: 1_000, repeat: "daily".into(), conversation_id: None, start: 1_000, all_day: false, notify: true, fired: false, alerts: vec![0], days: 1, free: false, urgent: true };
        db.save_event(&item).unwrap();
        assert!(db.events().unwrap()[0].urgent);
        assert!(db.urgent_pending(None).unwrap().is_empty(), "antes de avisar, nada no modal");
        db.urgent_fired(&item.id, 1_000).unwrap();
        assert_eq!(db.urgent_pending(Some(1_001)).unwrap()[0].1, 1_000);
        db.urgent_snooze(&item.id, 2_000).unwrap();
        assert!(db.urgent_pending(Some(1_500)).unwrap().is_empty(), "adiado some até a hora");
        assert_eq!(db.urgent_pending(Some(2_000)).unwrap().len(), 1, "e volta depois");
        assert_eq!(db.urgent_pending(None).unwrap().len(), 1, "continua à espera mesmo adiado");
        db.urgent_done(&item.id).unwrap();
        assert!(db.urgent_pending(None).unwrap().is_empty());
        assert_eq!(db.events().unwrap()[0].repeat, "daily", "Feito encerra só a ocorrência");
        db.urgent_fired(&item.id, 87_400).unwrap();
        db.save_event(&Reminder { urgent: false, ..item.clone() }).unwrap();
        assert!(db.urgent_pending(None).unwrap().is_empty(), "deixar de ser urgente tira do modal");
        let plain = Reminder { id: id(), alerts: vec![], urgent: true, ..item.clone() };
        db.save_event(&plain).unwrap();
        assert!(!db.events().unwrap().iter().find(|r| r.id == plain.id).unwrap().urgent, "evento sem aviso não é urgente");
        drop(db);
        for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
    }
    #[test]
    fn lembretes_vencem_reagendam_e_saem() {
        let path = std::env::temp_dir().join(format!("ayla-lembretes-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let later = db.add_reminder("regar as plantas", 2_000, "daily", None).unwrap();
        let soon = db.add_reminder("ligar pro médico", 1_000, "none", None).unwrap();
        assert_eq!(db.reminders(None).unwrap().iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["ligar pro médico", "regar as plantas"]);
        assert_eq!(db.reminders(Some(1_500)).unwrap(), vec![soon.clone()]);
        assert!(db.reschedule_reminder(&later.id, 90_000).unwrap());
        assert!(db.delete_reminder(&soon.id).unwrap());
        assert!(db.reminders(Some(5_000)).unwrap().is_empty());
        assert_eq!(db.reminders(None).unwrap()[0].due, 90_000);
        // Calendário: o único que avisou continua nos eventos; o evento sem aviso nunca avisa.
        let once = db.add_reminder("dentista", 3_000, "none", None).unwrap();
        assert!(db.mark_fired(&once.id).unwrap());
        let quiet = Reminder { id: id(), text: "feriado".into(), due: 1_000, repeat: "yearly".into(), conversation_id: None, start: 1_000, all_day: true, notify: false, fired: false, alerts: vec![], days: 1, free: false, urgent: false };
        db.save_event(&quiet).unwrap();
        assert_eq!(db.reminders(Some(10_000)).unwrap().iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), Vec::<&str>::new());
        let all = db.events().unwrap();
        assert_eq!(all.len(), 3);
        assert!(all.iter().any(|r| r.id == once.id && r.fired && r.start == 3_000));
        let edited = Reminder { text: "feriado nacional".into(), ..quiet.clone() };
        db.save_event(&edited).unwrap();
        assert_eq!(db.events().unwrap().iter().filter(|r| r.id == quiet.id).map(|r| r.text.as_str()).collect::<Vec<_>>(), ["feriado nacional"]);
        // Período de vários dias, marcado como livre, volta igual.
        let vacation = Reminder { id: id(), text: "férias".into(), days: 11, free: true, ..quiet.clone() };
        db.save_event(&vacation).unwrap();
        assert_eq!(db.events().unwrap().into_iter().find(|r| r.id == vacation.id), Some(vacation));
        drop(db);
        for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
    }
    #[test]
    fn conversa_marcada_como_nao_lida() {
        let path = std::env::temp_dir().join(format!("ayla-unread-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let chat = db.create_conversation("Viagem", None).unwrap();
        assert!(!db.conversations(None).unwrap()[0].unread, "começa lida");
        assert!(db.set_unread(&chat.id, true).unwrap());
        assert!(db.conversations(None).unwrap()[0].unread);
        assert!(db.set_unread(&chat.id, false).unwrap());
        assert!(!db.conversations(None).unwrap()[0].unread);
        assert!(!db.set_unread("nao-existe", true).unwrap());
        drop(db);
        for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
    }

    #[test]
    fn anexo_por_referencia_sem_copia() {
        let path = std::env::temp_dir().join(format!("ayla-ref-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        // Imagem salva em Arquivos (fica) e um anexo novo da caixa de mensagem.
        let saved = FileInfo { id: "img".into(), name: "a.jpg".into(), kind: Kind::Image, bytes: 3, created_at: 1, conversation_id: None, project_id: None, message_id: None, path: "files/img/a.jpg".into(), extracted: None };
        let pending = FileInfo { id: "anexo".into(), name: "b.jpg".into(), path: "files/anexo/b.jpg".into(), ..saved.clone() };
        db.insert_file(&saved, "sha-a", true).unwrap();
        db.insert_file(&pending, "sha-b", false).unwrap();
        assert_eq!(db.file_by_sha("sha-a").unwrap().map(|(f, kept)| (f.id, kept)), Some(("img".to_string(), true)));
        // A mesma imagem salva em duas mensagens: só referências, ela continua em Arquivos.
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "coloca de wallpaper", "ok", true, &["img".into(), "anexo".into()], &[], None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "e de novo", "ok", true, &["img".into()], &[], None).unwrap();
        let users: Vec<Vec<String>> = db.messages(&chat.id).unwrap().into_iter().filter(|m| m.role == "user").map(|m| m.attachments.into_iter().map(|f| f.id).collect()).collect();
        assert_eq!(users, [vec!["img".to_string(), "anexo".to_string()], vec!["img".to_string()]]);
        assert_eq!(db.file("img").unwrap().unwrap().conversation_id, None, "a salva não vira da conversa");
        assert_eq!(db.file("anexo").unwrap().unwrap().conversation_id.as_deref(), Some(chat.id.as_str()), "o anexo novo é da conversa");
        assert_eq!(db.project_files(None).unwrap().iter().filter(|f| f.id == "img").count(), 1);
        // Levada para uma pasta do sistema: sai da Iris e de Arquivos, mas o anexo continua apontando.
        assert!(db.set_file_path("img", "/home/x/Pictures/Wallpapers/a.jpg").unwrap());
        assert!(!db.media_files().unwrap().iter().any(|(f, ..)| f.id == "img"));
        assert!(!db.project_files(None).unwrap().iter().any(|f| f.id == "img"));
        assert!(db.file_by_sha("sha-a").unwrap().is_none(), "fora dos dados da Ayla não conta como cópia guardada");
        let first = db.messages(&chat.id).unwrap().into_iter().find(|m| m.role == "user").unwrap();
        assert_eq!(first.attachments[0].path, "/home/x/Pictures/Wallpapers/a.jpg");
        drop(db);
        for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
    }

    #[test]
    fn iris_indexa_busca_no_escopo_e_apaga_com_o_arquivo() {
        let path = std::env::temp_dir().join(format!("ayla-iris-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let file = |id: &str, name: &str| FileInfo { id: id.into(), name: name.into(), kind: Kind::Pdf, bytes: 1, created_at: 0, conversation_id: None, project_id: None, message_id: None, path: format!("files/{id}/{name}"), extracted: None };
        db.insert_file(&file("a", "contrato.pdf"), "sha", true).unwrap();
        db.insert_file(&file("b", "outro.pdf"), "sha", true).unwrap();
        assert!(!db.indexed("a").unwrap());
        db.index_file("a", &[(Some(1), "Partes e objeto".into()), (Some(3), "O prazo de entrega é 12 de março.".into())]).unwrap();
        db.index_file("b", &[(None, "O prazo do outro documento é abril.".into())]).unwrap();
        db.index_file("b", &[]).unwrap();
        assert!(db.indexed("a").unwrap() && db.indexed("b").unwrap(), "sem texto também conta como indexado");
        let only_a = vec!["a".to_string()];
        let hits = db.search_chunks("\"prazo\"", &only_a, 5).unwrap();
        assert_eq!(hits.len(), 1);
        let chunk = &db.chunks_by_ids(&hits).unwrap()[0];
        assert_eq!((chunk.file_name.as_str(), chunk.page), ("contrato.pdf", Some(3)));
        assert!(db.search_chunks("\"prazo\"", &["b".to_string()], 5).unwrap().is_empty(), "trechos antigos substituídos");
        assert!(db.search_chunks("\"marco\"", &only_a, 5).unwrap().len() == 1, "sem acentos na busca");
        assert_eq!(db.chunks_without_vector("emb", &only_a, 10).unwrap().len(), 2);
        db.set_chunk_vector(chunk.id, "emb", &[1.0, 0.0]).unwrap();
        assert_eq!(db.chunk_vectors("emb", &only_a).unwrap().len(), 1);
        assert_eq!(db.chunks_without_vector("emb", &only_a, 10).unwrap().len(), 1);
        db.delete_file("a").unwrap();
        assert!(db.chunks_by_ids(&hits).unwrap().is_empty());
        assert!(db.search_chunks("\"prazo\"", &only_a, 5).unwrap().is_empty() && !db.indexed("a").unwrap());
        drop(db);
        for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
    }
    #[test]
    fn migracao_v11_mantem_lembretes_como_itens_do_calendario() {
        let root = std::env::temp_dir().join(format!("ayla-v11-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("ayla.db");
        {
            let db = Store::open(&path).unwrap();
            db.conn.execute_batch("ALTER TABLE projects DROP COLUMN folder; ALTER TABLE projects DROP COLUMN icon; ALTER TABLE projects DROP COLUMN color; DROP INDEX messages_parent; ALTER TABLE messages DROP COLUMN parent_id; ALTER TABLE messages DROP COLUMN files_from; ALTER TABLE conversations DROP COLUMN leaf_id; ALTER TABLE reminders DROP COLUMN alerts; ALTER TABLE reminders DROP COLUMN start; ALTER TABLE reminders DROP COLUMN all_day; ALTER TABLE reminders DROP COLUMN notify; ALTER TABLE reminders DROP COLUMN fired; ALTER TABLE reminders DROP COLUMN days; ALTER TABLE reminders DROP COLUMN free; ALTER TABLE reminders DROP COLUMN urgent; ALTER TABLE reminders DROP COLUMN urgent_pending; ALTER TABLE reminders DROP COLUMN urgent_snooze;
                INSERT INTO reminders VALUES('r1','regar as plantas',5000,'daily',1,NULL); PRAGMA user_version=10;").unwrap();
        }
        let db = Store::open(&path).unwrap();
        assert_eq!(db.version().unwrap(), SCHEMA);
        let item = db.reminders(None).unwrap().pop().unwrap();
        assert_eq!((item.start, item.due, item.notify, item.fired, item.all_day, item.alerts), (5000, 5000, true, false, false, vec![0]), "início = próximo aviso; aviso na hora");
        assert!(std::fs::read_dir(root.join("backups")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(&format!("ayla-antes-v{SCHEMA}-"))));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn extras_da_resposta_voltam_ao_reabrir_e_migracao_v9_preserva_conversas() {
        let root = std::env::temp_dir().join(format!("ayla-extras-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("ayla.db");
        let db = Store::open(&path).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "antes", "resposta antiga", true, &[], &[], None).unwrap();
        db.conn.execute_batch("ALTER TABLE projects DROP COLUMN folder; ALTER TABLE projects DROP COLUMN icon; ALTER TABLE projects DROP COLUMN color; DROP INDEX messages_parent; ALTER TABLE messages DROP COLUMN parent_id; ALTER TABLE messages DROP COLUMN files_from; ALTER TABLE conversations DROP COLUMN leaf_id; ALTER TABLE reminders DROP COLUMN alerts; ALTER TABLE reminders DROP COLUMN start; ALTER TABLE reminders DROP COLUMN all_day; ALTER TABLE reminders DROP COLUMN notify; ALTER TABLE reminders DROP COLUMN fired; ALTER TABLE reminders DROP COLUMN days; ALTER TABLE reminders DROP COLUMN free; ALTER TABLE reminders DROP COLUMN urgent; ALTER TABLE reminders DROP COLUMN urgent_pending; ALTER TABLE reminders DROP COLUMN urgent_snooze; ALTER TABLE metrics DROP COLUMN prompt_tokens; ALTER TABLE metrics DROP COLUMN cache_tokens; ALTER TABLE metrics DROP COLUMN prompt_ms; ALTER TABLE metrics DROP COLUMN decode_tokens; ALTER TABLE metrics DROP COLUMN decode_ms; ALTER TABLE messages DROP COLUMN extras; PRAGMA user_version=8;").unwrap();
        drop(db);
        let db = Store::open(&path).unwrap();
        assert!(std::fs::read_dir(root.join("backups")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(&format!("ayla-antes-v{SCHEMA}-"))), "backup antes da migração");
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "busca imagens de gato", "Encontrei 1 imagem", true, &[], &[], None).unwrap();
        db.set_last_reply_extras(&chat.id, r#"{"images":{"query":"gato","items":[{"id":"1"}],"links":[]},"sources":[{"id":"artigo:0","name":"[1] X","pages":[],"url":"https://doi.org/1"}]}"#).unwrap();
        drop(db);
        let messages = Store::open(&path).unwrap().messages(&chat.id).unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[1].extras, None, "respostas antigas seguem sem extras");
        let extras = messages[3].extras.as_ref().unwrap();
        assert_eq!((extras["images"]["query"].as_str(), extras["sources"][0]["url"].as_str()), (Some("gato"), Some("https://doi.org/1")));
        assert_eq!(messages[2].extras, None, "só a resposta recebe");
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn nota_reescrita_espera_uma_escolha_so() {
        let root = std::env::temp_dir().join(format!("ayla-nota-escolha-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "corrige o gancho", "# Gancho", true, &[], &[], None).unwrap();
        db.set_last_reply_extras(&chat.id, &serde_json::json!({"nota_escolha":{"original":"/v/Gancho 10.2.md","titulo":"Gancho 10.2","texto":"# Gancho"}}).to_string()).unwrap();
        assert!(db.nota_escolha_pendente(&chat.id, "/v/Outra.md").unwrap().is_none());
        let (mensagem, mut extras) = db.nota_escolha_pendente(&chat.id, "/v/Gancho 10.2.md").unwrap().expect("a escolha pendente");
        extras["nota_escolha"]["estado"] = serde_json::json!("nova");
        db.set_message_extras(&chat.id, mensagem, &extras.to_string()).unwrap();
        assert!(db.nota_escolha_pendente(&chat.id, "/v/Gancho 10.2.md").unwrap().is_none(), "já escolhida, não repete");
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn cartao_da_ficha_volta_aplicado_ou_cancelado_ao_reabrir() {
        let root = std::env::temp_dir().join(format!("ayla-ficha-cartao-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("ayla.db");
        let db = Store::open(&path).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        let card = |vida: i64| serde_json::json!({"ficha":{"root":"r","path":"Fichas/Besta.pdf","primeira":1,"nome":"Besta","valores":{"nome":"CASCO","vida":vida},"mudancas":[]}});
        for vida in [40, 50] {
            db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "muda a ficha", "Proposta", true, &[], &[], None).unwrap();
            db.set_last_reply_extras(&chat.id, &card(vida).to_string()).unwrap();
        }
        let valores = |vida: i64| serde_json::json!({"nome":"CASCO","vida":vida});
        let feito = serde_json::json!({"estado":"aplicado","arquivo":"/v/Fichas/Casco.pdf"});
        assert!(db.mark_ficha(&chat.id, "r", "Fichas/Besta.pdf", 1, &valores(40), feito.clone()).unwrap(), "acha a proposta certa, não só a última");
        assert!(!db.mark_ficha(&chat.id, "r", "Fichas/Besta.pdf", 1, &valores(40), serde_json::json!({"estado":"cancelado"})).unwrap(), "já decidida, não muda");
        assert!(!db.mark_ficha(&chat.id, "r", "Fichas/Outra.pdf", 1, &valores(50), feito.clone()).unwrap());
        assert!(db.mark_ficha(&chat.id, "r", "Fichas/Besta.pdf", 1, &valores(50), serde_json::json!({"estado":"cancelado"})).unwrap());
        drop(db);
        let messages = Store::open(&path).unwrap().messages(&chat.id).unwrap();
        let situacoes: Vec<_> = messages.iter().filter_map(|m| m.extras.as_ref()).map(|e| e["ficha"]["situacao"].clone()).collect();
        assert_eq!(situacoes, vec![feito, serde_json::json!({"estado":"cancelado"})]);
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn private_turns_never_become_memories() {
        let root = std::env::temp_dir().join(format!("ayla-private-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let chat = db.create_conversation("c", None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "moro em Recife", "Anotado", true, &[], &[], None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "pedido privado", "Encontrei 3", true, &[], &[], Some(crate::core::services::extensoes::ORIGEM)).unwrap();
        let turns = db.turns_between(&chat.id, 0, i64::MAX, 50).unwrap();
        assert_eq!(turns.iter().map(|t| t.content.as_str()).collect::<Vec<_>>(), vec!["moro em Recife", "Anotado"]);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn automatic_title_follows_edits_but_a_chosen_title_stays_and_private_is_marked() {
        let root = std::env::temp_dir().join(format!("ayla-title-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let chat = db.create_conversation("Teste", None).unwrap();
        assert!(db.retitle_auto(&chat.id, "Viagem para Lisboa").unwrap());
        assert!(!db.retitle_auto(&chat.id, "Viagem para Lisboa").unwrap(), "mesmo título: nada muda");
        db.rename_conversation(&chat.id, "Minha escolha").unwrap();
        assert!(!db.retitle_auto(&chat.id, "Outro").unwrap(), "título dado pela pessoa fica");
        assert!(!db.conversations(None).unwrap()[0].private);
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0, "busca", "achei", true, &[], &[], Some(crate::core::services::extensoes::ORIGEM)).unwrap();
        assert!(db.conversations(None).unwrap()[0].private);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn conversations_are_listed_by_last_change_with_new_empty_ones_on_top() {
        let root = std::env::temp_dir().join(format!("ayla-order-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let old = db.create_conversation("antiga", None).unwrap();
        db.save_turn(&old.id, db.placement(&old.id, None, None).unwrap().0,"a","b",true,&[],&[],None).unwrap();
        let newer = db.create_conversation("nova", None).unwrap();
        db.save_turn(&newer.id, db.placement(&newer.id, None, None).unwrap().0,"c","d",true,&[],&[],None).unwrap();
        // Uma mensagem nova na antiga a leva ao topo, acima da criada depois.
        db.save_turn(&old.id, db.placement(&old.id, None, None).unwrap().0,"e","f",true,&[],&[],None).unwrap();
        let empty = db.create_conversation("vazia", None).unwrap();
        let order: Vec<String> = db.conversations(None).unwrap().into_iter().map(|c| c.id).collect();
        assert_eq!(order, vec![empty.id, old.id, newer.id]);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn cloud_origin_survives_reopening_and_old_turns_remain_unlabelled() {
        let root = std::env::temp_dir().join(format!("ayla-origin-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("ayla.db");
        let db = Store::open(&path).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0,"a","b",true,&[],&[],None).unwrap();
        db.conn.execute_batch("ALTER TABLE projects DROP COLUMN folder; ALTER TABLE projects DROP COLUMN icon; ALTER TABLE projects DROP COLUMN color; DROP INDEX messages_parent; ALTER TABLE messages DROP COLUMN parent_id; ALTER TABLE messages DROP COLUMN files_from; ALTER TABLE conversations DROP COLUMN leaf_id; ALTER TABLE reminders DROP COLUMN alerts; ALTER TABLE reminders DROP COLUMN start; ALTER TABLE reminders DROP COLUMN all_day; ALTER TABLE reminders DROP COLUMN notify; ALTER TABLE reminders DROP COLUMN fired; ALTER TABLE reminders DROP COLUMN days; ALTER TABLE reminders DROP COLUMN free; ALTER TABLE reminders DROP COLUMN urgent; ALTER TABLE reminders DROP COLUMN urgent_pending; ALTER TABLE reminders DROP COLUMN urgent_snooze; ALTER TABLE metrics DROP COLUMN prompt_tokens; ALTER TABLE metrics DROP COLUMN cache_tokens; ALTER TABLE metrics DROP COLUMN prompt_ms; ALTER TABLE metrics DROP COLUMN decode_tokens; ALTER TABLE metrics DROP COLUMN decode_ms; ALTER TABLE messages DROP COLUMN extras; ALTER TABLE messages DROP COLUMN origin; PRAGMA user_version=7;").unwrap();
        drop(db);
        let db = Store::open(&path).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0,"c","d",true,&[],&[],Some("cloud_search")).unwrap();
        drop(db);
        let rows = Store::open(&path).unwrap().messages(&chat.id).unwrap();
        assert!(rows[..3].iter().all(|row| row.origin.is_none()));
        assert_eq!(rows[3].origin.as_deref(),Some("cloud_search"));
        assert_eq!(std::fs::read_dir(root.join("backups")).unwrap().count(),1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn history_turns_follow_the_branch_with_origin_and_limits() {
        let path = std::env::temp_dir().join(format!("ayla-history-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        let other = db.create_conversation("outra", None).unwrap();
        db.save_turn(&other.id, db.placement(&other.id, None, None).unwrap().0,"x","y",true,&[],&[],None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0,"a","b",true,&[],&[],Some("cloud")).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0,"c","incompleta",false,&[],&[],None).unwrap();
        db.save_turn(&chat.id, db.placement(&chat.id, None, None).unwrap().0,"e","f",true,&[],&[],None).unwrap();
        let parent = db.placement(&chat.id, None, None).unwrap().0.parent;
        let turns = db.history_turns(&chat.id, parent, 20, 10_000).unwrap();
        // Só esta conversa, sem a resposta incompleta, na ordem, com a origem de cada resposta.
        assert_eq!(turns.iter().map(|t| t.content.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "e", "f"]);
        assert_eq!(turns[1].origin.as_deref(), Some("cloud"));
        assert!(turns.iter().all(|t| !t.files && t.extras.is_none()));
        assert_eq!(db.history_turns(&chat.id, parent, 2, 10_000).unwrap().len(), 2);
        assert_eq!(db.history_turns(&chat.id, parent, 20, 2).unwrap().iter().map(|t| t.content.as_str()).collect::<Vec<_>>(), ["e", "f"]);
        assert!(db.history_turns(&chat.id, None, 20, 10_000).unwrap().is_empty());
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn semantic_note_retries_without_duplicating_a_partial_save() {
        let path = std::env::temp_dir().join(format!("ayla-semantic-{}.db", id()));
        let db = Store::open(&path).unwrap();
        db.conn.execute_batch("CREATE TEMP TRIGGER falha BEFORE INSERT ON fact_vectors BEGIN SELECT RAISE(ABORT, 'falha simulada'); END").unwrap();
        assert!(db.insert_semantic_note("Nota de teste", "modelo", &[1.0]).is_err());
        assert!(db.facts(None).unwrap().is_empty());
        db.conn.execute_batch("DROP TRIGGER falha").unwrap();
        db.insert_semantic_note("Nota de teste", "modelo", &[1.0]).unwrap();
        let notes = db.facts(None).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(db.vectors("modelo", Scope::visible(None)).unwrap(), vec![(notes[0].id.clone(), vec![1.0])]);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn facts_support_editing_text_search_vectors_and_deletion() {
        let path = std::env::temp_dir().join(format!("ayla-facts-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let conversation = db.create_conversation("x", None).unwrap();
        let cat = db.insert_fact("O usuário tem uma gata chamada Mel.", "fato", Privacy::Uncertain, "auto", Some(&conversation.id), None).unwrap();
        let rpg = db.insert_fact("O usuário mestra a campanha Cinzas de Aurora.", "projeto", Privacy::Sensitive, "manual", None, None).unwrap();
        db.set_vector(&cat.id, "emb", &[1.0, 0.0]).unwrap();
        db.set_vector(&rpg.id, "emb", &[0.0, 1.0]).unwrap();
        assert_eq!(db.vectors("emb", Scope::visible(None)).unwrap().len(), 2);
        assert_eq!(db.search_text(&memory::fts_query("Como se chama a mesa Aurora?").unwrap(), 5, Scope::visible(None)).unwrap(), vec![rpg.id.clone()]);
        // Acentos e caixa não impedem a busca textual.
        assert_eq!(db.search_text("\"cinzas\"", 5, Scope::visible(None)).unwrap().len(), 1);
        db.update_fact(&cat.id, Some("O usuário tem duas gatas."), Some(Privacy::Public)).unwrap();
        assert_eq!(db.vectors("emb", Scope::visible(None)).unwrap().len(), 1, "texto novo invalida o vetor");
        assert_eq!(db.facts_by_ids(std::slice::from_ref(&cat.id)).unwrap()[0].privacy, Privacy::Public);
        assert!(db.search_text("\"gata\"", 5, Scope::visible(None)).unwrap().is_empty());
        assert_eq!(db.search_text("\"gatas\"", 5, Scope::visible(None)).unwrap(), vec![cat.id.clone()]);
        assert_eq!(db.conversation_facts(&conversation.id).unwrap().len(), 1);
        assert!(db.update_fact("inexistente", None, Some(Privacy::Public)).is_err());
        assert!(db.delete_fact(&rpg.id).unwrap() && !db.delete_fact(&rpg.id).unwrap());
        assert!(db.search_text("\"aurora\"", 5, Scope::visible(None)).unwrap().is_empty());
        assert_eq!(db.vectors("emb", Scope::visible(None)).unwrap().len(), 0, "apagar remove vetores em cascata");
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn projects_keep_their_own_conversations_and_memories_and_see_general_ones() {
        let root = std::env::temp_dir().join(format!("ayla-projects-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("ayla.db");
        {
            // Banco v2 com uma conversa e uma memória geral: a migração preserva os dois.
            let db = Store::open(&path).unwrap();
            let general = db.create_conversation("geral", None).unwrap();
            db.insert_fact("O usuário mora em Recife.", "fato", Privacy::Uncertain, "manual", None, None).unwrap();
            db.conn.execute_batch("ALTER TABLE projects DROP COLUMN folder; ALTER TABLE projects DROP COLUMN icon; ALTER TABLE projects DROP COLUMN color; DROP INDEX messages_parent; ALTER TABLE messages DROP COLUMN parent_id; ALTER TABLE messages DROP COLUMN files_from; ALTER TABLE conversations DROP COLUMN leaf_id; ALTER TABLE metrics DROP COLUMN prompt_tokens; ALTER TABLE metrics DROP COLUMN cache_tokens; ALTER TABLE metrics DROP COLUMN prompt_ms; ALTER TABLE metrics DROP COLUMN decode_tokens; ALTER TABLE metrics DROP COLUMN decode_ms; ALTER TABLE messages DROP COLUMN extras; ALTER TABLE messages DROP COLUMN origin; DROP TABLE note_vectors; DROP TABLE note_chunks_fts; DROP TABLE note_chunks; DROP TABLE note_index; DROP TABLE reminders; DROP TABLE file_index; DROP TABLE chunk_vectors; DROP TABLE file_chunks_fts; DROP TABLE file_chunks; DROP TABLE files; DROP INDEX conversations_project; DROP INDEX facts_project; ALTER TABLE conversations DROP COLUMN project_id; ALTER TABLE facts DROP COLUMN project_id; DROP TABLE projects; PRAGMA user_version=2;").unwrap();
            drop(general);
        }
        let db = Store::open(&path).unwrap();
        assert_eq!(db.version().unwrap(), SCHEMA);
        assert_eq!(std::fs::read_dir(root.join("backups")).unwrap().count(), 1, "backup antes de migrar");
        assert_eq!((db.conversations(None).unwrap().len(), db.facts(None).unwrap().len()), (1, 1));

        let tcc = db.create_project("  TCC  ", "Monografia sobre energia solar").unwrap();
        let casa = db.create_project("Mudança", "").unwrap();
        assert_eq!((tcc.name.as_str(), tcc.conversations, tcc.memories), ("TCC", 0, 0));
        let chat = db.create_conversation("Capítulo 1", Some(&tcc.id)).unwrap();
        assert_eq!(db.conversation_project(&chat.id).unwrap().as_deref(), Some(tcc.id.as_str()));
        let solar = db.insert_fact("O TCC usa dados do INMET.", "projeto", Privacy::Uncertain, "auto", Some(&chat.id), Some(&tcc.id)).unwrap();
        let caixa = db.insert_fact("A mudança é em março.", "projeto", Privacy::Uncertain, "manual", None, Some(&casa.id)).unwrap();
        let geral = db.facts(None).unwrap()[0].id.clone();
        for (fact, v) in [(&solar.id, [1.0, 0.0]), (&caixa.id, [0.0, 1.0]), (&geral, [0.5, 0.5])] {
            db.set_vector(fact, "emb", &v).unwrap();
        }
        let ids = |scope| { let mut v: Vec<String> = db.vectors("emb", scope).unwrap().into_iter().map(|(id, _)| id).collect(); v.sort(); v };
        let sorted = |mut v: Vec<String>| { v.sort(); v };
        // Conversa geral: só memórias gerais.
        assert_eq!(ids(Scope::visible(None)), vec![geral.clone()]);
        // Projeto: as dele e as gerais, nunca as de outro projeto.
        assert_eq!(ids(Scope::visible(Some(&tcc.id))), sorted(vec![solar.id.clone(), geral.clone()]));
        // Respostas fora de projeto lembram de todos os projetos; dentro de um, nunca de outro.
        assert_eq!(ids(Scope::recall(None)), sorted(vec![solar.id.clone(), caixa.id.clone(), geral.clone()]));
        assert_eq!(ids(Scope::recall(Some(&tcc.id))), sorted(vec![solar.id.clone(), geral.clone()]));
        assert_eq!(db.search_text("\"março\"", 5, Scope::recall(None)).unwrap(), vec![caixa.id.clone()]);
        // Extração e painel: só o escopo exato.
        assert_eq!(ids(Scope::exact(Some(&tcc.id))), vec![solar.id.clone()]);
        assert!(db.search_text("\"março\"", 5, Scope::visible(Some(&tcc.id))).unwrap().is_empty());
        assert_eq!(db.search_text("\"março\"", 5, Scope::exact(Some(&casa.id))).unwrap(), vec![caixa.id.clone()]);
        assert_eq!((db.conversations(None).unwrap().len(), db.conversations(Some(&tcc.id)).unwrap().len()), (1, 1));
        assert_eq!(db.facts(Some(&tcc.id)).unwrap().len(), 1);
        // Mover para fora e para dentro de projetos: memórias do trabalho seguem, as pessoais ficam no geral.
        let gata = db.insert_fact("O usuário tem uma gata.", "fato", Privacy::Uncertain, "auto", Some(&chat.id), Some(&tcc.id)).unwrap();
        let fonte = db.insert_fact("O usuário prefere a ABNT.", "preferencia", Privacy::Uncertain, "manual", Some(&chat.id), Some(&tcc.id)).unwrap();
        let scope_of = |id: &str| db.facts_by_ids(&[id.to_string()]).unwrap()[0].project_id.clone();
        assert!(db.move_conversation(&chat.id, None).unwrap());
        assert_eq!(db.conversation_project(&chat.id).unwrap(), None);
        assert_eq!((scope_of(&solar.id), scope_of(&gata.id)), (None, None), "para o geral, todas as automáticas vão");
        assert_eq!(scope_of(&fonte.id).as_deref(), Some(tcc.id.as_str()), "a salva à mão fica onde está");
        assert!(db.move_conversation(&chat.id, Some(&casa.id)).unwrap());
        assert_eq!(scope_of(&solar.id).as_deref(), Some(casa.id.as_str()), "trabalho acompanha a conversa");
        assert_eq!(scope_of(&gata.id), None, "pessoal fica no geral");
        assert_eq!(db.conversations(Some(&casa.id)).unwrap().len(), 1);
        assert!(!db.move_conversation("nenhuma", None).unwrap());
        db.move_conversation(&chat.id, Some(&tcc.id)).unwrap();
        db.delete_fact(&gata.id).unwrap();
        db.delete_fact(&fonte.id).unwrap();
        let listed = db.projects().unwrap();
        assert_eq!(listed.iter().map(|p| (p.name.as_str(), p.conversations, p.memories)).collect::<Vec<_>>(), vec![("TCC", 1, 1), ("Mudança", 0, 1)]);

        db.update_project(&tcc.id, "TCC 2026", "Foco no capítulo de métodos").unwrap();
        assert_eq!(db.project(&tcc.id).unwrap().unwrap().description, "Foco no capítulo de métodos");
        assert!(db.update_project("inexistente", "x", "").is_err());
        // Apagar o projeto leva conversas, mensagens, memórias e vetores dele; o resto fica.
        db.add_message(&chat.id, "user", "rascunho", true).unwrap();
        assert!(db.delete_project(&tcc.id).unwrap());
        assert!(db.conversations(Some(&tcc.id)).unwrap().is_empty() && db.facts(Some(&tcc.id)).unwrap().is_empty());
        assert_eq!(db.conn.query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(ids(Scope::visible(Some(&casa.id))), sorted(vec![caixa.id.clone(), geral.clone()]));
        assert_eq!((db.conversations(None).unwrap().len(), db.facts(None).unwrap().len()), (1, 1));
        assert!(!db.delete_project(&tcc.id).unwrap());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn conteudo_substituido_atualiza_tamanho_e_esquece_a_extracao() {
        let path = std::env::temp_dir().join(format!("ayla-replace-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let file = FileInfo { id: "f1".into(), name: "foto.jpg".into(), kind: Kind::Image, bytes: 10, created_at: 0, conversation_id: None, project_id: None, message_id: None, path: "files/f1/foto.jpg".into(), extracted: Some("descrição antiga".into()) };
        db.insert_file(&file, "sha-velho", true).unwrap();
        db.replace_file_content("f1", 42, "sha-novo").unwrap();
        let after = db.file("f1").unwrap().unwrap();
        assert_eq!((after.bytes, after.extracted, after.name), (42, None, "foto.jpg".to_string()));
        let sha: String = db.conn.query_row("SELECT sha256 FROM files WHERE id='f1'", [], |r| r.get(0)).unwrap();
        assert_eq!(sha, "sha-novo");
        drop(db);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn conversas_vazias_sao_apagadas_e_as_com_conteudo_ficam() {
        let path = std::env::temp_dir().join(format!("ayla-empty-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let (empty, other, talk, attached) = (db.create_conversation("", None).unwrap(), db.create_conversation("", None).unwrap(), db.create_conversation("A", None).unwrap(), db.create_conversation("B", None).unwrap());
        db.add_message(&talk.id, "user", "oi", true).unwrap();
        let file = FileInfo { id: "f1".into(), name: "a.pdf".into(), kind: Kind::Pdf, bytes: 1, created_at: 0, conversation_id: Some(attached.id.clone()), project_id: None, message_id: None, path: "files/f1/a.pdf".into(), extracted: None };
        db.insert_file(&file, "sha", false).unwrap();
        // Só a pedida; com conteúdo, nada acontece.
        assert_eq!(db.delete_empty_conversations(Some(&talk.id)).unwrap(), 0);
        assert_eq!(db.delete_empty_conversations(Some(&empty.id)).unwrap(), 1);
        assert!(db.conversations(None).unwrap().iter().any(|c| c.id == other.id));
        // Todas as vazias (na abertura).
        assert_eq!(db.delete_empty_conversations(None).unwrap(), 1);
        let left: Vec<String> = db.conversations(None).unwrap().into_iter().map(|c| c.id).collect();
        assert!(left.contains(&talk.id) && left.contains(&attached.id) && left.len() == 2);
        drop(db);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn conversations_can_be_renamed_and_deleted_keeping_memories() {
        let path = std::env::temp_dir().join(format!("ayla-delete-{}.db", id()));
        let db = Store::open(&path).unwrap();
        let (a, b) = (db.create_conversation("A", None).unwrap(), db.create_conversation("B", None).unwrap());
        assert!(db.rename_conversation(&a.id, "  Viagem de férias  ").unwrap());
        assert_eq!(db.conversation_title(&a.id).unwrap(), "Viagem de férias");
        assert!(!db.rename_conversation("inexistente", "x").unwrap());
        let file = FileInfo { id: "f1".into(), name: "nota.md".into(), kind: Kind::Text, bytes: 1, created_at: 0, conversation_id: None, project_id: None, message_id: None, path: "files/f1/nota.md".into(), extracted: None };
        db.insert_file(&file, "sha", false).unwrap();
        db.save_turn(&a.id, db.placement(&a.id, None, None).unwrap().0, "oi", "olá", true, std::slice::from_ref(&file.id), &[], None).unwrap();
        db.add_message(&b.id, "user", "fica", true).unwrap();
        let fact = db.insert_fact("O usuário vai viajar em julho.", "fato", Privacy::Uncertain, "auto", Some(&a.id), None).unwrap();
        assert_eq!(db.delete_conversation(&a.id).unwrap(), Some(vec!["files/f1/nota.md".to_string()]));
        assert!(db.messages(&a.id).unwrap().is_empty() && db.file("f1").unwrap().is_none());
        assert_eq!(db.conversations(None).unwrap().iter().map(|c| c.id.clone()).collect::<Vec<_>>(), vec![b.id.clone()]);
        assert_eq!(db.messages(&b.id).unwrap().len(), 1, "outras conversas ficam");
        let kept = db.facts_by_ids(std::slice::from_ref(&fact.id)).unwrap();
        assert_eq!((kept.len(), kept[0].conversation_id.clone()), (1, None), "a memória fica, sem o vínculo");
        assert_eq!(db.delete_conversation(&a.id).unwrap(), None);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn notas_criadas_pelas_outras_versoes_da_resposta() {
        let root = std::env::temp_dir().join(format!("ayla-versoes-notas-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        let turn = |placement: Placement, q: &str, a: &str, note: Option<&str>| {
            db.save_turn(&chat.id, placement, q, a, true, &[], &[], None).unwrap();
            if let Some(note) = note { db.set_last_reply_extras(&chat.id, &serde_json::json!({"created":[{"title":"Gancho 10","note":note,"modified":1}]}).to_string()).unwrap(); }
        };
        turn(db.placement(&chat.id, None, None).unwrap().0, "monta o próximo gancho", "# Gancho 10", Some("/cofre/Gancho 10.md"));
        let q1 = db.messages(&chat.id).unwrap()[0].id;
        let notes = |placement: &Placement| db.sibling_notes(&chat.id, placement).unwrap().iter().map(|n| n["note"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        // Gerar de novo: a nota da resposta anterior é da mesma pergunta.
        let (again, _) = db.placement(&chat.id, None, Some(q1)).unwrap();
        assert_eq!(notes(&again), ["/cofre/Gancho 10.md"]);
        // Editar a pergunta: a nota da resposta à versão original também conta.
        let (edit, _) = db.placement(&chat.id, Some(q1), None).unwrap();
        assert_eq!(notes(&edit), ["/cofre/Gancho 10.md"]);
        // Uma pergunta nova depois não é versão: "o último gancho" passa a ser essa nota.
        turn(db.placement(&chat.id, None, None).unwrap().0, "agora o seguinte", "ok", None);
        assert!(notes(&db.placement(&chat.id, None, None).unwrap().0).is_empty());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn versoes_de_mensagens_editar_gerar_de_novo_e_alternar() {
        let root = std::env::temp_dir().join(format!("ayla-versoes-{}", id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Store::open(&root.join("ayla.db")).unwrap();
        let chat = db.create_conversation("teste", None).unwrap();
        let shown = |db: &Store| db.messages(&chat.id).unwrap().into_iter().map(|m| m.content).collect::<Vec<_>>();
        let turn = |db: &Store, placement: Placement, q: &str, a: &str| db.save_turn(&chat.id, placement, q, a, true, &[], &[], None).unwrap();
        turn(&db, db.placement(&chat.id, None, None).unwrap().0, "pergunta", "resposta 1");
        let q1 = db.messages(&chat.id).unwrap()[0].id;
        // Gerar de novo: outra resposta para a mesma pergunta, com o texto vindo do banco.
        let (again, text) = db.placement(&chat.id, None, Some(q1)).unwrap();
        assert_eq!((again.user, text.as_deref()), (Some(q1), Some("pergunta")));
        turn(&db, again, "ignorado", "resposta 2");
        let msgs = db.messages(&chat.id).unwrap();
        assert_eq!(shown(&db), ["pergunta", "resposta 2"]);
        assert_eq!(msgs[1].versions.len(), 2);
        assert_eq!(msgs[0].versions, vec![q1]);
        // O contexto da próxima pergunta segue só o caminho mostrado.
        let next = db.placement(&chat.id, None, None).unwrap().0;
        assert_eq!(db.context(&chat.id, next.parent, 10, 1000).unwrap().iter().map(|m| m["content"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["pergunta", "resposta 2"]);
        // Alternar para a primeira resposta e continuar dela.
        db.select_version(&chat.id, msgs[1].versions[0]).unwrap();
        assert_eq!(shown(&db), ["pergunta", "resposta 1"]);
        turn(&db, db.placement(&chat.id, None, None).unwrap().0, "seguinte", "resposta 3");
        assert_eq!(shown(&db), ["pergunta", "resposta 1", "seguinte", "resposta 3"]);
        // Editar a primeira pergunta: nova versão irmã, sem o que vinha depois.
        let (edit, _) = db.placement(&chat.id, Some(q1), None).unwrap();
        assert_eq!((edit.parent, edit.user, edit.files_from), (None, None, Some(q1)));
        turn(&db, edit, "pergunta editada", "resposta 4");
        let msgs = db.messages(&chat.id).unwrap();
        assert_eq!(shown(&db), ["pergunta editada", "resposta 4"]);
        assert_eq!(msgs[0].versions.len(), 2);
        // Voltar à pergunta original traz a conversa mais recente abaixo dela.
        db.select_version(&chat.id, q1).unwrap();
        assert_eq!(shown(&db).first().map(String::as_str), Some("pergunta"));
        // Só perguntas desta conversa podem ser editadas ou geradas de novo.
        let other = db.create_conversation("outra", None).unwrap();
        assert!(db.placement(&other.id, Some(q1), None).is_err());
        assert!(db.placement(&chat.id, None, Some(msgs[1].id)).is_err(), "resposta não é pergunta");
        assert!(db.select_version(&other.id, q1).is_err());
        drop(db);
        let _ = std::fs::remove_dir_all(root);
    }
}
