import test from 'node:test';
import assert from 'node:assert/strict';
import { branchReview } from '../src/services/BranchReview.ts';

test('gerar de novo e editar na nuvem manual pedem a própria confirmação', () => {
  // A caixa de texto confirmada não vale para outra mensagem.
  assert.deepEqual(branchReview(true, { }, 'public', true), { confirm: true, sensitivity: 'uncertain', reviewed: false });
  assert.deepEqual(branchReview(true, { confirmed: false }, 'public', true).confirm, true);
  assert.deepEqual(branchReview(true, { confirmed: true }, 'uncertain', false), { confirm: false, sensitivity: 'public', reviewed: true });
});

test('mensagem nova e outros modos não mudam', () => {
  assert.deepEqual(branchReview(true, null, 'public', true), { confirm: false, sensitivity: 'public', reviewed: true });
  assert.deepEqual(branchReview(false, {}, 'uncertain', false), { confirm: false, sensitivity: 'uncertain', reviewed: false });
});
