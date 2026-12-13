/** Cada resposta do núcleo contém no máximo 16 MiB. O fim do intervalo é exclusivo. */
const PART = 16 * 1024 * 1024;

export async function readRange(src: string, begin: number, end: number, signal: AbortSignal, expectedTotal?: number) {
  if (!Number.isSafeInteger(begin) || !Number.isSafeInteger(end) || begin < 0 || end <= begin) throw new Error('indisponível');
  const parts: Blob[] = [];
  let total = expectedTotal;
  let type = '';
  let start = begin;
  do {
    const last = Math.min(start + PART, end) - 1;
    const response = await fetch(src, { headers: { Range: `bytes=${start}-${last}` }, signal });
    const match = /^bytes (\d+)-(\d+)\/(\d+)$/.exec(response.headers.get('Content-Range') ?? '');
    const size = Number(match?.[3]);
    if (response.status !== 206 || !match || !Number.isSafeInteger(size) || size <= start ||
        (total !== undefined && total !== size) || Number(match[1]) !== start ||
        Number(match[2]) !== Math.min(last, size - 1)) throw new Error('indisponível');
    total = size;
    type = response.headers.get('Content-Type') ?? '';
    const part = await response.blob();
    if (part.size !== Number(match[2]) - start + 1) throw new Error('indisponível');
    parts.push(part);
    start += part.size;
  } while (start < Math.min(total, end));
  return { total, blob: parts.length === 1 ? parts[0] : new Blob(parts, { type }) };
}

/** O player do WebKit usa um Blob local para vídeos da Athena e da Iris. */
export async function download(src: string, signal: AbortSignal, max: number, fallbackType: string): Promise<Blob> {
  const { total } = await readRange(src, 0, 1, signal);
  if (total > max) throw new Error('grande');
  const { blob } = await readRange(src, 0, total, signal, total);
  return blob.type ? blob : blob.slice(0, blob.size, fallbackType);
}
