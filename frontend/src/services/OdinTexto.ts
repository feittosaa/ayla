// Tipos e texto do Odin, sem chamadas ao núcleo (testáveis no Node).
/** Odin: pesquisa profunda na internet e busca reversa de imagens. */
export type Nivel = 'rapida' | 'profunda' | 'exaustiva';
export const NIVEIS: { id: Nivel; nome: string; resumo: string }[] = [
  { id: 'rapida', nome: 'Rápida', resumo: '~20 páginas, menos de 1 min' },
  { id: 'profunda', nome: 'Profunda', resumo: '~100 páginas, poucos minutos' },
  { id: 'exaustiva', nome: 'Exaustiva', resumo: '~400 páginas, até ~15 min' },
];

export type EstadoFonte = 'fila' | 'lida' | 'citada' | 'bloqueada' | 'falhou';
export type Fonte = { n?: number; url: string; titulo: string; dominio: string; motores: string[]; estado: EstadoFonte; motivo?: string; ms?: number; trechos?: number };
export type Motor = { motor: string; ok: number; falhas: number; itens: number; ms_medio?: number; erro?: string | null };
export type ConsultaFonte = {
  dominio: string; consulta: string; abrir_interna?: string | null;
  motores: { nome: string; itens: number; erro: string | null }[];
  itens: Pick<Fonte, 'url' | 'titulo'>[];
};
export type Medidas = Record<string, number | Motor[] | undefined> & { motores?: Motor[] };
export type Pesquisa = {
  id: string; tipo: 'pesquisa'; titulo: string; criada: number; pergunta: string; nivel: Nivel; estado: 'pronta' | 'interrompida' | 'sem_relatorio';
  relatorio: string; extrato?: string; videos?: { url: string; titulo: string; duracao_s: number | null; altura: number | null }[]; origem: string; avisos?: string[]; consultas: string[]; consultas_fontes?: ConsultaFonte[]; fontes: Fonte[]; medidas: Medidas;
};
export type ItemReverso = { titulo: string; url: string; miniatura?: string | null; semelhanca?: number | null; detalhe: string; imagem?: string; largura?: number; altura?: number };
/** Resumo da busca reversa: provável original, o que é e quem é (nomes citados nas páginas achadas). */
export type ResumoReverso = {
  original?: { imagem: string; largura: number; altura: number; pagina?: string | null; titulo?: string | null; site: string } | null;
  o_que_e: string[];
  nomes: { nome: string; tipo: 'perfil' | 'nome' | 'reconhecido'; rede: string; url: string; sites: string[] }[];
  pedidos: { titulo: string; url: string }[];
  paginas_lidas: number; ms: number;
};
export type Resultado = { site: string; nome: string; estado: 'ok' | 'vazio' | 'abrir' | 'bloqueado' | 'erro'; mensagem: string; abrir?: string | null; itens: ItemReverso[]; ms: number; etiquetas?: string[]; verificar?: boolean };
export type Reversa = { id: string; tipo: 'reversa'; titulo: string; criada: number; estado: string; nome: string; miniatura: string; resultados: Resultado[]; resumo?: ResumoReverso; medidas: Record<string, number> };
export type Resumo = { id: string; tipo: 'pesquisa' | 'reversa' | 'musica' | 'catalogos' | 'pdf'; titulo: string; criada: number; estado: string; pergunta?: string | null };
export type ResultadoCatalogo = {
  dominio: string; direta: string | null; busca_dominio: string | null;
  abrir_direta: string | null; abrir_dominio: string; ms: number;
  itens: { url: string; titulo: string; motores: string[] }[];
};
export type Catalogos = {
  tipo: 'catalogos'; id: string; titulo: string; pergunta: string;
  estado: 'pronta' | 'interrompida'; resultados: ResultadoCatalogo[]; ms: number;
};
/** Busca de música. */
export type Lembrado = { linhas: string[]; frase: string; pontos: number };
export type Video = { id: string; titulo: string; canal: string; duracao: string; visualizacoes: number };
export type Deezer = { previa?: string | null; capa?: string | null; link?: string | null; popularidade: number; artista: string };
export type Achada = { titulo: string; artista: string; pontos: number; fontes: string[]; lembrados: Lembrado[]; genius?: string | null; capa?: string | null; ano?: string | null;
  shazam?: string | null; youtube?: Video | null; deezer?: Deezer | null; letra: boolean; versoes: string[] };
export type Transcricao = { leitura: string; texto: string; ms: number };
export type Reconhecida = { titulo: string; artista: string; url: string; capa?: string | null; letra: string[]; album?: string | null; ano?: string | null; deslocamento_s?: number | null };
export type Musica = { id: string; tipo: 'musica'; titulo: string; criada: number; estado: string; pergunta: string | null; audio: boolean; arquivo: string | null; duracao_s: number;
  shazam: Reconhecida | null; transcricoes: Transcricao[]; resultados: Achada[]; consultas: string[]; avisos: string[]; medidas: Record<string, unknown> };
export type EventoMusica =
  | { type: 'fase'; texto: string }
  | { type: 'consultas'; lista: string[] }
  | { type: 'motores'; lista: Motor[] }
  | { type: 'transcricao'; transcricao: Transcricao }
  | { type: 'shazam'; musica: Reconhecida };
export type Conferida = { previa: string; largura: number; altura: number; kb: number; conferida: { rosto?: boolean; documento?: boolean } | null; sites: { id: string; nome: string }[] };

/** Números das fontes no relatório (`[3]`) viram links para a página citada. */
export function citacoes(texto: string, fontes: Fonte[]) {
  const por = new Map(fontes.filter(f => f.n).map(f => [f.n!, f.url]));
  return texto.replace(/\[(\d{1,3})\](?!\()/g, (todo, n) => { const url = por.get(Number(n)); return url ? `[\\[${n}\\]](${url})` : todo; });
}

/** Relatório em Markdown com a lista de fontes, para a Athena. */
export function comoNota(p: Pesquisa) {
  const citadas = p.fontes.filter(f => f.n).map(f => `${f.n}. [${f.titulo || f.dominio}](${f.url})`);
  return `${(p.relatorio || p.extrato || '').trim()}\n\n## Fontes\n\n${citadas.join('\n')}\n\n---\nPesquisa do Odin (${NIVEIS.find(n => n.id === p.nivel)?.nome ?? p.nivel}) em ${new Date(p.criada * 1000).toLocaleString('pt-BR')}: “${p.pergunta}”\n`;
}

/** Trecho em PDF: um PDF da web em que o trecho aparece, com a página (a impressa, quando reconhecida). */
export type AchadoPdf = { url: string; titulo: string; pagina: number; impressa: number | null; exato: boolean; cobertura: number; contexto: string };
export type TrechoPdf = { id: string; tipo: 'pdf'; titulo: string; criada: number; estado: string; pergunta: string; consultas: string[];
  resultados: AchadoPdf[]; falhas: { url: string; motivo: string }[]; lidos: number; medidas: { total_ms: number } };
export type EventoPdf =
  | { type: 'fase'; texto: string }
  | { type: 'consultas'; lista: string[] }
  | { type: 'lido'; n: number; total: number };

