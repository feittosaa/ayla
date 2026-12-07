import { native } from './Desktop';
import { PDF, VIDEO, attachmentUrl, storedUrl } from './Wiki';

/** Serviço único de mídia da Athena e da Iris: o mesmo endereço, o mesmo leitor (MediaView) e o
 * mesmo "abrir no sistema" para imagens, vídeos e PDFs, venham de um cofre ou do chat. */
export type MediaKind = 'image' | 'video' | 'pdf';
/** Arquivo de uma raiz da Athena (cofre, notas, projeto) ou guardado na Ayla (anexo, imagem gerada). */
export type MediaRef = { root: string; path: string } | { file: string };

export const mediaKind = (name: string): MediaKind => PDF.test(name) ? 'pdf' : VIDEO.test(name) ? 'video' : 'image';
/** Endereço servido pelo núcleo (com `thumb`, a miniatura da imagem ou da 1ª página do PDF). */
export const mediaUrl = (media: MediaRef, thumb = false) => 'file' in media ? storedUrl(media.file, thumb) : attachmentUrl(media.root, media.path, thumb);
export const mediaKey = (media: MediaRef) => 'file' in media ? `arquivo:${media.file}` : `${media.root}|${media.path}`;
/** Abre no aplicativo padrão do sistema. */
export const openInSystem = (media: MediaRef) => native<void>('media_open', 'file' in media ? { file: media.file } : { root: media.root, path: media.path });
/** Caminho local da mídia, para anexá-la numa conversa nova da Ayla. */
export const localPath = (media: MediaRef) => native<string>('media_path', 'file' in media ? { file: media.file } : { root: media.root, path: media.path });
/** Mostra o arquivo selecionado no explorador de arquivos (só arquivos de pastas, não os guardados na Ayla). */
export const revealInFolder = (media: { root: string; path: string }) => native<void>('media_open', { root: media.root, path: media.path, reveal: true });
/** Copia a imagem para a área de transferência como PNG (o formato que os outros aplicativos colam). */
export function copyImage(media: MediaRef) {
  // A promessa vai direto no ClipboardItem: o WebKit só aceita a escrita dentro do clique.
  const png = (async () => {
    const blob = await (await fetch(mediaUrl(media))).blob();
    if (blob.type === 'image/png') return blob;
    const bitmap = await createImageBitmap(blob);
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width; canvas.height = bitmap.height;
    canvas.getContext('2d')!.drawImage(bitmap, 0, 0);
    bitmap.close();
    return new Promise<Blob>((done, fail) => canvas.toBlob(b => b ? done(b) : fail(new Error('Não deu para converter a imagem.')), 'image/png'));
  })();
  return navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
}
/** Copia o caminho do arquivo no computador. */
export const copyPath = async (media: MediaRef) => navigator.clipboard.writeText(await localPath(media));
