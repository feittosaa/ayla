import { useEffect, useRef, useState, type ReactNode } from 'react';
import { FileIcon, FolderIcon, ImageIcon, ImportIcon, VideoIcon } from './Icons';
import { errorText, native } from '../services/Desktop';

type Kind = 'note' | 'image' | 'pdf' | 'video' | 'book';
type Item = { name: string; kind: Kind; size: number; thumb?: string | null };
type Picked = { paths: string[]; items: Item[]; skipped: number };

const NOMES: Record<Kind, [string, string]> = {
  note: ['nota', 'notas'], image: ['imagem', 'imagens'], pdf: ['PDF', 'PDFs'], video: ['vídeo', 'vídeos'], book: ['livro', 'livros'],
};
/** Até quantos itens aparecem na revisão (uma pasta enorme não trava a tela; o resumo conta todos). */
const MOSTRAR = 200;
const contar = (n: number, [um, varios]: [string, string]) => `${n} ${n === 1 ? um : varios}`;

function tamanho(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 / 1024).toFixed(1).replace('.', ',')} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1).replace('.', ',')} GB`;
}

function icone(kind: Kind): ReactNode {
  if (kind === 'image') return <ImageIcon size={22} />;
  if (kind === 'video') return <VideoIcon size={22} />;
  return <FileIcon size={22} />;
}

/** Importar para a Athena, o mesmo diálogo nas Notas e na Biblioteca. Primeiro escolher (arquivos,
 * só imagens ou uma pasta inteira); depois revisar o que entra e confirmar. Nada é copiado antes de
 * "Importar"; os originais ficam onde estão. `images`: abre direto o seletor de imagens (botão da pasta). */
export function ImportDialog({ books = false, images = false, root, folder, place, onDone, onClose }: {
  /** Biblioteca: `.epub`/`.cbz` para os Importados; senão, notas (`.txt`/`.md`), imagens, PDFs e vídeos na pasta. */
  books?: boolean; images?: boolean; root?: string; folder?: string; place: string; onDone: () => void; onClose: () => void;
}) {
  const [busy, setBusy] = useState<'' | 'pick' | 'copy'>('');
  const [picked, setPicked] = useState<Picked | null>(null);
  const [error, setError] = useState('');
  const started = useRef(false);

  async function pick(wholeFolder: boolean, onlyImages = false) {
    setBusy('pick'); setError('');
    try {
      const got = await native<Picked & { cancelled?: boolean }>(books ? 'library_import_pick' : 'athena_import_pick',
        books ? { wholeFolder } : { wholeFolder, images: onlyImages });
      if (got.cancelled) { if (images && !picked) onClose(); return; }
      setPicked(got);
    } catch (e) { setError(errorText(e)); } finally { setBusy(''); }
  }
  async function confirm() {
    if (!picked) return;
    setBusy('copy'); setError('');
    try {
      await native(books ? 'library_import' : 'athena_import', books ? { paths: picked.paths } : { root, folder, paths: picked.paths });
      onDone(); onClose();
    } catch (e) { setError(errorText(e)); setBusy(''); }
  }
  useEffect(() => {
    if (images && !started.current) { started.current = true; void pick(false, true); }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [images]);

  // Durante a escolha dá para fechar (o seletor do sistema pode ficar atrás); só a cópia segura.
  const close = () => { if (busy !== 'copy') onClose(); };
  const items = picked?.items ?? [];
  const resumo = (Object.keys(NOMES) as Kind[]).map(k => [k, items.filter(i => i.kind === k).length] as const).filter(([, n]) => n > 0)
    .map(([k, n]) => contar(n, NOMES[k]));
  const total = items.reduce((s, i) => s + i.size, 0);
  const titulo = books ? 'Importar livros' : images ? 'Importar imagens' : 'Importar para a Athena';

  return <div className="dialog-backdrop" onClick={close}>
    <div className={`dialog import-dialog${picked ? ' reviewing' : ''}`} role="dialog" aria-modal="true" aria-labelledby="import-title" onClick={e => e.stopPropagation()} onKeyDown={e => { if (e.key === 'Escape') close(); }}>
      <header className="import-head">
        <h2 id="import-title"><ImportIcon size={18} /> {picked ? 'Confira antes de importar' : titulo}</h2>
        <span className="import-place" title="Para onde as cópias vão"><FolderIcon size={14} /> {place}</span>
      </header>

      {!picked && !images && <>
        <div className="import-choices">
          <button type="button" className="import-choice" disabled={!!busy} onClick={() => void pick(false)}>
            <span className="import-choice-icon">{books ? <FileIcon size={22} /> : <FileIcon size={22} />}</span>
            <b>Escolher arquivos</b>
            <small>{books ? 'Livros .epub e mangás .cbz' : 'Notas (.md, .txt), imagens, PDFs e vídeos'}</small>
          </button>
          {!books && <button type="button" className="import-choice" disabled={!!busy} onClick={() => void pick(false, true)}>
            <span className="import-choice-icon"><ImageIcon size={22} /></span>
            <b>Só imagens</b>
            <small>PNG, JPG, WebP, GIF, SVG…</small>
          </button>}
          <button type="button" className="import-choice" disabled={!!busy} onClick={() => void pick(true)}>
            <span className="import-choice-icon"><FolderIcon size={22} /></span>
            <b>Uma pasta inteira</b>
            <small>{books ? 'Cada subpasta vira uma série' : 'Com as subpastas; só o que a Athena abre'}</small>
          </button>
        </div>
        <p className="import-hint">Você revisa o que foi escolhido antes de qualquer cópia. Os originais ficam onde estão.</p>
      </>}

      {!picked && busy === 'pick' && <p role="status" className="import-hint">Esperando a escolha no seletor…</p>}

      {picked && <>
        <p className="import-summary">
          {items.length ? <>{resumo.join(' · ')} <span>· {tamanho(total)}</span></> : 'Nada do que foi escolhido pode entrar.'}
          {picked.skipped > 0 && <span className="import-skipped"> · {contar(picked.skipped, ['ignorado (grande demais ou ilegível)', 'ignorados (grandes demais ou ilegíveis)'])}</span>}
        </p>
        {items.length > 0 && <ul className="import-grid" aria-label="Arquivos que serão importados">
          {items.slice(0, MOSTRAR).map(item => <li key={item.name} title={item.name}>
            <span className={`import-thumb kind-${item.kind}`}>{item.thumb ? <img src={item.thumb} alt="" /> : icone(item.kind)}</span>
            <span className="import-name">{item.name.slice(item.name.lastIndexOf('/') + 1)}</span>
            <small>{item.name.includes('/') ? item.name.slice(0, item.name.lastIndexOf('/')) + ' · ' : ''}{tamanho(item.size)}</small>
          </li>)}
          {items.length > MOSTRAR && <li className="import-more"><span className="import-thumb">+{items.length - MOSTRAR}</span><span className="import-name">e mais {contar(items.length - MOSTRAR, ['arquivo', 'arquivos'])}</span></li>}
        </ul>}
        <p className="import-hint">As cópias vão para <b>{place}</b>. Nada é sobrescrito: nomes repetidos ganham um número.</p>
      </>}

      {error && <p role="alert" className="lock-error">{error}</p>}

      <footer className="import-actions">
        {picked && <button type="button" className="ghost-button" disabled={!!busy} onClick={() => { if (images) void pick(false, true); else setPicked(null); }}>Escolher outros</button>}
        <span className="import-spacer" />
        <button type="button" className="ghost-button" disabled={busy === 'copy'} onClick={onClose}>Cancelar</button>
        {picked && <button type="button" className="primary-action" disabled={!!busy || !items.length} onClick={() => void confirm()} autoFocus>
          {busy === 'copy' ? 'Importando…' : `Importar ${contar(items.length, books ? NOMES.book : ['arquivo', 'arquivos'])}`}
        </button>}
      </footer>
    </div>
  </div>;
}
