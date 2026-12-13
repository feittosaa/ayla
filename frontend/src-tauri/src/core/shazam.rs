//! Reconhecimento de música pelo Shazam: a assinatura do áudio (picos de frequência ao longo do
//! tempo, no formato que o aplicativo do Shazam envia) é calculada neste computador; só ela sai,
//! nunca o som. Áudio de entrada: mono, 16 kHz, PCM 16 bits.
//!
//! O formato segue a engenharia reversa pública do aplicativo (projetos SongRec e shazamio):
//! janelas de 2048 amostras a cada 128, espalhamento dos picos no tempo e na frequência, picos
//! em quatro faixas (250–520, 520–1450, 1450–3500 e 3500–5500 Hz) e um cabeçalho com CRC-32.
use serde::Serialize;
use serde_json::{json, Value};
use std::f32::consts::PI;

const TAMANHO: usize = 2048;
const BINS: usize = TAMANHO / 2 + 1;
const HISTORICO: usize = 256;
pub const TAXA: u32 = 16_000;

#[derive(Clone, Copy, Debug)]
struct Pico { fft: u32, magnitude: u16, bin: u16 }

/// Assinatura pronta para enviar.
#[derive(Clone, Debug)]
pub struct Assinatura { pub amostras: usize, bandas: [Vec<Pico>; 4] }

impl Assinatura {
    pub fn picos(&self) -> usize { self.bandas.iter().map(Vec::len).sum() }
    pub fn duracao_ms(&self) -> u64 { self.amostras as u64 * 1000 / u64::from(TAXA) }

    /// Binário da assinatura (cabeçalho de 48 bytes, CRC-32 e uma seção por faixa).
    pub fn binario(&self) -> Vec<u8> {
        let mut conteudo = Vec::new();
        for (banda, picos) in self.bandas.iter().enumerate() {
            if picos.is_empty() { continue; }
            let mut p = Vec::new();
            let mut anterior = 0u32;
            for pico in picos {
                if pico.fft - anterior >= 255 {
                    p.push(0xff);
                    p.extend_from_slice(&pico.fft.to_le_bytes());
                    anterior = pico.fft;
                }
                p.push((pico.fft - anterior) as u8);
                p.extend_from_slice(&pico.magnitude.to_le_bytes());
                p.extend_from_slice(&pico.bin.to_le_bytes());
                anterior = pico.fft;
            }
            conteudo.extend_from_slice(&(0x6003_0040u32 + banda as u32).to_le_bytes());
            conteudo.extend_from_slice(&(p.len() as u32).to_le_bytes());
            let resto = (4 - p.len() % 4) % 4;
            conteudo.extend_from_slice(&p);
            conteudo.extend(std::iter::repeat_n(0u8, resto));
        }
        let mut corpo = Vec::with_capacity(48 + 8 + conteudo.len());
        let u = |v: u32| v.to_le_bytes();
        corpo.extend_from_slice(&u(0xcafe_2580)); // magia
        corpo.extend_from_slice(&u(0)); // CRC-32, logo abaixo
        corpo.extend_from_slice(&u(conteudo.len() as u32 + 8));
        corpo.extend_from_slice(&u(0x9411_9c00)); // magia
        corpo.extend_from_slice(&[0u8; 12]);
        corpo.extend_from_slice(&u(3 << 27)); // 16 kHz
        corpo.extend_from_slice(&[0u8; 8]);
        corpo.extend_from_slice(&u((self.amostras as f64 + f64::from(TAXA) * 0.24) as u32));
        corpo.extend_from_slice(&u((15 << 19) + 0x40000));
        corpo.extend_from_slice(&u(0x4000_0000));
        corpo.extend_from_slice(&u(conteudo.len() as u32 + 8));
        corpo.extend_from_slice(&conteudo);
        let crc = crc32(&corpo[8..]);
        corpo[4..8].copy_from_slice(&crc.to_le_bytes());
        corpo
    }

    pub fn uri(&self) -> String {
        use base64::Engine;
        format!("data:audio/vnd.shazam.sig;base64,{}", base64::engine::general_purpose::STANDARD.encode(self.binario()))
    }
}

fn crc32(dados: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in dados {
        crc ^= u32::from(b);
        for _ in 0..8 { crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 }; }
    }
    !crc
}

/// FFT complexa iterativa (radix 2) no lugar.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1; }
        j |= bit;
        if i < j { re.swap(i, j); im.swap(i, j); }
    }
    let mut tamanho = 2;
    while tamanho <= n {
        let angulo = -2.0 * PI / tamanho as f32;
        let (wr, wi) = (angulo.cos(), angulo.sin());
        for inicio in (0..n).step_by(tamanho) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..tamanho / 2 {
                let (a, b) = (inicio + k, inicio + k + tamanho / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr; im[b] = im[a] - ti;
                re[a] += tr; im[a] += ti;
                let novo = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = novo;
            }
        }
        tamanho <<= 1;
    }
}

struct Gerador {
    amostras: Vec<f32>,
    posicao: usize,
    janela: Vec<f32>,
    ffts: Vec<Vec<f32>>,
    espalhadas: Vec<Vec<f32>>,
    escritas: usize,
    bandas: [Vec<Pico>; 4],
}

impl Gerador {
    fn novo() -> Self {
        // Janela de Hanning de 2050 pontos sem as pontas.
        let janela = (1..=TAMANHO).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (TAMANHO as f32 + 1.0)).cos()).collect();
        Self { amostras: vec![0.0; TAMANHO], posicao: 0, janela, ffts: vec![vec![0.0; BINS]; HISTORICO], espalhadas: vec![vec![0.0; BINS]; HISTORICO], escritas: 0, bandas: Default::default() }
    }

    fn indice(&self, deslocamento: isize) -> usize { (self.escritas as isize + deslocamento).rem_euclid(HISTORICO as isize) as usize }

    fn processar(&mut self, bloco: &[i16]) {
        for &a in bloco { self.amostras[self.posicao] = f32::from(a); self.posicao = (self.posicao + 1) % TAMANHO; }
        let mut re: Vec<f32> = (0..TAMANHO).map(|i| self.amostras[(i + self.posicao) % TAMANHO] * self.janela[i]).collect();
        let mut im = vec![0.0f32; TAMANHO];
        fft(&mut re, &mut im);
        let saida: Vec<f32> = (0..BINS).map(|i| ((re[i] * re[i] + im[i] * im[i]) / (1 << 17) as f32).max(1e-10)).collect();
        let atual = self.indice(0);
        self.ffts[atual] = saida.clone();

        // Espalhamento na frequência (o maior de cada bin e dos dois seguintes)…
        let mut espalhada = saida;
        for p in 0..BINS - 3 { espalhada[p] = espalhada[p].max(espalhada[p + 1]).max(espalhada[p + 2]); }
        // …e no tempo (as janelas de 1, 3 e 6 passos atrás guardam o maior).
        for p in 0..BINS {
            let mut maior = espalhada[p];
            for atras in [1isize, 3, 6] {
                let i = self.indice(-atras);
                maior = maior.max(self.espalhadas[i][p]);
                self.espalhadas[i][p] = maior;
            }
        }
        self.espalhadas[atual] = espalhada;
        self.escritas += 1;
        if self.escritas >= 46 { self.reconhecer_picos(); }
    }

    fn reconhecer_picos(&mut self) {
        let f46 = &self.ffts[self.indice(-46)];
        let e49 = &self.espalhadas[self.indice(-49)];
        let outras: Vec<usize> = [-53isize, -45].into_iter().chain((165..=200).step_by(7)).chain((214..=249).step_by(7)).map(|d| self.indice(d)).collect();
        for bin in 10..1015 {
            let v = f46[bin];
            if v < 1.0 / 64.0 || v < e49[bin - 1] { continue; }
            let mut vizinho = 0.0f32;
            for d in [-10isize, -7, -3, 1, 2, 5, 8] { vizinho = vizinho.max(e49[(bin as isize + d) as usize]); }
            if v <= vizinho { continue; }
            let mut tempo = vizinho;
            for &i in &outras { tempo = tempo.max(self.espalhadas[i][bin - 1]); }
            if v <= tempo { continue; }
            let mag = |x: f32| (x.max(1.0 / 64.0)).ln() * 1477.3 + 6144.0;
            let (m, antes, depois) = (mag(v), mag(f46[bin - 1]), mag(f46[bin + 1]));
            let variacao1 = m * 2.0 - antes - depois;
            if variacao1 <= 0.0 { continue; }
            let variacao2 = (depois - antes) * 32.0 / variacao1;
            let bin_corrigido = bin as f32 * 64.0 + variacao2;
            let hz = bin_corrigido * (TAXA as f32 / 2.0 / 1024.0 / 64.0);
            let banda = if hz > 250.0 && hz < 520.0 { 0 } else if hz > 520.0 && hz < 1450.0 { 1 } else if hz > 1450.0 && hz < 3500.0 { 2 } else if hz > 3500.0 && hz <= 5500.0 { 3 } else { continue };
            self.bandas[banda].push(Pico { fft: (self.escritas - 46) as u32, magnitude: m as u16, bin: bin_corrigido as u16 });
        }
    }
}

/// Assinatura de um trecho (mono, 16 kHz). O Shazam reconhece bem com 8 a 12 segundos.
pub fn assinatura(amostras: &[i16]) -> Assinatura {
    let mut g = Gerador::novo();
    for bloco in amostras.as_chunks::<128>().0 { g.processar(bloco); }
    Assinatura { amostras: amostras.len() / 128 * 128, bandas: g.bandas }
}

/// Trechos de até `segundos` para tentar no Shazam, espalhados pela gravação inteira (do começo
/// ao fim, com sobreposição), dos mais "cheios" (mais energia) primeiro.
pub fn trechos(amostras: &[i16], segundos: usize, maximo: usize) -> Vec<(usize, &[i16])> {
    let janela = segundos * TAXA as usize;
    if amostras.len() <= janela + TAXA as usize * 2 { return vec![(0, amostras)]; }
    let passo = janela / 2;
    let mut lista: Vec<(usize, &[i16], f64)> = (0..=amostras.len().saturating_sub(janela)).step_by(passo)
        .map(|i| { let t = &amostras[i..i + janela]; (i, t, t.iter().map(|&a| f64::from(a).abs()).sum::<f64>() / t.len() as f64) }).collect();
    // O fim da gravação também entra.
    let fim = amostras.len() - janela;
    if lista.last().is_some_and(|l| l.0 != fim) { let t = &amostras[fim..]; lista.push((fim, t, t.iter().map(|&a| f64::from(a).abs()).sum::<f64>() / t.len() as f64)); }
    lista.sort_by(|a, b| b.2.total_cmp(&a.2));
    lista.into_iter().take(maximo).map(|(i, t, _)| (i, t)).collect()
}

/// Música reconhecida pelo Shazam.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Reconhecida { pub titulo: String, pub artista: String, pub url: String, pub capa: Option<String>, pub letra: Vec<String>, pub album: Option<String>, pub ano: Option<String>, pub deslocamento_s: Option<f64> }

/// Corpo do pedido ao Shazam.
pub fn pedido(a: &Assinatura, agora_ms: u64) -> Value {
    json!({"geolocation":{"altitude":300,"latitude":45,"longitude":2},
        "signature":{"samplems":a.duracao_ms(),"timestamp":agora_ms,"uri":a.uri()},
        "timestamp":agora_ms,"timezone":"America/Sao_Paulo"})
}

/// Endereço do pedido (dois identificadores aleatórios a cada vez, como o aplicativo faz).
pub fn endereco(id1: &str, id2: &str) -> String {
    format!("https://amp.shazam.com/discovery/v5/pt-BR/BR/android/-/tag/{id1}/{id2}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3")
}

/// Lê a resposta: a música, se houver.
pub fn ler(v: &Value) -> Option<Reconhecida> {
    let t = v.get("track")?;
    let titulo = t["title"].as_str()?.to_string();
    let metadado = |nome: &str| t["sections"].as_array().into_iter().flatten().flat_map(|s| s["metadata"].as_array().into_iter().flatten())
        .find(|m| m["title"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(nome))).and_then(|m| m["text"].as_str()).map(str::to_string);
    let letra = t["sections"].as_array().into_iter().flatten().find(|s| s["type"] == "LYRICS")
        .and_then(|s| s["text"].as_array()).map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    Some(Reconhecida {
        titulo, artista: t["subtitle"].as_str().unwrap_or_default().to_string(), url: t["url"].as_str().unwrap_or_default().to_string(),
        capa: t["images"]["coverarthq"].as_str().or(t["images"]["coverart"].as_str()).map(str::to_string), letra,
        album: metadado("Album").or_else(|| metadado("Álbum")), ano: metadado("Released").or_else(|| metadado("Lançado")),
        deslocamento_s: v["matches"][0]["offset"].as_f64(),
    })
}

/// Envia a assinatura de um trecho ao Shazam. `Ok(None)`: o Shazam não reconheceu.
pub async fn reconhecer(client: &reqwest::Client, a: &Assinatura) -> Result<Option<Reconhecida>, String> {
    let agora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    let resposta = client.post(endereco(&uuid(), &uuid()))
        .header(reqwest::header::USER_AGENT, "Dalvik/2.1.0 (Linux; U; Android 13; Pixel 6 Build/TQ3A.230805.001)")
        .header("X-Shazam-Platform", "ANDROID").header(reqwest::header::ACCEPT, "application/json").header(reqwest::header::ACCEPT_LANGUAGE, "pt-BR")
        .json(&pedido(a, agora)).timeout(std::time::Duration::from_secs(15)).send().await.map_err(|_| "o Shazam não respondeu".to_string())?;
    let codigo = resposta.status().as_u16();
    if codigo == 429 { return Err("o Shazam limitou as buscas por agora".into()); }
    if !(200..300).contains(&codigo) { return Err(format!("o Shazam respondeu {codigo}")); }
    let v: Value = resposta.json().await.map_err(|_| "resposta inválida do Shazam".to_string())?;
    Ok(ler(&v))
}

/// Amostras de um WAV mono 16 kHz de 16 bits (o formato que a Ayla grava e normaliza).
pub fn ler_wav(caminho: &std::path::Path) -> Result<Vec<i16>, String> {
    let mut r = hound::WavReader::open(caminho).map_err(|_| "Use um arquivo WAV válido".to_string())?;
    let spec = r.spec();
    if spec.sample_rate != TAXA || spec.channels != 1 || spec.bits_per_sample != 16 { return Err("O áudio precisa estar em mono, 16 kHz, 16 bits".into()); }
    Ok(r.samples::<i16>().map(|s| s.unwrap_or(0)).collect())
}

/// Identificador aleatório no formato UUID, em maiúsculas.
pub fn uuid() -> String {
    let mut b = [0u8; 16];
    getrandom(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn getrandom(b: &mut [u8]) {
    use std::io::Read;
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).is_err() {
        let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64 | 1;
        for v in b.iter_mut() { x ^= x << 13; x ^= x >> 7; x ^= x << 17; *v = x as u8; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reconhecimento real (`AYLA_SHAZAM_WAV`: WAV mono 16 kHz de uma música).
    #[tokio::test]
    #[ignore = "envia a assinatura de um áudio de teste ao Shazam"]
    async fn shazam_real() {
        let amostras = ler_wav(std::path::Path::new(&std::env::var("AYLA_SHAZAM_WAV").unwrap())).unwrap();
        let client = reqwest::Client::new();
        for (inicio, t) in trechos(&amostras, 10, 3) {
            let a = assinatura(t);
            let r = reconhecer(&client, &a).await;
            println!("TRECHO {}s PICOS {} -> {:?}", inicio / TAXA as usize, a.picos(), r.as_ref().map(|o| o.as_ref().map(|x| format!("{} - {}", x.titulo, x.artista))));
            if let Ok(Some(_)) = r { return; }
        }
        panic!("não reconheceu");
    }

    #[test]
    fn crc_conhecido() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn fft_de_um_seno() {
        let mut re: Vec<f32> = (0..64).map(|i| (2.0 * PI * 4.0 * i as f32 / 64.0).sin()).collect();
        let mut im = vec![0.0; 64];
        fft(&mut re, &mut im);
        let mag: Vec<f32> = (0..32).map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt()).collect();
        let maior = mag.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(maior, 4);
        assert!((mag[4] - 32.0).abs() < 0.01);
    }

    #[test]
    fn assinatura_de_tons_tem_picos_nas_faixas_e_cabecalho_certo() {
        // Três segundos com tons que mudam (picos que aparecem e somem).
        let amostras: Vec<i16> = (0..TAXA as usize * 3).map(|i| {
            let t = i as f32 / TAXA as f32;
            let f = [440.0, 880.0, 2000.0, 4000.0][(t * 4.0) as usize % 4];
            ((2.0 * PI * f * t).sin() * 8000.0) as i16
        }).collect();
        let a = assinatura(&amostras);
        assert!(a.picos() > 0, "achou picos");
        let b = a.binario();
        assert_eq!(&b[0..4], &0xcafe_2580u32.to_le_bytes());
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), crc32(&b[8..]));
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize, b.len() - 48);
        assert!(a.uri().starts_with("data:audio/vnd.shazam.sig;base64,"));
    }

    #[test]
    fn trechos_cobrem_a_gravacao_e_comecam_pelos_mais_cheios() {
        let mut amostras = vec![10i16; TAXA as usize * 40];
        for a in &mut amostras[TAXA as usize * 30..TAXA as usize * 36] { *a = 9000; }
        let t = trechos(&amostras, 10, 3);
        assert_eq!(t.len(), 3);
        assert!(t[0].0 >= TAXA as usize * 25 && t[0].0 <= TAXA as usize * 30);
        assert_eq!(trechos(&amostras[..TAXA as usize * 11], 10, 3).len(), 1);
    }

    #[test]
    fn le_a_resposta() {
        let v = json!({"matches":[{"offset":42.5}],"track":{"title":"Song","subtitle":"Artist","url":"https://www.shazam.com/track/1","images":{"coverart":"c"},
            "sections":[{"type":"SONG","metadata":[{"title":"Album","text":"Disco"},{"title":"Released","text":"1999"}]},{"type":"LYRICS","text":["linha 1","linha 2"]}]}});
        let r = ler(&v).unwrap();
        assert_eq!((r.titulo.as_str(), r.artista.as_str(), r.album.as_deref(), r.ano.as_deref(), r.letra.len(), r.deslocamento_s), ("Song", "Artist", Some("Disco"), Some("1999"), 2, Some(42.5)));
        assert!(ler(&json!({"matches":[]})).is_none());
        let u = uuid();
        assert_eq!((u.len(), &u[14..15]), (36, "4"));
    }
}
