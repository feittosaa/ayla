// Fichas de RPG pela conversa: mesmos tipos do núcleo (`core/fichas.rs`).
export type Traco = { titulo: string; descricao: string };
export type Valor = number | string | Traco[];
export type Valores = Record<string, Valor>;
/** O que aconteceu com o cartão (guardado na resposta, para voltar igual ao reabrir a conversa). */
export type FichaSituacao = { estado: 'aplicado'; mudouFora?: boolean; renomeado?: string | null; arquivo?: string | null } | { estado: 'cancelado' };
/** Cartão da conversa: a mudança proposta, para confirmar. A ficha é o PDF do cofre (`root`/`path`) a partir de `primeira`. */
export type FichaCard = { root: string; path: string; primeira: number; pdf: string; nome: string; valores: Valores; mudancas: { rotulo: string; antes: string; depois: string }[]; situacao?: FichaSituacao };
