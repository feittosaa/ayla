import { Channel } from '@tauri-apps/api/core';
import { native } from './Desktop';
import type { Catalogos, Conferida, EventoMusica, EventoPdf, TrechoPdf, Fonte, Medidas, Motor, EstadoFonte, Musica, Nivel, Pesquisa, Resultado, Resumo, ResumoReverso, Reversa } from './OdinTexto';

export * from './OdinTexto';

export type EventoPesquisa =
  | { type: 'fase'; fase: 'plano' | 'busca' | 'leitura' | 'escrita' | 'fim'; texto: string }
  | { type: 'consultas'; rodada: number; lista: string[]; por: string }
  | { type: 'motor'; motor: Motor }
  | { type: 'fontes'; lista: Fonte[] }
  | { type: 'fonte'; url: string; estado: EstadoFonte; motivo: string; titulo: string; ms: number }
  | { type: 'progresso'; feitas: number; total: number }
  | { type: 'token'; text: string }
  | { type: 'limpar' }
  | { type: 'aviso'; texto: string }
  | { type: 'medidas'; medidas: Medidas }
  | { type: 'extrato'; texto: string; fontes: Fonte[] };

export const lista = () => native<Resumo[]>('odin_lista');
export const abrir = (id: string) => native<Pesquisa | Reversa | Musica | Catalogos | TrechoPdf>('odin_abrir', { id });
export const apagar = (id: string) => native<void>('odin_apagar', { id });
export const cancelar = (requestId: string) => native<void>('cancel_job', { requestId });

export function pesquisar(requestId: string, pergunta: string, nivel: Nivel, onEvent: (e: EventoPesquisa) => void) {
  const events = new Channel<EventoPesquisa>(); events.onmessage = onEvent;
  return native<Pesquisa>('odin_pesquisar', { requestId, pergunta, nivel, events });
}

export const escolherImagem = () => native<string | null>('odin_escolher_imagem');
export const imagemRecebida = (arg: { dados?: string; url?: string }) => native<string>('odin_imagem_recebida', arg);
export const conferir = (caminho: string) => native<Conferida>('odin_reversa_conferir', { caminho });
export function reversa(requestId: string, caminho: string, sites: string[], onResultado: (r: Resultado) => void, onResumo?: (r: ResumoReverso) => void, onFase?: (texto: string) => void) {
  const events = new Channel<{ type: 'site'; resultado: Resultado } | { type: 'resumo'; resumo: ResumoReverso } | { type: 'fase'; texto: string }>();
  events.onmessage = e => { if (e.type === 'site') onResultado(e.resultado); else if (e.type === 'resumo') onResumo?.(e.resumo); else onFase?.(e.texto); };
  return native<Reversa>('odin_reversa', { requestId, caminho, sites, confirmado: true, events });
}

/** Da Iris (ou de outro lugar) para a busca reversa do Odin. */
export const ODIN_REVERSA_EVENT = 'ayla-odin-reversa';
export function buscaReversa(caminho: string) {
  window.dispatchEvent(new CustomEvent(ODIN_REVERSA_EVENT, { detail: caminho }));
}

/** Busca de música por trecho da letra, gravação (WAV em base64) ou arquivo de áudio. */
export function musica(requestId: string, arg: { texto?: string; audio?: string; arquivo?: string }, onEvent: (e: EventoMusica) => void) {
  const events = new Channel<EventoMusica>(); events.onmessage = onEvent;
  return native<Musica>('odin_musica', { requestId, texto: arg.texto ?? null, audio: arg.audio ?? null, arquivo: arg.arquivo ?? null, events });
}
export const escolherAudio = () => native<string | null>('odin_escolher_audio');

/** Procura na web os PDFs em que o trecho aparece. */
export function trechoPdf(requestId: string, trecho: string, onEvent: (e: EventoPdf) => void) {
  const events = new Channel<EventoPdf>(); events.onmessage = onEvent;
  return native<TrechoPdf>('odin_trecho_pdf', { requestId, trecho, events });
}

