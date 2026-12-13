import test from 'node:test';
import assert from 'node:assert/strict';
import { download, readRange } from '../src/services/Download.ts';

const signal = new AbortController().signal;
function partial(start, last, total, body) {
  return new Response(body, { status: 206, headers: { 'Content-Range': `bytes ${start}-${last}/${total}` } });
}

test('reúne os trechos de um pedido maior que o limite por resposta', async t => {
  const part = 16 << 20;
  const size = part + 2;
  const ranges = [];
  t.mock.method(globalThis, 'fetch', async (_, { headers }) => {
    ranges.push(headers.Range);
    if (ranges.length === 1) return partial(0, part - 1, size, new Uint8Array(part));
    return partial(part, size - 1, size, new Uint8Array([8, 9]));
  });
  const { total, blob } = await readRange('local', 0, size, signal);
  assert.deepEqual(ranges, [`bytes=0-${part - 1}`, `bytes=${part}-${size - 1}`]);
  assert.equal(total, size);
  assert.equal(blob.size, size);
  assert.deepEqual(new Uint8Array(await blob.slice(-2).arrayBuffer()), new Uint8Array([8, 9]));
});

test('recusa trecho incompleto, arquivo trocado e vídeo acima do limite', async t => {
  const replies = [partial(0, 2, 3, 'ab'), partial(0, 0, 3, 'a'), partial(0, 2, 4, 'abc'), partial(0, 0, 10, 'a')];
  t.mock.method(globalThis, 'fetch', async () => replies.shift());
  await assert.rejects(readRange('local', 0, 3, signal), /indisponível/);
  await assert.rejects(download('local', signal, 8, 'video/mp4'), /indisponível/);
  await assert.rejects(download('local', signal, 8, 'video/mp4'), /grande/);
  assert.equal(replies.length, 0);
});
