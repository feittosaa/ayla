import type { ComponentType } from 'react';

/** Extensões locais opcionais (`frontend/extras/ui`, outro repositório). Sem a pasta, nada aparece. */
export type Extras = {
  /** Cartão guardado com a resposta privada (`extras.extra`). */
  Resultados?: ComponentType<{ dados: unknown; onError: (text: string) => void }>;
  /** Linha em Configurações › Busca de imagens e pesquisa. */
  Configuracao?: ComponentType;
};
const found = import.meta.glob<Extras>('../../extras/ui/index.tsx', { eager: true });
export const extras: Extras = Object.values(found)[0] ?? {};
export const hasExtras = Object.keys(found).length > 0;
