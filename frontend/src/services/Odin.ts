import { Channel } from '@tauri-apps/api/core';
import { native } from './Desktop';
import type { Conferida, Fonte, Medidas, Motor, EstadoFonte, Nivel, Pesquisa, Resultado, Resumo, Reversa } from './OdinTexto';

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
export const abrir = (id: string) => native<Pesquisa | Reversa>('odin_abrir', { id });
export const apagar = (id: string) => native<void>('odin_apagar', { id });
export const cancelar = (requestId: string) => native<void>('cancel_job', { requestId });

export function pesquisar(requestId: string, pergunta: string, nivel: Nivel, onEvent: (e: EventoPesquisa) => void) {
  const events = new Channel<EventoPesquisa>(); events.onmessage = onEvent;
  return native<Pesquisa>('odin_pesquisar', { requestId, pergunta, nivel, events });
}

export const escolherImagem = () => native<string | null>('odin_escolher_imagem');
export const imagemRecebida = (arg: { dados?: string; url?: string }) => native<string>('odin_imagem_recebida', arg);
export const conferir = (caminho: string) => native<Conferida>('odin_reversa_conferir', { caminho });
export function reversa(requestId: string, caminho: string, sites: string[], onResultado: (r: Resultado) => void) {
  const events = new Channel<{ type: 'site'; resultado: Resultado }>(); events.onmessage = e => onResultado(e.resultado);
  return native<Reversa>('odin_reversa', { requestId, caminho, sites, confirmado: true, events });
}

/** Da Iris (ou de outro lugar) para a busca reversa do Odin. */
export const ODIN_REVERSA_EVENT = 'ayla-odin-reversa';
export function buscaReversa(caminho: string) {
  window.dispatchEvent(new CustomEvent(ODIN_REVERSA_EVENT, { detail: caminho }));
}
