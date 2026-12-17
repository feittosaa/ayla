/** Nuvem manual: a confirmação "o pedido é público" vale só para o texto que ela cobriu. Gerar de
 * novo e editar mandam outro texto (o da mensagem antiga ou o editado), então pedem a própria
 * confirmação (F-caeb3449c6; decisão delegada pelo usuário em 17/12/2026). */
import type { Sensitivity } from './Desktop';
export type Review = { confirm: boolean; sensitivity: Sensitivity; reviewed: boolean };

export function branchReview(manualCloud: boolean, branch: { confirmed?: boolean } | null, sensitivity: Sensitivity, reviewed: boolean): Review {
  // Sem versão nova (mensagem da caixa) ou fora da nuvem manual: vale o que está na caixa.
  if (!branch || !manualCloud) return { confirm: false, sensitivity, reviewed };
  if (!branch.confirmed) return { confirm: true, sensitivity: 'uncertain', reviewed: false };
  return { confirm: false, sensitivity: 'public', reviewed: true };
}
