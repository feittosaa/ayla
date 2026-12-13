//! Perfil vivo (decisão do usuário, 11/12/2026): um texto curto de quem a pessoa é e de como ela
//! trabalha, escrito pelo modelo local a partir das memórias gerais e refeito quando elas mudam.
//! Entra em toda resposta local. Para a nuvem vai só a parte não sensível (estilo, idioma,
//! projetos, forma de trabalhar), escrita à parte e conferida neste computador ao ser gerada.
//! Fica na pasta de dados (`perfil.json`), fora da Athena e do Git; editável e restaurável no painel.
use super::memory::{Fact, Privacy};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const ARQUIVO: &str = "perfil.json";
/// Tamanho máximo do perfil (local e público), em caracteres.
pub const LIMITE: usize = 1500;
/// Memórias gerais lidas para escrever o perfil (as mais recentes).
const MAX_MEMORIAS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Perfil {
    /// Perfil completo: só respostas feitas neste computador.
    pub texto: String,
    /// Parte que passou pela conferência e pode acompanhar os pedidos à nuvem (vazia se nada passou).
    pub publico: String,
    /// Assinatura das memórias usadas; muda quando uma memória geral muda.
    pub base: String,
    /// Escrito pela pessoa: a Ayla não o refaz sozinha até ela restaurar.
    pub editado: bool,
    /// Texto editado esperando a parte pública ser escrita e conferida.
    pub pendente: bool,
    /// A parte pública ficou retida na conferência (o painel avisa).
    pub retido: bool,
    pub atualizado_em: i64,
}

pub fn ler(raiz: &Path) -> Perfil {
    std::fs::read(raiz.join(ARQUIVO)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn gravar(raiz: &Path, perfil: &Perfil) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(perfil).map_err(|_| "Perfil inválido")?;
    super::atomic_file::write(&raiz.join(ARQUIVO), &bytes).map_err(|_| "Não foi possível guardar o perfil".into())
}

/// Assinatura das memórias gerais: muda quando alguma é criada, editada, reclassificada ou apagada.
pub fn base(memorias: &[Fact]) -> String {
    let mut linhas: Vec<String> = memorias.iter().filter(|f| f.project_id.is_none())
        .map(|f| format!("{}\u{1f}{}\u{1f}{}\u{1f}{}", f.id, f.updated_at, f.privacy.as_str(), f.content)).collect();
    linhas.sort();
    let mut h = Sha256::new();
    for l in &linhas { h.update(l.as_bytes()); h.update([0x1e]); }
    format!("{:x}", h.finalize())
}

#[derive(Debug, PartialEq)]
pub enum Acao {
    Nada,
    /// Escrever o perfil a partir das memórias (e depois a parte pública).
    Gerar,
    /// Só escrever e conferir a parte pública do texto editado pela pessoa.
    Publico,
    /// Sem memórias gerais: o perfil automático fica vazio.
    Limpar,
}

pub fn acao(perfil: &Perfil, memorias: &[Fact]) -> Acao {
    if perfil.pendente { return Acao::Publico; }
    if perfil.editado { return Acao::Nada; }
    let gerais = memorias.iter().any(|f| f.project_id.is_none());
    if !gerais { return if perfil.texto.is_empty() && perfil.publico.is_empty() { Acao::Nada } else { Acao::Limpar }; }
    if perfil.base == base(memorias) { Acao::Nada } else { Acao::Gerar }
}

const ESCREVER: &str = "Você escreve o perfil de uma pessoa para a assistente pessoal dela, a partir das memórias que a assistente guardou. Devolva só JSON.\n\
Regras:\n\
- Use somente o que está nas memórias. Não invente, não deduza traços de personalidade, não tire conclusões nem acrescente adjetivos que elas não dizem.\n\
- Seja proporcional: no máximo uma frase curta por memória, juntando as do mesmo assunto; com poucas memórias, o perfil tem poucas frases.\n\
- Em português, em terceira pessoa (\"O usuário…\"), nesta ordem: quem é; projetos, estudos e interesses; como prefere as respostas e como trabalha.\n\
- Junte memórias repetidas; quando duas se contradizem, fique com a mais recente (a lista vem da mais recente para a mais antiga).\n\
- Deixe de fora pedidos pontuais e estados do momento.";

const PUBLICO: &str = "Você prepara a parte de um perfil pessoal que pode acompanhar pedidos a um serviço na nuvem. Devolva só JSON.\n\
Do texto recebido (um perfil ou uma lista de memórias), copie só o que for: idioma, estilo e formato de resposta preferidos, forma de trabalhar, áreas de interesse, estudos e projetos (criativos, de estudo ou de programação), inclusive mundos e personagens de ficção.\n\
Deixe de fora o que for pessoal ou de terceiros: saúde, finanças, salário, bancos, endereço, cidade, contatos, documentos, senhas, nomes e dados de pessoas reais (família, amigos, colegas), relações íntimas, crenças, empregador e assuntos de trabalho confidenciais, e dados de aplicativos da pessoa (finanças, fotos, arquivos).\n\
Reescreva em frases curtas em terceira pessoa (\"O usuário…\"), sem acrescentar nada que o texto não diga, até 800 caracteres. Se nada puder ir, devolva publico como texto vazio.\n\
Exemplo: \"O usuário mora em Recife, cuida da mãe, estuda Rust e prefere respostas curtas.\" → \"O usuário estuda Rust e prefere respostas curtas.\"";

fn esquema(campo: &str, max: usize) -> Value {
    json!({"type":"object","properties":{campo:{"type":"string","maxLength":max}},"required":[campo],"additionalProperties":false})
}

/// Pedido ao modelo local para escrever o perfil a partir das memórias gerais.
pub fn pedido_escrever(memorias: &[Fact]) -> (Vec<Value>, Value) {
    let lista: Vec<String> = memorias.iter().filter(|f| f.project_id.is_none()).take(MAX_MEMORIAS).map(|f| format!("- {}", f.content)).collect();
    // Tamanho proporcional às memórias: com poucas, o modelo não tem espaço para enfeitar.
    let maximo = (160 + 140 * lista.len()).min(LIMITE);
    (vec![json!({"role":"system","content":ESCREVER}), json!({"role":"user","content":format!("Memórias:\n{}", lista.join("\n"))})], esquema("perfil", maximo))
}

/// Pedido ao modelo local para tirar do perfil o que não pode ir à nuvem.
pub fn pedido_publico(texto: &str) -> (Vec<Value>, Value) {
    (vec![json!({"role":"system","content":PUBLICO}), json!({"role":"user","content":format!("Texto:\n{texto}")})], esquema("publico", 900))
}

/// Lê o campo devolvido pelo modelo, aparado ao limite.
pub fn campo(raw: &str, nome: &str) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    Some(v[nome].as_str()?.trim().chars().take(LIMITE).collect())
}

/// Memórias sensíveis nunca chegam ao texto que vira a parte pública: o perfil escrito só com elas
/// fora é a base da parte pública quando o perfil vem das memórias.
pub fn sem_sensiveis(memorias: &[Fact]) -> Vec<Fact> {
    memorias.iter().filter(|f| f.privacy != Privacy::Sensitive).cloned().collect()
}

/// Bloco das respostas locais: o perfil completo.
pub fn bloco_local(perfil: &Perfil) -> Option<String> {
    let t = perfil.texto.trim();
    (!t.is_empty()).then(|| format!("\n\nO que você já sabe sobre a pessoa, aprendido nas conversas (use quando ajudar, com naturalidade, sem dizer que tem um perfil):\n{t}"))
}

/// Bloco dos pedidos à nuvem: só a parte pública conferida, e só se ainda passa pelas barreiras fixas.
pub fn bloco_nuvem(perfil: &Perfil) -> Option<String> {
    let t = perfil.publico.trim();
    if t.is_empty() || perfil.pendente || super::policy::certain_reason(t).is_some() { return None; }
    Some(format!("\n\nSobre a pessoa (preferências e projetos que ela compartilhou; use quando ajudar, sem dizer que tem um perfil):\n{t}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fato(id: &str, conteudo: &str, privacidade: Privacy, projeto: Option<&str>, quando: i64) -> Fact {
        Fact { id: id.into(), content: conteudo.into(), kind: "fato".into(), privacy: privacidade, origin: "auto".into(), conversation_id: None, created_at: quando, updated_at: quando, project_id: projeto.map(Into::into) }
    }

    #[test]
    fn perfil_e_refeito_so_quando_as_memorias_gerais_mudam() {
        let mut memorias = vec![fato("a", "O usuário prefere respostas diretas.", Privacy::Uncertain, None, 1)];
        let mut perfil = Perfil::default();
        assert_eq!(acao(&perfil, &memorias), Acao::Gerar);
        perfil.base = base(&memorias);
        perfil.texto = "O usuário prefere respostas diretas.".into();
        assert_eq!(acao(&perfil, &memorias), Acao::Nada);
        // Memória de projeto não muda o perfil geral.
        memorias.push(fato("p", "Neste projeto usa Rust.", Privacy::Uncertain, Some("proj"), 2));
        assert_eq!(acao(&perfil, &memorias), Acao::Nada);
        // Editar ou reclassificar uma memória geral refaz.
        memorias[0].updated_at = 3;
        assert_eq!(acao(&perfil, &memorias), Acao::Gerar);
        // Texto escrito pela pessoa não é refeito sozinho; só a parte pública, quando pendente.
        perfil.editado = true;
        assert_eq!(acao(&perfil, &memorias), Acao::Nada);
        perfil.pendente = true;
        assert_eq!(acao(&perfil, &memorias), Acao::Publico);
        // Sem memórias gerais, o perfil automático é limpo.
        let vazio = Perfil { texto: "x".into(), ..Perfil::default() };
        assert_eq!(acao(&vazio, &memorias[1..]), Acao::Limpar);
        assert_eq!(acao(&Perfil::default(), &[]), Acao::Nada);
    }

    #[test]
    fn nuvem_recebe_so_a_parte_publica_conferida() {
        let mut perfil = Perfil { texto: "O usuário mora na Rua das Flores e mestra o RPG Terra Una.".into(), ..Perfil::default() };
        assert!(bloco_local(&perfil).unwrap().contains("Rua das Flores"));
        // Sem parte pública conferida, nada vai à nuvem.
        assert_eq!(bloco_nuvem(&perfil), None);
        perfil.publico = "O usuário mestra o RPG Terra Una e prefere respostas diretas.".into();
        let nuvem = bloco_nuvem(&perfil).unwrap();
        assert!(nuvem.contains("Terra Una") && !nuvem.contains("Rua das Flores"));
        // Texto editado esperando conferência não sai.
        perfil.pendente = true;
        assert_eq!(bloco_nuvem(&perfil), None);
        // As barreiras fixas valem também no envio.
        perfil.pendente = false;
        perfil.publico = "O usuário usa o e-mail fulano.real@exemplo.com.br e o CPF 123.456.789-09.".into();
        assert_eq!(bloco_nuvem(&perfil), None);
    }

    #[test]
    fn memorias_sensiveis_ficam_fora_da_base_publica_e_o_arquivo_volta_igual() {
        let memorias = vec![
            fato("a", "O usuário trata ansiedade.", Privacy::Sensitive, None, 1),
            fato("b", "O usuário estuda Rust.", Privacy::Uncertain, None, 2),
        ];
        let base_publica = sem_sensiveis(&memorias);
        assert_eq!(base_publica.len(), 1);
        let (mensagens, _) = pedido_escrever(&base_publica);
        assert!(!mensagens[1]["content"].as_str().unwrap().contains("ansiedade"));
        assert_eq!(campo(r#"{"perfil":"  O usuário estuda Rust.  "}"#, "perfil").as_deref(), Some("O usuário estuda Rust."));
        assert_eq!(campo("não é json", "perfil"), None);

        let pasta = std::env::temp_dir().join(format!("ayla-perfil-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        assert_eq!(ler(&pasta), Perfil::default());
        let perfil = Perfil { texto: "t".into(), publico: "p".into(), base: "b".into(), editado: true, pendente: false, retido: false, atualizado_em: 9 };
        gravar(&pasta, &perfil).unwrap();
        assert_eq!(ler(&pasta), perfil);
        std::fs::remove_dir_all(&pasta).unwrap();
    }
}
