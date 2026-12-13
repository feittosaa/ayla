//! Recuperação das notas de um pedido (RAG da Athena). Três sinais, juntados por nota:
//! - **citação**: o pedido cita o título, um apelido ou a pasta da nota ("o Barth" → Bartholomew
//!   Roberts, "Porto Tempestade", "as regras de testes"), pesada pela raridade da palavra entre os
//!   títulos (uma palavra que só um título tem decide mais que "regras" ou "mundo");
//! - **significado**: semelhança dos vetores do pedido e dos trechos (o melhor trecho da nota);
//! - **palavras**: busca textual (BM25) nos trechos.
//!
//! As posições de cada sinal entram por fusão de ranks (RRF), e a citação vale mais que os outros.
//! Para um pedido que não cita nada nem se parece o bastante com nenhuma nota, nada é oferecido.
use std::collections::{HashMap, HashSet};

/// Nota candidata: chave (caminho absoluto), raiz (índice), título, apelidos e pastas do caminho.
#[derive(Clone, Debug)]
pub struct Candidata {
    pub nota: String,
    pub raiz: usize,
    pub titulo: String,
    pub apelidos: Vec<String>,
    pub pastas: Vec<String>,
}

/// Palavras que não identificam nada sozinhas (nem em títulos nem em pedidos).
const VAZIAS: &[&str] = &[
    "a", "o", "as", "os", "de", "da", "do", "das", "dos", "e", "em", "na", "no", "nas", "nos", "um", "uma", "uns", "umas", "pra", "pro",
    "para", "por", "com", "sem", "que", "qual", "quais", "quem", "como", "onde", "quando", "meu", "minha", "meus", "minhas", "seu", "sua",
    "ele", "ela", "eles", "elas", "dele", "dela", "isso", "esse", "essa", "este", "esta", "me", "te", "se", "lhe", "mais", "menos", "muito",
    "tem", "ter", "sao", "ser", "foi", "era", "faz", "fazer", "sobre", "the", "of", "and", "untitled", "md",
    // Verbos e palavras de pedido: dizem o que fazer, não de que nota se fala ("lista os personagens"
    // não é a nota "Lista de Exercícios").
    "lista", "liste", "listar", "mostra", "mostre", "resume", "resuma", "resumo", "explica", "explique", "fala", "fale", "conta", "conte",
    "descreve", "descreva", "cria", "crie", "criar", "escreve", "escreva", "sugere", "sugira", "sugestao", "preciso", "quero", "queria",
    "ajuda", "ajude", "lembra", "lembre", "revisa", "revise", "compara", "compare", "planejar", "planeja", "funciona", "existem", "existe",
];

/// Texto em minúsculas, sem acentos, só letras e números separados por espaço.
pub fn dobrar(texto: &str) -> String {
    let mut out = String::with_capacity(texto.len());
    for c in texto.chars() {
        let base = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            c if c.is_alphanumeric() => c.to_lowercase().next().unwrap_or(c),
            _ => ' ',
        };
        out.push(base);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Palavras que contam de um texto (sem as vazias; números ficam: "gancho 5", "capítulo 1").
pub fn palavras(texto: &str) -> Vec<String> {
    dobrar(texto).split(' ').filter(|w| !w.is_empty() && !VAZIAS.contains(w) && (w.len() >= 3 || w.chars().all(|c| c.is_ascii_digit())))
        .map(str::to_string).collect()
}

/// A palavra do pedido `p` cita a palavra do título `t`: igual, plural/singular simples, ou começo
/// com 4+ letras de um nome ("barth" → "bartholomew"). Números só iguais.
pub fn cita(p: &str, t: &str) -> bool {
    if p == t { return true; }
    if p.chars().all(|c| c.is_ascii_digit()) || t.chars().all(|c| c.is_ascii_digit()) { return false; }
    let (curta, longa) = if p.len() <= t.len() { (p, t) } else { (t, p) };
    if curta.len() < 4 || !longa.starts_with(curta) { return false; }
    // Plural, gênero e flexão ("deus"/"deuses", "combat"/"combate"); ou começo de um nome só de
    // letras dito pela pessoa ("barth" → "bartholomew"), não "média" → "media2valores".
    longa.len() - curta.len() <= 3 || (p.len() < t.len() && p.len() >= 5 && t.chars().all(char::is_alphabetic))
}

/// Pontuação de citação de cada candidata no pedido (0 = não cita). Cada palavra do nome vale pela
/// raridade entre os títulos (quantos nomes a têm) e pelo peso da palavra dita (`corpo`, de 0,2 a 1:
/// quanto ela é um nome nas notas, ver `peso_de_nome`). "Barth" e "Lux" são nomes; "mundo",
/// "combate" e "era" são palavras comuns e valem pouco sozinhas, mesmo sendo o título de uma nota.
pub fn citacoes(pedido: &str, candidatas: &[Candidata], corpo: &dyn Fn(&str) -> f64) -> Vec<f64> {
    let ditas = palavras(pedido);
    // A palavra como a pessoa escreveu (minúscula, com os acentos dela), para ver como é escrita nas notas.
    let crua: HashMap<String, String> = pedido.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
        .map(|w| (dobrar(w), w.to_lowercase())).collect();
    if ditas.is_empty() { return vec![0.0; candidatas.len()]; }
    let dito = format!(" {} ", dobrar(pedido));
    // Raridade: em quantas candidatas a palavra aparece no título ou apelido.
    let mut frequencia: HashMap<String, usize> = HashMap::new();
    let nomes_de = |c: &Candidata| -> Vec<Vec<String>> { std::iter::once(&c.titulo).chain(c.apelidos.iter()).map(|n| palavras(n)).filter(|p| !p.is_empty()).collect() };
    for c in candidatas {
        let unicas: HashSet<String> = nomes_de(c).into_iter().flatten().collect();
        for w in unicas { *frequencia.entry(w).or_default() += 1; }
    }
    // Raridade entre os títulos, de 0 a 1: 1 = só um nome tem a palavra.
    let n = (candidatas.len().max(2)) as f64;
    let titulo = |w: &str| ((n / *frequencia.get(w).unwrap_or(&1) as f64).ln() / n.ln()).clamp(0.05, 1.0);
    // Raridade no texto das notas da palavra que a pessoa DISSE: 0 trechos → 1; 5% ou mais → 0,33.
    // ("combate" é comum nas notas, então não decide entre "R - Combate" e "close_combat".)
    let mut cache: HashMap<String, f64> = HashMap::new();
    let mut dita = |p: &str| -> f64 { *cache.entry(p.to_string()).or_insert_with(|| corpo(crua.get(p).map_or(p, String::as_str)).clamp(0.2, 1.0)) };
    // Em quantas candidatas cada palavra de pasta aparece no caminho.
    let mut pastas: HashMap<String, usize> = HashMap::new();
    for c in candidatas {
        let unicas: HashSet<String> = c.pastas.iter().flat_map(|p| palavras(p)).collect();
        for w in unicas { *pastas.entry(w).or_default() += 1; }
    }
    let mut saida = Vec::with_capacity(candidatas.len());
    for c in candidatas {
        let mut melhor: f64 = 0.0;
        for (k, nome) in nomes_de(c).into_iter().enumerate() {
            // O título vale um pouco mais que um apelido igual ("Lux" a nota × "Lux" apelido de outra).
            let apelido = if k == 0 { 1.0 } else { 0.9 };
            // Cada palavra do nome citada vale pela raridade dela nos títulos e da palavra dita no texto.
            let mut peso = 0.0;
            let mut achadas = 0;
            for w in &nome {
                if let Some(p) = ditas.iter().find(|p| cita(p, w)) { peso += titulo(w) * dita(p); achadas += 1; }
            }
            if achadas == 0 { continue; }
            let inteiro = achadas == nome.len();
            let frase = format!(" {} ", nome.join(" "));
            let mut pontos = 3.0 * peso;
            // O nome inteiro dito vale mais; dito na ordem, como está escrito, mais ainda.
            if inteiro { pontos *= 1.5; }
            if inteiro && nome.len() > 1 && dito.contains(&frase) { pontos *= 1.5; }
            melhor = melhor.max(pontos * apelido);
        }
        // A pasta citada ("as regras de testes", "os deuses") ajuda um pouco. Pasta de nome distintivo
        // (poucas notas têm essa palavra no caminho, como "Lendas") citada sozinha conta como citação
        // de cada nota dela: "quais lendas existem no mundo?".
        let citadas: Vec<String> = c.pastas.iter().flat_map(|p| palavras(p)).filter(|w| ditas.iter().any(|p| cita(p, w))).collect();
        let ajuda = if melhor > 0.0 { citadas.len() as f64 * 0.3 } else { 0.0 };
        let distintiva = citadas.iter().filter(|w| *pastas.get(w.as_str()).unwrap_or(&usize::MAX) <= 8).map(|w| 3.0 * dita(w) * 1.1).fold(0.0, f64::max);
        saida.push((melhor + ajuda).max(distintiva));
    }
    saida
}

/// Citação que basta para o computador saber que o pedido fala de algo das notas, mesmo que o
/// entendimento não tenha marcado "consultar" (ele não sabe o que há nas notas da pessoa).
pub const CITACAO_FORTE: f64 = 2.5;

/// Em quantas das vezes que a palavra aparece no texto das notas ela vem com maiúscula no meio da
/// frase (0 a 1), ou `None` se não aparece. Nomes do mundo da pessoa ("o Barth", "a Lux", "a Era das
/// Correntes") ficam perto de 1; palavras comuns ("o combate", "era uma vez", "o sol"), perto de 0.
/// O começo de frase, de linha e de título não conta.
pub fn proporcao_maiuscula(textos: &[String], palavra: &str) -> Option<f64> {
    // Com o acento como a pessoa escreveu ("Ira" não é "irá"); sem nenhuma vez assim, sem acentos
    // ("korali" acha "Koráli").
    contar_maiusculas(textos, |w| w.to_lowercase() == palavra).or_else(|| { let d = dobrar(palavra); contar_maiusculas(textos, |w| dobrar(w) == d) })
}

fn contar_maiusculas(textos: &[String], igual: impl Fn(&str) -> bool) -> Option<f64> {
    let (mut vezes, mut maiusculas) = (0usize, 0usize);
    for texto in textos {
        let mut anterior = '.';
        let mut atual = String::new();
        let mut fim_de_frase = true;
        let mut olhar = |w: &str, inicio: bool| {
            if !w.is_empty() && !inicio && igual(w) {
                vezes += 1;
                if w.chars().next().is_some_and(char::is_uppercase) { maiusculas += 1; }
            }
        };
        for c in texto.chars() {
            if c.is_alphanumeric() { if atual.is_empty() { fim_de_frase = matches!(anterior, '.' | '!' | '?' | '\n' | '#' | ':' | '"' | '-' | '*' | '>' | '(' | '['); } atual.push(c); }
            else {
                if !atual.is_empty() { olhar(&atual, fim_de_frase); atual.clear(); anterior = 'a'; }
                if !c.is_whitespace() || c == '\n' { anterior = c; }
            }
        }
        if !atual.is_empty() { olhar(&atual, fim_de_frase); }
    }
    (vezes > 0).then(|| maiusculas as f64 / vezes as f64)
}

/// Peso da palavra dita como nome: maiúscula no meio da frase em 60% das vezes ou mais → 1; em
/// 30% ou menos → 0,35; entre os dois, proporcional. Palavra que não aparece no texto das notas
/// (só no título) vale 0,8.
pub fn peso_de_nome(proporcao: Option<f64>) -> f64 {
    match proporcao { None => 0.8, Some(p) if p >= 0.6 => 1.0, Some(p) if p <= 0.3 => 0.35, Some(p) => 0.35 + (p - 0.3) / 0.3 * 0.65 }
}

/// Uma nota com os sinais: citação, melhor semelhança (cosseno) e posição na busca textual.
#[derive(Clone, Debug, Default)]
pub struct Sinais {
    pub citacao: f64,
    pub cosseno: Option<f64>,
    pub texto: Option<usize>,
}

/// Semelhança que basta sozinha para oferecer uma nota (sem citação nem palavra rara).
pub const COSSENO_FORTE: f64 = 0.55;
/// Citação mínima que conta como "o pedido fala desta nota".
pub const CITACAO_MINIMA: f64 = 1.2;

/// Ordem final: citação pesa mais; depois RRF de significado e palavras. Só entram as notas com
/// alguma evidência: citação, semelhança forte, ou semelhança média que a busca textual confirma.
/// Sem modelo de vetores (`com_vetor` falso), as primeiras da busca textual também contam.
pub fn ordenar(sinais: &HashMap<usize, Sinais>, com_vetor: bool) -> Vec<usize> {
    let mut por_cosseno: Vec<(usize, f64)> = sinais.iter().filter_map(|(i, s)| Some((*i, s.cosseno?))).collect();
    por_cosseno.sort_by(|a, b| b.1.total_cmp(&a.1));
    let rank_cos: HashMap<usize, usize> = por_cosseno.iter().enumerate().map(|(r, (i, _))| (*i, r)).collect();
    let mut notas: Vec<(usize, f64)> = sinais.iter().filter_map(|(i, s)| {
        let citada = s.citacao >= CITACAO_MINIMA;
        let forte = s.cosseno.is_some_and(|c| c >= COSSENO_FORTE);
        let confirmada = s.cosseno.is_some_and(|c| c >= 0.45) && s.texto.is_some_and(|r| r < 5);
        let so_texto = !com_vetor && s.texto.is_some_and(|r| r < 3);
        if !(citada || forte || confirmada || so_texto) { return None; }
        let rrf = rank_cos.get(i).map_or(0.0, |r| 1.0 / (10.0 + *r as f64)) + s.texto.map_or(0.0, |r| 1.0 / (10.0 + r as f64));
        Some((*i, s.citacao.min(12.0) * 1.5 + rrf * 10.0))
    }).collect();
    notas.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    notas.into_iter().map(|(i, _)| i).collect()
}

/// Apelidos do começo da nota (frontmatter `aliases`), para a citação.
pub fn apelidos(primeiro_trecho: &str) -> Vec<String> {
    let texto = primeiro_trecho.split_once("\n\n").map_or(primeiro_trecho, |(_, resto)| resto);
    super::athena::aliases(texto)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(titulo: &str, pastas: &[&str]) -> Candidata {
        Candidata { nota: titulo.into(), raiz: 0, titulo: titulo.into(), apelidos: vec![], pastas: pastas.iter().map(|p| p.to_string()).collect() }
    }

    #[test]
    fn cita_pelo_comeco_do_nome_e_pela_raridade() {
        let lista = vec![c("Bartholomew Roberts", &["Players"]), c("Emília Roberts", &["Personagens"]), c("Gancho 10.1", &["Ganchos"]), c("Prólogo", &["Ganchos"]),
            c("R - Combate", &["Escudo do Mestre", "Regras"]), c("close_combat", &[]), c("Coruja de Pedra", &["Feras"]), c("Regras", &["Regras"]), c("Mundo", &["O Mundo"])];
        // No corpo das notas: "mundo", "regras", "combate" e "ideias" são comuns; os nomes, raros.
        let corpo = |w: &str| if ["mundo", "regras", "combate", "ideias", "gancho", "pedra"].contains(&w) { 0.35 } else { 1.0 };
        let citacoes = |p: &str, l: &[Candidata]| super::citacoes(p, l, &corpo);
        let pontos = citacoes("ideias de habilidades além da Vontade inabalavel do barth", &lista);
        assert!(pontos[0] >= CITACAO_MINIMA, "barth → Bartholomew: {pontos:?}");
        assert!(pontos[1] < CITACAO_MINIMA && pontos[2] == 0.0 && pontos[3] == 0.0, "{pontos:?}");
        let pontos = citacoes("como funciona o combate no meu rpg?", &lista);
        assert!(pontos[4] > pontos[5], "R - Combate antes de close_combat: {pontos:?}");
        let pontos = citacoes("me dá ideias de ataques pra Coruja de Pedra", &lista);
        assert!(pontos[6] >= CITACAO_MINIMA);
        let lendas = vec![c("Águia", &["Lendas", "Personagens"]), c("Polvo", &["Lendas", "Personagens"]), c("Asha", &["Principais", "Personagens"])];
        let p = citacoes("quais lendas existem no mundo?", &lendas);
        assert!(p[0] >= CITACAO_FORTE && p[1] >= CITACAO_FORTE && p[2] == 0.0, "pasta distintiva citada: {p:?}");
        let pontos = citacoes("como era o mundo na idade média?", &lista);
        assert!(pontos[8] < CITACAO_FORTE, "palavra comum sozinha não decide: {pontos:?}");
        assert!(citacoes("ideias de habilidades além da Vontade inabalavel do barth", &lista)[0] >= CITACAO_FORTE, "nome raro decide");
        assert!(super::citacoes("como era a idade média?", &[c("media2valores", &[])], &|_| 1.0)[0] == 0.0, "média não é media2valores");
        assert!(citacoes("o que aconteceu no gancho 5?", &[c("Gancho 5", &[]), c("Gancho 10.1", &[])])[0] > citacoes("o que aconteceu no gancho 5?", &[c("Gancho 5", &[]), c("Gancho 10.1", &[])])[1]);
    }

    #[test]
    fn so_entra_nota_com_evidencia() {
        let mut s = HashMap::new();
        s.insert(0, Sinais { citacao: 3.0, cosseno: Some(0.40), texto: None });
        s.insert(1, Sinais { citacao: 0.0, cosseno: Some(0.60), texto: None });
        s.insert(2, Sinais { citacao: 0.0, cosseno: Some(0.47), texto: Some(1) });
        s.insert(3, Sinais { citacao: 0.0, cosseno: Some(0.47), texto: None });
        s.insert(4, Sinais { citacao: 0.5, cosseno: None, texto: Some(0) });
        let ordem = ordenar(&s, true);
        assert_eq!(ordem[0], 0, "a citação vem primeiro");
        assert_eq!(ordem.iter().copied().collect::<HashSet<_>>(), HashSet::from([0, 1, 2]), "sem evidência, fica de fora");
        assert!(ordenar(&HashMap::new(), true).is_empty());
        assert_eq!(ordenar(&s, false).len(), 4, "sem vetores, a busca textual basta");
    }

    #[test]
    fn nome_pela_maiuscula_no_meio_da_frase() {
        let textos = vec!["O Barth chegou. Barth riu e a Lux também.\nLux abriu a porta; o combate começou e o combate acabou.".to_string(), "# Combate\nEra uma vez o sol. A Era das Correntes".to_string()];
        assert_eq!(proporcao_maiuscula(&textos, "barth"), Some(1.0), "o começo da frase não conta");
        assert_eq!(proporcao_maiuscula(&textos, "lux"), Some(1.0));
        assert_eq!(proporcao_maiuscula(&textos, "combate"), Some(0.0));
        assert_eq!(proporcao_maiuscula(&textos, "era"), Some(1.0), "só a Era das Correntes conta (\"Era uma vez\" começa a frase)");
        assert_eq!(proporcao_maiuscula(&textos, "dragao"), None);
        let ira = vec!["A Ira cresce. Ele irá embora e irá voltar; a Ira não.".to_string()];
        assert_eq!(proporcao_maiuscula(&ira, "ira"), Some(1.0), "\"irá\" não é \"Ira\"");
        assert_eq!(proporcao_maiuscula(&["Ela viu a Koráli.".to_string()], "korali"), Some(1.0), "sem acento acha com acento");
        assert_eq!(peso_de_nome(Some(1.0)), 1.0);
        assert_eq!(peso_de_nome(Some(0.0)), 0.35);
        assert_eq!(peso_de_nome(None), 0.8);
    }

    #[test]
    fn dobra_acentos_e_tira_vazias() {
        assert_eq!(dobrar("Koráli, a Videira-Coral!"), "korali a videira coral");
        assert_eq!(palavras("o que é a Ira no lore?"), ["ira", "lore"]);
        assert_eq!(palavras("gancho 5"), ["gancho", "5"]);
    }
}
