import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { ActiveSelection, Canvas, Circle, FabricImage, FabricObject, Gradient, Line, PencilBrush, Point, Polygon, Rect, SprayBrush, StaticCanvas, Textbox, Triangle, cache, util } from 'fabric';
import { EraserBrush } from '@erase2d/fabric';
import { PixelBrush } from '../services/PixelBrush';
import { errorText, native } from '../services/Desktop';
import { mediaUrl, type MediaRef } from '../services/Media';
import { History, designData, designName, designPages, isPresentation, exportScale, fontName, fontValue, gradientCoords, pdfPage, previewScale, systemFonts, type Fill, type PackFont, type Template } from '../services/Design';
import { EXTRA, applyTemplate, fillFrom, fitImage, iconFrom, iconParts, withSoftwareCanvases } from '../services/DesignCanvas';
import { loadPackFonts } from '../services/DesignFonts';
import { marginOf, scaleSnap, snap, snapLines, type Guides } from '../services/DesignGuides';
import { CloseIcon, DownloadIcon, ImageIcon, PlusIcon, TrashIcon, CopyIcon } from './Icons';
import Confirm from './Confirm';
import { PDF_LAYER, abrir, camada, compor, comporPagina, documentoDe, folhasDe, imagemDe, previa, readDoc, refOf, type Aberto, type DadosDoc, type Documento, type PaginaDoc } from '../services/DesignDocument';

/** `documento`: PDF ou imagem da Athena/Iris aberto para editar por cima (o design reaberto traz isso em `data`). */
export type Opening = { id?: string; name: string; width: number; height: number; data?: string; template?: Template; documento?: Documento };
type Pack = { installed: boolean; bytes: number; progress: string | null; install: () => void };
type LibraryImage = { key: string; name: string; place: string; file?: string; root?: string | null; path?: string };
type Panel = 'texto' | 'formas' | 'imagens' | 'icones' | 'desenhar' | 'fundo';
type ImageSource = 'iris' | 'computador' | 'online';
type OnlineImage = { provider: string; id: string; thumb: string; author: string; license_name: string; page: string; width: number; height: number };
type Brush = 'caneta' | 'marcador' | 'marca-texto' | 'spray' | 'pixel' | 'borracha' | 'borracha-pixel';
const brushes: [Brush, string][] = [['caneta', 'Caneta'], ['marcador', 'Marcador'], ['marca-texto', 'Marca-texto'], ['spray', 'Spray'], ['pixel', 'Pixel'], ['borracha', 'Borracha'], ['borracha-pixel', 'Borracha de pixel']];
const pixelBrush = (b: Brush) => b === 'pixel' || b === 'borracha-pixel';
/** Larguras dos painéis laterais, arrastando a borda (guardadas entre aberturas). */
const SIDES_KEY = 'ayla-design-paineis';
const sideLimits = { min: 200, max: 520 };
const clampSidePanel = (n: number) => Math.round(Math.min(sideLimits.max, Math.max(sideLimits.min, n)));
function storedSides() {
  try { const v = JSON.parse(localStorage.getItem(SIDES_KEY) ?? ''); return { left: clampSidePanel(Number(v.left) || 264), right: clampSidePanel(Number(v.right) || 264) }; }
  catch { return { left: 264, right: 264 }; }
}

const swatches = ['#ffffff', '#f4efe6', '#111111', '#264653', '#2a9d8f', '#e9c46a', '#f4a261', '#e76f51', '#ff3d77', '#7c5cff', '#4cc9f0', '#80ed99'];
const RECENT_KEY = 'ayla-design-cores-recentes';
/** Zoom máximo (3200%). O canvas desenha só a parte visível da página, então o zoom não esbarra
 * no limite de tamanho de canvas do navegador nem gasta memória com o que está fora da tela. */
const MAX_ZOOM = 32;
/** Folga desenhada em volta da parte visível, para rolar um pouco sem redesenhar. */
const OVERSCAN = 320;
const RECENT_MAX = 12;
/** Pegar cor (color picker). */
const DropperIcon = () => <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m14 7 3 3M5 16l9-9 1.6-1.6a2.1 2.1 0 0 1 3 3L17 10l-9 9H5v-3Z" /></svg>;
const gradients: Fill[] = [
  { angle: 135, colors: ['#ff7a59', '#ff3d77'] }, { angle: 160, colors: ['#1b1446', '#5b2a86'] }, { angle: 120, colors: ['#0f2027', '#2c5364'] },
  { angle: 90, colors: ['#2a9d8f', '#264653'] }, { angle: 45, colors: ['#ffd60a', '#ffc300'] }, { angle: 135, colors: ['#a1c4fd', '#c2e9fb'] },
  { angle: 135, colors: ['#f6d365', '#fda085'] }, { angle: 90, colors: ['#43e97b', '#38f9d7'] },
];
const fillCss = (fill: Fill) => typeof fill === 'string' ? fill : `linear-gradient(${fill.angle + 90}deg, ${fill.colors[0]}, ${fill.colors[1]})`;
const isText = (o: FabricObject | undefined): o is Textbox => o instanceof Textbox;
/** Recorte em andamento: a imagem (escondida), a imagem inteira apagada e a parte que fica (pelo
 * quadro), o quadro que a pessoa ajusta e como os outros elementos estavam. */
type Crop = { image: FabricImage; dim: FabricImage; bright: FabricImage; frame: Rect; others: { o: FabricObject; evented: boolean; selectable: boolean }[] };
/** Chave estável de cada página na lista (as páginas não têm id). */
const pageKeys = new WeakMap<object, number>();
let nextPageKey = 1;
const keyOf = (page: object) => { let k = pageKeys.get(page); if (!k) { k = nextPageKey++; pageKeys.set(page, k); } return k; };
const isIcon = (o: FabricObject | undefined) => Boolean(o && (o as FabricObject & { icon?: boolean }).icon);
const parts = iconParts;
const solid = (value: unknown) => typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value) ? value : null;
const hex = (value: unknown, fallback = '#000000') => {
  if (typeof value !== 'string') return fallback;
  if (/^#[0-9a-f]{6}$/i.test(value)) return value;
  if (/^#[0-9a-f]{3}$/i.test(value)) return '#' + [...value.slice(1)].map(c => c + c).join('');
  const rgb = /^rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(value);
  return rgb ? '#' + rgb.slice(1, 4).map(n => Number(n).toString(16).padStart(2, '0')).join('') : fallback;
};

function Tool({ label, onClick, children, disabled, active }: { label: string; onClick: () => void; children: ReactNode; disabled?: boolean; active?: boolean }) {
  return <button type="button" className={active ? 'icon-button active' : 'icon-button'} data-tip={label} aria-label={label} aria-pressed={active} disabled={disabled} onClick={onClick}>{children}</button>;
}

/** Editor de designs da Iris, no estilo do Canva: página com texto, formas, imagens e ícones,
 * fundo em cor ou gradiente, camadas, alinhamento, desfazer e exportação em PNG, JPG ou PDF. */
export default function IrisDesignEditor({ opening, pack, onSaved, onExported, onClose }: {
  opening: Opening; pack: Pack; onSaved: () => void; onExported: (message: string) => void; onClose: () => void;
}) {
  // Documento (PDF ou imagem): cada página tem o próprio tamanho; o arquivo aparece como fundo.
  const [docStart] = useState<DadosDoc | null>(() => opening.documento ? { documento: opening.documento, paginas: [] } : readDoc(opening.data));
  const docMode = Boolean(docStart);
  const docRef = useRef<DadosDoc | null>(docStart);
  const opened = useRef<Aberto | null>(null);
  /** Páginas (no documento, as mesmas de `docRef.current.paginas`); o desfazer fica por página. */
  const pagesRef = useRef<PaginaDoc[]>([]);
  const histories = useRef(new Map<PaginaDoc, History>());
  const pageIndexRef = useRef(0);
  const [pageIndex, setPageIndex] = useState(0);
  const [pageCount, setPageCount] = useState(1);
  const [backdrop, setBackdrop] = useState<string | null>(null);
  const [size, setSize] = useState({ width: opening.width, height: opening.height });
  const { width, height } = size;
  const sizeRef = useRef(size);
  sizeRef.current = size;
  const host = useRef<HTMLDivElement>(null);
  const element = useRef<HTMLCanvasElement>(null);
  const canvasRef = useRef<Canvas | null>(null);
  const history = useRef<History | null>(null);
  const restoring = useRef(false);
  const commitQueued = useRef(false);
  const clipboard = useRef<FabricObject | null>(null);
  const [id, setId] = useState(opening.id);
  const idRef = useRef(opening.id);
  const [name, setName] = useState(opening.name);
  const nameRef = useRef(opening.name);
  nameRef.current = name;
  const [savedName, setSavedName] = useState(opening.name);
  const savedNameRef = useRef(opening.name);
  const [saved, setSaved] = useState<string | null>(null);
  const savedRef = useRef<string | null>(null);
  /** Documento: os dados como estavam na última gravação no arquivo. */
  const [written, setWritten] = useState<string | null>(null);
  const [autosaving, setAutosaving] = useState(false);
  /** Gravações (automáticas e no arquivo) uma depois da outra: a primeira cria o id. */
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const lastPreview = useRef<string | null>(null);
  const readyRef = useRef(false);
  const [exportAll, setExportAll] = useState(true);
  const [current, setCurrent] = useState<string | null>(null);
  const [ready, setReady] = useState(false);
  const [, setTick] = useState(0);
  const refresh = useCallback(() => setTick(n => n + 1), []);
  const [zoom, setZoom] = useState<number | 'fit'>('fit');
  const [box, setBox] = useState({ width: 0, height: 0 });
  const [panel, setPanel] = useState<Panel>('texto');
  const [fonts, setFonts] = useState<PackFont[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState('');
  const [error, setError] = useState('');
  const [exporting, setExporting] = useState(false);
  const [images, setImages] = useState<LibraryImage[] | null>(null);
  const [imageQuery, setImageQuery] = useState('');
  const [icons, setIcons] = useState<{ query: string; items: { name: string; svg: string }[]; more: boolean } | null>(null);
  const loadingIcons = useRef(false);
  const iconsEnd = useRef<HTMLButtonElement>(null);
  const [iconQuery, setIconQuery] = useState('');
  const [imageSource, setImageSource] = useState<ImageSource>(() => (localStorage.getItem('ayla-design-imagens') as ImageSource | null) ?? 'iris');
  const [onlineQuery, setOnlineQuery] = useState('');
  /** Resultado por banco: cada um aparece quando chega (`null` = ainda buscando). */
  const [online, setOnline] = useState<{ query: string; banks: { id: string; label: string; items: OnlineImage[] | null; error?: string }[] } | null>(null);
  const [broken, setBroken] = useState<Set<string>>(() => new Set());
  const searchRun = useRef(0);
  const [brush, setBrush] = useState<Brush>('caneta');
  const [brushColor, setBrushColor] = useState('#1d1d2b');
  // Cada pincel guarda a própria espessura, que é a largura real do traço (em px da página).
  const [brushSizes, setBrushSizes] = useState<Record<Brush, number>>(() => {
    const u = Math.min(opening.width, opening.height);
    const px = (k: number, min: number) => Math.max(min, Math.round(u * k));
    return { caneta: px(0.006, 2), marcador: px(0.016, 4), 'marca-texto': px(0.03, 8), spray: px(0.03, 8), pixel: 1, borracha: px(0.03, 8), 'borracha-pixel': 1 };
  });
  const brushSize = brushSizes[brush];
  const [drawing, setDrawing] = useState(true);
  const [margins, setMargins] = useState(() => localStorage.getItem('ayla-design-margens') !== 'nao');
  const [sides, setSides] = useState(storedSides);
  const guides = useRef<Guides>({ x: [], y: [] });
  const cropRef = useRef<Crop | null>(null);
  const [cropping, setCropping] = useState(false);
  const slotRefs = useRef<(HTMLDivElement | null)[]>([]);
  const pageBox = useRef<HTMLDivElement>(null);
  const thumbCache = useRef(new WeakMap<PaginaDoc, { key: string; url: string }>());
  const [, setThumbTick] = useState(0);
  const scrollTimer = useRef<number | undefined>(undefined);
  const spinner = useRef<HTMLButtonElement>(null);
  const [spinning, setSpinning] = useState<number | null>(null);
  const marginsRef = useRef(margins);
  marginsRef.current = margins;
  // Ajustar à tela arredonda para baixo e deixa folga: a página nunca passa da área (senão a
  // barra de rolagem aparece, a área encolhe, a página diminui e a barra some, sem parar).
  // Com várias páginas (de tamanhos diferentes no documento), o ajuste vale para a maior: o zoom não
  // muda ao rolar de uma para outra. O cabeçalho de cada página ("Página 2") também conta.
  const dims = pagesRef.current.length ? pagesRef.current : [{ largura: width, altura: height }];
  const maxW = Math.max(...dims.map(p => p.largura)); const maxH = Math.max(...dims.map(p => p.altura));
  const fit = box.width && box.height ? Math.floor(Math.min((box.width - 80) / maxW, (box.height - 100) / maxH) * 1000) / 1000 : 0;
  const scale = Math.max(0.05, zoom === 'fit' ? fit : zoom);
  const fitRef = useRef(fit);
  fitRef.current = fit;
  const scaleRef = useRef(scale);
  scaleRef.current = scale;
  // Zoom com âncora: o ponto da página sob o mouse (ou no meio da tela, pelos botões) fica no
  // mesmo lugar depois do zoom, para aproximar de qualquer canto da página.
  const zoomAnchor = useRef<{ x: number; y: number; clientX: number; clientY: number } | null>(null);
  const anchorZoom = useCallback((clientX?: number, clientY?: number) => {
    const area = host.current; const page = slotRefs.current[pageIndexRef.current] ?? pageBox.current;
    if (!area || !page) return;
    const view = area.getBoundingClientRect();
    const cx = clientX ?? view.left + area.clientWidth / 2; const cy = clientY ?? view.top + area.clientHeight / 2;
    const rect = page.getBoundingClientRect(); const k = scaleRef.current;
    zoomAnchor.current = { x: (cx - rect.left) / k, y: (cy - rect.top) / k, clientX: cx, clientY: cy };
  }, []);
  const zoomTo = useCallback((next: number | 'fit', clientX?: number, clientY?: number) => {
    if (next === 'fit') zoomAnchor.current = null; else anchorZoom(clientX, clientY);
    setZoom(next);
  }, [anchorZoom]);
  // Cores usadas por último (as 12 mais recentes, guardadas entre aberturas). O seletor de cor
  // dispara a cada movimento: só a cor em que a pessoa parou entra na lista.
  const [recentColors, setRecentColors] = useState<string[]>(() => {
    try { const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]') as unknown; return Array.isArray(v) ? v.filter((c): c is string => typeof c === 'string' && /^#[0-9a-f]{6}$/.test(c)).slice(0, RECENT_MAX) : []; }
    catch { return []; }
  });
  const rememberTimer = useRef<number | undefined>(undefined);
  const remember = useCallback((color: string) => {
    const c = color.toLowerCase();
    if (!/^#[0-9a-f]{6}$/.test(c)) return;
    window.clearTimeout(rememberTimer.current);
    rememberTimer.current = window.setTimeout(() => setRecentColors(old => {
      const next = [c, ...old.filter(x => x !== c)].slice(0, RECENT_MAX);
      localStorage.setItem(RECENT_KEY, JSON.stringify(next));
      return next;
    }), 500);
  }, []);
  useEffect(() => () => window.clearTimeout(rememberTimer.current), []);
  // Pegar cor: clicar na página pega a cor daquele ponto (elementos e o arquivo de fundo).
  const [dropper, setDropper] = useState<{ use: (color: string) => void } | null>(null);
  const [hovered, setHovered] = useState<{ color: string; x: number; y: number } | null>(null);
  const backdropImage = useRef<{ url: string; image: HTMLImageElement } | null>(null);
  useEffect(() => {
    if (!dropper || !backdrop || backdropImage.current?.url === backdrop) return;
    const image = new Image();
    image.onload = () => { backdropImage.current = { url: backdrop, image }; };
    image.src = backdrop;
  }, [dropper, backdrop]);
  useEffect(() => {
    if (!dropper) { setHovered(null); return; }
    const key = (event: KeyboardEvent) => { if (event.key === 'Escape') { event.preventDefault(); event.stopImmediatePropagation(); setDropper(null); } };
    window.addEventListener('keydown', key, true);
    return () => window.removeEventListener('keydown', key, true);
  }, [dropper]);
  const sampleAt = useCallback((clientX: number, clientY: number) => {
    const box = pageBox.current; const lower = canvasRef.current?.lowerCanvasEl;
    if (!box || !lower) return null;
    const rect = box.getBoundingClientRect();
    const x = (clientX - rect.left) / rect.width; const y = (clientY - rect.top) / rect.height;
    if (x < 0 || y < 0 || x >= 1 || y >= 1) return null;
    const own = lower.getBoundingClientRect();
    const top = lower.getContext('2d')?.getImageData(Math.floor((clientX - own.left) / own.width * lower.width), Math.floor((clientY - own.top) / own.height * lower.height), 1, 1).data;
    if (!top) return null;
    let base = [255, 255, 255];
    const back = backdropImage.current;
    if (docMode && back && back.url === backdrop) {
      const probe = document.createElement('canvas'); probe.width = 1; probe.height = 1;
      const ctx = probe.getContext('2d', { willReadFrequently: true });
      if (ctx) {
        ctx.drawImage(back.image, Math.floor(x * back.image.naturalWidth), Math.floor(y * back.image.naturalHeight), 1, 1, 0, 0, 1, 1);
        const d = ctx.getImageData(0, 0, 1, 1).data; base = [d[0], d[1], d[2]];
      }
    }
    const a = top[3] / 255;
    return `#${[0, 1, 2].map(i => Math.round(top[i] * a + base[i] * (1 - a)).toString(16).padStart(2, '0')).join('')}`;
  }, [docMode, backdrop]);
  /** Cores recentes e o "Pegar cor", embaixo de cada campo de cor. */
  const colorTools = (use: (color: string) => void, what: string) => <div className="design-color-tools">
    <button type="button" className={dropper ? 'ghost-button active' : 'ghost-button'} aria-pressed={Boolean(dropper)} title="Pegar cor: clique num ponto da página para usar a cor dele (Esc cancela)"
      onClick={() => setDropper(d => d ? null : { use })}><DropperIcon /> {dropper ? 'Clique na página…' : 'Pegar cor'}</button>
    {recentColors.length > 0 && <div className="design-swatches recent" aria-label="Cores usadas por último">{recentColors.map(c => <button key={c} style={{ background: c }} title={c} aria-label={`${what} ${c} (recente)`} onClick={() => { use(c); remember(c); }} />)}</div>}
  </div>;
  const brushColorPick = (c: string) => { setBrushColor(c); remember(c); };

  useLayoutEffect(() => {
    const anchor = zoomAnchor.current; const area = host.current; const page = slotRefs.current[pageIndexRef.current] ?? pageBox.current;
    zoomAnchor.current = null;
    if (!anchor || !area || !page) return;
    const rect = page.getBoundingClientRect();
    area.scrollLeft += rect.left + anchor.x * scale - anchor.clientX;
    area.scrollTop += rect.top + anchor.y * scale - anchor.clientY;
  }, [scale]);
  const dirty = ready && (current !== saved || name !== savedName);

  const snapshot = useCallback(() => JSON.stringify(canvasRef.current!.toObject(EXTRA)), []);
  /** O que vai para o design: as páginas, ou (documento) o arquivo e as páginas com os elementos. */
  const dataNow = useCallback(() => {
    const doc = docRef.current; const h = history.current; const pages = pagesRef.current;
    if (h && pages[pageIndexRef.current]) pages[pageIndexRef.current].objetos = h.value;
    if (doc) return JSON.stringify(doc);
    return designData(pages.map(p => p.objetos ?? h?.value ?? ''));
  }, []);
  const commit = useCallback(() => {
    if (restoring.current || commitQueued.current || cropRef.current) return;
    commitQueued.current = true;
    requestAnimationFrame(() => {
      commitQueued.current = false;
      const canvas = canvasRef.current; const h = history.current;
      if (!canvas || !h || restoring.current) return;
      if (h.push(snapshot())) setNote('');
      setCurrent(dataNow());
    });
  }, [snapshot, dataNow]);

  // Página: cria o canvas, carrega o projeto (ou o modelo) e liga os eventos.
  useEffect(() => {
    // Canvas sem aceleração por GPU: no WebKitGTK, o acelerado às vezes não é mostrado na tela
    // depois de desenhado (a página fica vazia). O contexto criado aqui é o que o Fabric reaproveita.
    // Vale também para o canvas de cima (seleção e traço dos pincéis durante o desenho), que o Fabric
    // cria por conta própria.
    const canvas = withSoftwareCanvases(() => {
      element.current!.getContext('2d');
      return new Canvas(element.current!, { width, height, preserveObjectStacking: true, backgroundColor: docMode ? '' : '#ffffff', stopContextMenu: true });
    });
    canvasRef.current = canvas;
    let alive = true;
    void (async () => {
      restoring.current = true;
      try {
        if (docRef.current) await openDocument(canvas);
        else {
          const pages = opening.data ? designPages(opening.data) : [null];
          pagesRef.current = pages.map(objetos => ({ largura: width, altura: height, objetos }));
          setPageCount(pages.length);
          if (pages[0]) await canvas.loadFromJSON(pages[0]);
          else if (opening.template) applyTemplate(canvas, opening.template);
        }
      } catch (e) { setError(`Não foi possível abrir ${docRef.current ? 'o arquivo' : 'o design'}: ${errorText(e)}`); }
      restoring.current = false;
      if (!alive) return;
      canvas.renderAll();
      // O WebKitGTK só mostra o canvas novo depois que a camada dele existe: desenha de novo logo
      // depois de abrir (sem isso, a página aparece vazia até a primeira mudança).
      for (const ms of [60, 250, 600]) setTimeout(() => { if (alive) canvas.renderAll(); }, ms);
      const first = snapshot();
      history.current = new History(first);
      const data = dataNow();
      // Design novo vindo de um modelo ou formato: ainda não é trabalho, só entra na lista na 1ª mudança.
      savedRef.current = data;
      setCurrent(data); setSaved(data); setWritten(data); setReady(true); readyRef.current = true;
    })();
    const changed = () => { commit(); refresh(); };
    canvas.on('object:modified', changed);
    canvas.on('object:added', changed);
    canvas.on('object:removed', changed);
    canvas.on('text:changed', changed);
    canvas.on('selection:created', refresh);
    canvas.on('selection:updated', refresh);
    canvas.on('selection:cleared', refresh);
    // Guias: encaixe ao arrastar perto da margem, do centro ou de outro elemento.
    canvas.on('object:moving', ({ target, e }) => {
      // Shift: move livre, sem encaixar nas guias.
      if ((e as MouseEvent).shiftKey) { guides.current = { x: [], y: [] }; return; }
      // O Fabric avisa antes de atualizar as coordenadas do elemento.
      target.setCoords();
      const moving = new Set(canvas.getActiveObjects());
      const others = canvas.getObjects().filter(o => !moving.has(o) && o !== target && o.visible).map(o => o.getBoundingRect());
      const { width, height } = sizeRef.current;
      const result = snap(target.getBoundingRect(), snapLines(width, height, others), 6 / canvas.getZoom());
      if (result.dx || result.dy) { target.set({ left: target.left + result.dx, top: target.top + result.dy }); target.setCoords(); }
      guides.current = result.guides;
    });
    // Redimensionar também encaixa: a borda puxada encosta na margem (sangria), nas bordas, no centro
    // ou nos outros elementos (só sem giro; Shift redimensiona livre).
    canvas.on('object:scaling', ({ target, e, transform }) => {
      const angle = ((target.angle % 360) + 360) % 360;
      if ((e as MouseEvent).shiftKey || !transform || (angle > 0.01 && angle < 359.99)) { guides.current = { x: [], y: [] }; return; }
      const corner = transform.corner ?? '';
      const edges = {
        right: corner.includes('r') && transform.originX === 'left', left: corner.includes('l') && transform.originX === 'right',
        bottom: corner.includes('b') && transform.originY === 'top', top: corner.includes('t') && transform.originY === 'bottom',
      };
      target.setCoords();
      const moving = new Set(canvas.getActiveObjects());
      const others = canvas.getObjects().filter(o => !moving.has(o) && o !== target && o.visible && !(cropRef.current && (o === cropRef.current.dim || o === cropRef.current.bright))).map(o => o.getBoundingRect());
      const { width, height } = sizeRef.current;
      const result = scaleSnap(target.getBoundingRect(), edges, snapLines(width, height, others), 6 / canvas.getZoom(), ['tl', 'tr', 'bl', 'br'].includes(corner));
      if (result.fx !== 1 || result.fy !== 1) {
        const anchor = target.translateToOriginPoint(target.getCenterPoint(), transform.originX, transform.originY);
        target.set({ scaleX: target.scaleX * result.fx, scaleY: target.scaleY * result.fy });
        target.setPositionByOrigin(anchor, transform.originX, transform.originY);
        target.setCoords();
      }
      guides.current = result.guides;
    });
    // Duplo clique numa imagem: recortar (como no Canva).
    canvas.on('mouse:dblclick', ({ target }) => { if (target instanceof FabricImage && !cropRef.current) startCropRef.current?.(target); });
    // Clicar fora do quadro durante o recorte aplica o recorte.
    canvas.on('selection:cleared', () => { if (cropRef.current) finishCropRef.current?.(true); });
    const clearGuides = () => { if (guides.current.x.length || guides.current.y.length) { guides.current = { x: [], y: [] }; canvas.requestRenderAll(); } };
    canvas.on('mouse:up', clearGuides);
    // Desenhadas só na tela (a exportação desenha em outro canvas, sem elas).
    canvas.on('after:render', () => placeSpinnerRef.current());
    canvas.on('after:render', ({ ctx }) => {
      if (ctx !== canvas.getContext()) return;
      const { x, y } = guides.current;
      if (!x.length && !y.length && !marginsRef.current) return;
      const z = canvas.getZoom(); const v = canvas.viewportTransform;
      const { width, height } = sizeRef.current;
      ctx.save();
      ctx.transform(v[0], v[1], v[2], v[3], v[4], v[5]);
      ctx.lineWidth = 1 / z;
      if (marginsRef.current) {
        const m = marginOf(width, height);
        ctx.setLineDash([6 / z, 4 / z]); ctx.strokeStyle = 'rgba(124, 92, 255, 0.55)';
        ctx.strokeRect(m, m, width - 2 * m, height - 2 * m);
        ctx.setLineDash([]);
      }
      ctx.strokeStyle = '#ff3d77';
      ctx.beginPath();
      for (const gx of x) { ctx.moveTo(gx, 0); ctx.lineTo(gx, height); }
      for (const gy of y) { ctx.moveTo(0, gy); ctx.lineTo(width, gy); }
      ctx.stroke();
      ctx.restore();
    });
    return () => { alive = false; leaving.current?.(); canvasRef.current = null; opened.current?.fechar(); void canvas.dispose(); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  /** Abre o arquivo: confere se mudou fora do editor (aí parte da versão nova), desenha as páginas
   * a partir da cópia intacta e carrega os elementos da 1ª página. */
  async function openDocument(canvas: Canvas) {
    const doc = docRef.current!;
    const atual = await native<string>('design_documento_atual', refOf(doc.documento));
    if (atual !== doc.documento.gravado) {
      const known = doc.paginas.some(p => p.objetos && JSON.parse(p.objetos).objects?.length);
      doc.documento = await documentoDe(doc.documento);
      doc.paginas = [];
      if (known) setNote('O arquivo mudou fora do editor: abri a versão atual (o que já estava gravado nele ficou fixo).');
    }
    const a = await abrir(doc.documento);
    opened.current = a;
    const tamanho = (i: number) => ({ largura: a.paginas[i].largura, altura: a.paginas[i].altura });
    // Com `origem`, as páginas guardadas valem (novas e tiradas); sem, a página i é a i do arquivo.
    const guardadas = doc.paginas.some(p => p.origem !== undefined)
      ? doc.paginas.filter(p => p.origem == null || p.origem < a.paginas.length).map(p => p.origem != null ? { ...p, ...tamanho(p.origem) } : p)
      : [];
    doc.paginas = guardadas.length && (doc.documento.tipo === 'pdf' || guardadas.some(p => p.origem === 0)) ? guardadas
      : a.paginas.map((_, i) => ({ ...tamanho(i), objetos: doc.paginas[i]?.objetos ?? null, origem: i }));
    pagesRef.current = doc.paginas;
    setPageCount(doc.paginas.length);
    const first = doc.paginas[0];
    setSize({ width: first.largura, height: first.altura });
    if (first.objetos) await canvas.loadFromJSON(first.objetos);
    canvas.backgroundColor = '';
    setBackdrop(first.origem != null ? await a.fundo(first.origem) : null);
  }
  const fundoDe = (page: PaginaDoc) => page.origem != null && opened.current ? opened.current.fundo(page.origem) : Promise.resolve(null);

  /** Registra já a última mudança (o registro normal espera o próximo quadro, que pode não vir
   * antes de trocar de página, salvar ou sair). */
  function flush() {
    if (cropRef.current) finishCrop(true);
    if (canvasRef.current && history.current && !restoring.current) history.current.push(snapshot());
  }

  /** Recortar: mostra a imagem inteira apagada, a parte que fica acesa e um quadro para ajustar. */
  function startCrop(image: FabricImage) {
    const canvas = canvasRef.current;
    if (!canvas || cropRef.current || canvas.isDrawingMode || !history.current) return;
    flush();
    const el = image.getElement();
    const full = image.getOriginalSize();
    const w = image.width; const h = image.height;
    const cx = image.cropX ?? 0; const cy = image.cropY ?? 0;
    // Centro da imagem inteira, nas coordenadas locais da imagem recortada (origem no centro).
    const center = util.transformPoint(new Point(-w / 2 - cx + full.width / 2, -h / 2 - cy + full.height / 2), image.calcTransformMatrix());
    const ghost = { angle: image.angle, scaleX: image.scaleX, scaleY: image.scaleY, flipX: image.flipX, flipY: image.flipY, originX: 'center' as const, originY: 'center' as const,
      left: center.x, top: center.y, cropX: 0, cropY: 0, width: full.width, height: full.height, selectable: false, evented: false, excludeFromExport: true, erasable: false };
    const middle = image.getCenterPoint();
    const box = { left: middle.x, top: middle.y, originX: 'center' as const, originY: 'center' as const, width: w * image.scaleX, height: h * image.scaleY, angle: image.angle };
    const clip = new Rect({ ...box, absolutePositioned: true });
    const dim = new FabricImage(el, { ...ghost, opacity: 0.35 });
    const bright = new FabricImage(el, { ...ghost, clipPath: clip });
    const frame = new Rect({ ...box, fill: 'transparent', stroke: '#7c5cff', strokeWidth: 2, strokeUniform: true, strokeDashArray: [8, 5], lockRotation: true, excludeFromExport: true, erasable: false } as Record<string, unknown>);
    frame.setControlsVisibility({ mtr: false });
    const sync = () => { clip.set({ left: frame.left, top: frame.top, scaleX: frame.scaleX, scaleY: frame.scaleY }); clip.setCoords(); bright.set({ dirty: true }); };
    frame.on('moving', sync); frame.on('scaling', sync); frame.on('modified', sync);
    const others = canvas.getObjects().map(o => ({ o, evented: o.evented, selectable: o.selectable }));
    restoring.current = true;
    others.forEach(({ o }) => o.set({ evented: false, selectable: false }));
    image.set({ visible: false });
    canvas.add(dim, bright, frame);
    restoring.current = false;
    cropRef.current = { image, dim, bright, frame, others };
    canvas.setActiveObject(frame);
    canvas.requestRenderAll();
    setCropping(true); refresh();
  }
  /** Aplica (`true`) ou desiste do recorte e volta à imagem selecionada. */
  function finishCrop(applyIt: boolean) {
    const canvas = canvasRef.current; const c = cropRef.current;
    if (!canvas || !c) return;
    cropRef.current = null;
    const { image, dim, frame, others } = c;
    restoring.current = true;
    if (applyIt) {
      const full = image.getOriginalSize();
      const fw = frame.width * frame.scaleX; const fh = frame.height * frame.scaleY;
      // Centro do quadro nas coordenadas da imagem inteira (pixels dela, origem no centro).
      const local = util.transformPoint(frame.getCenterPoint(), util.invertTransform(dim.calcTransformMatrix()));
      const cw = fw / Math.abs(image.scaleX); const ch = fh / Math.abs(image.scaleY);
      const x0 = Math.max(0, local.x + full.width / 2 - cw / 2); const y0 = Math.max(0, local.y + full.height / 2 - ch / 2);
      const x1 = Math.min(full.width, local.x + full.width / 2 + cw / 2); const y1 = Math.min(full.height, local.y + full.height / 2 + ch / 2);
      if (x1 - x0 >= 2 && y1 - y0 >= 2) {
        const middle = util.transformPoint(new Point((x0 + x1) / 2 - full.width / 2, (y0 + y1) / 2 - full.height / 2), dim.calcTransformMatrix());
        image.set({ cropX: x0, cropY: y0, width: x1 - x0, height: y1 - y0 });
        image.setPositionByOrigin(middle, 'center', 'center');
      }
    }
    canvas.remove(c.dim, c.bright, c.frame);
    others.forEach(({ o, evented, selectable }) => o.set({ evented, selectable }));
    image.set({ visible: true });
    image.setCoords();
    restoring.current = false;
    canvas.setActiveObject(image);
    canvas.requestRenderAll();
    setCropping(false);
    commit(); refresh();
  }
  const startCropRef = useRef(startCrop);
  startCropRef.current = startCrop;
  const finishCropRef = useRef(finishCrop);
  finishCropRef.current = finishCrop;
  /** Botão de girar embaixo da seleção (fica visível mesmo quando a alça do Fabric sai da página). */
  function placeSpinner() {
    const button = spinner.current; const c = canvasRef.current; const box = pageBox.current;
    if (!button) return;
    const o = c?.getActiveObject();
    if (!c || !box || !o || cropRef.current || c.isDrawingMode || (isText(o) && o.isEditing)) { button.style.display = 'none'; return; }
    const r = o.getBoundingRect(); const z = c.getZoom(); const page = sizeRef.current;
    // Embaixo da seleção, mas sem sair da página (elemento maior que a página: logo abaixo da borda).
    const x = Math.min(Math.max((r.left + r.width / 2) * z, 18), page.width * z - 18);
    const y = Math.min(Math.max((r.top + r.height) * z + 22, 18), page.height * z + 12);
    button.style.display = '';
    button.style.left = `${box.offsetLeft + x}px`;
    button.style.top = `${box.offsetTop + y}px`;
  }
  const placeSpinnerRef = useRef(placeSpinner);
  placeSpinnerRef.current = placeSpinner;
  /** Segurar e arrastar o botão gira em volta do centro, para onde o ponteiro aponta (encaixa a cada
   * 45° quando perto; Shift gira livre). */
  function spin(event: ReactPointerEvent<HTMLButtonElement>) {
    const c = canvasRef.current; const o = c?.getActiveObject();
    if (!c || !o) return;
    event.preventDefault(); event.stopPropagation();
    const handle = event.currentTarget;
    try { handle.setPointerCapture(event.pointerId); } catch { /* ponteiro já solto */ }
    const centerOf = () => { const r = (pageBox.current ?? c.upperCanvasEl).getBoundingClientRect(); const p = o.getCenterPoint(); const z = c.getZoom(); return { x: r.left + p.x * z, y: r.top + p.y * z }; };
    const center = centerOf();
    const pointer = (e: { clientX: number; clientY: number }) => Math.atan2(e.clientY - center.y, e.clientX - center.x) * 180 / Math.PI;
    const start = pointer(event); const from = o.angle;
    const move = (e: PointerEvent) => {
      let next = from + pointer(e) - start;
      next = ((next % 360) + 360) % 360;
      const near = Math.round(next / 45) * 45;
      if (!e.shiftKey && Math.abs(next - near) <= 4) next = near % 360;
      o.rotate(next); o.setCoords(); c.requestRenderAll();
      setSpinning(Math.round(next));
    };
    const up = () => {
      handle.removeEventListener('pointermove', move); handle.removeEventListener('pointerup', up); handle.removeEventListener('pointercancel', up);
      setSpinning(null); commit(); refresh();
    };
    handle.addEventListener('pointermove', move); handle.addEventListener('pointerup', up); handle.addEventListener('pointercancel', up);
  }
  /** Gira a seleção em volta do centro (`by` graus a mais, ou para `to`). */
  function rotate(change: { by?: number; to?: number }) {
    if (!canvas || !active) return;
    const next = change.to ?? (active.angle + (change.by ?? 0));
    active.rotate(((next % 360) + 360) % 360);
    active.setCoords();
    canvas.requestRenderAll(); commit(); refresh();
  }
  function mirror(axis: 'x' | 'y') {
    if (!canvas || !active) return;
    active.set(axis === 'x' ? { flipX: !active.flipX } : { flipY: !active.flipY });
    canvas.requestRenderAll(); commit(); refresh();
  }
  /** Guarda os elementos (e o desfazer) da página aberta. */
  function keepPage() {
    flush();
    const page = pagesRef.current[pageIndexRef.current];
    if (!page || !history.current) return;
    page.objetos = history.current.value;
    histories.current.set(page, history.current);
  }
  /** Carrega a página `next` no canvas (sem guardar a aberta). */
  async function loadPage(next: number) {
    const canvas = canvasRef.current; const page = pagesRef.current[next];
    if (!canvas || !page) return;
    restoring.current = true;
    canvas.discardActiveObject();
    canvas.clear();
    if (page.objetos) await canvas.loadFromJSON(page.objetos);
    else if (!docMode) canvas.backgroundColor = '#ffffff';
    if (docMode) canvas.backgroundColor = '';
    restoring.current = false;
    history.current = histories.current.get(page) ?? new History(snapshot());
    pageIndexRef.current = next;
    setPageIndex(next);
    setSize({ width: page.largura, height: page.altura });
    canvas.renderAll();
    setCurrent(dataNow()); refresh();
    if (docMode) setBackdrop(await fundoDe(page));
  }
  /** Troca de página: guarda os elementos (e o desfazer) desta e carrega os da outra. */
  async function goPage(next: number) {
    if (!canvasRef.current || !history.current || next === pageIndexRef.current || next < 0 || next >= pagesRef.current.length) return;
    keepPage();
    await loadPage(next);
  }
  /** Página nova em branco, do tamanho da aberta, logo depois dela. */
  async function addPage() {
    if (!canvasRef.current || !history.current || busy) return;
    keepPage();
    const at = pageIndexRef.current;
    const atual = pagesRef.current[at];
    pagesRef.current.splice(at + 1, 0, { largura: atual.largura, altura: atual.altura, objetos: null, ...(docMode ? { origem: null } : {}) });
    setPageCount(pagesRef.current.length);
    await loadPage(at + 1);
  }
  /** Na imagem, a página dela mesma não sai (é o próprio arquivo). */
  const removable = (page: PaginaDoc | undefined) => Boolean(page) && pagesRef.current.length > 1 && !(docRef.current?.documento.tipo === 'imagem' && page!.origem === 0);
  async function removePage(i: number) {
    const pages = pagesRef.current;
    if (!removable(pages[i]) || busy) return;
    const at = pageIndexRef.current;
    if (i === at) {
      histories.current.delete(pages[i]);
      pages.splice(i, 1);
      setPageCount(pages.length);
      await loadPage(Math.min(i, pages.length - 1));
      return;
    }
    keepPage();
    histories.current.delete(pages[i]);
    pages.splice(i, 1);
    setPageCount(pages.length);
    if (i < at) { pageIndexRef.current = at - 1; setPageIndex(at - 1); }
    setCurrent(dataNow()); refresh();
  }

  // Fontes do pacote: registradas e, depois, os textos são medidos de novo.
  useEffect(() => {
    let alive = true;
    void loadPackFonts().then(list => {
      if (!alive) return;
      setFonts(list);
      cache.clearFontCache();
      canvasRef.current?.getObjects().forEach(o => { if (isText(o)) { o.initDimensions(); o.setCoords(); } });
      canvasRef.current?.requestRenderAll();
    });
    return () => { alive = false; };
  }, [pack.installed]);

  // Janela do canvas: o elemento da página tem o tamanho todo (para rolar), mas o canvas do Fabric
  // cobre só a parte visível (mais a folga) e o deslocamento vai na transformação da vista. Com a
  // página inteira na tela, a janela é a página toda, como antes.
  const win = useRef<{ x: number; y: number; w: number; h: number; s: number } | null>(null);
  const placeWindow = useCallback((force = false) => {
    const canvas = canvasRef.current; const area = host.current; const slot = slotRefs.current[pageIndexRef.current] ?? pageBox.current;
    if (!canvas || !area || !slot) return;
    const s = scaleRef.current; const page = sizeRef.current;
    const W = Math.round(page.width * s); const H = Math.round(page.height * s);
    const a = area.getBoundingClientRect(); const b = slot.getBoundingClientRect();
    const view = { x0: Math.max(0, a.left - b.left), y0: Math.max(0, a.top - b.top), x1: Math.min(W, a.right - b.left), y1: Math.min(H, a.bottom - b.top) };
    const old = win.current;
    const inside = old && old.s === s && view.x0 >= old.x && view.y0 >= old.y && view.x1 <= old.x + old.w && view.y1 <= old.y + old.h;
    if (inside && !force) return;
    let x = Math.floor(Math.max(0, view.x0 - OVERSCAN)); let y = Math.floor(Math.max(0, view.y0 - OVERSCAN));
    let w = Math.ceil(Math.min(W, view.x1 + OVERSCAN)) - x; let h = Math.ceil(Math.min(H, view.y1 + OVERSCAN)) - y;
    if (w <= 0 || h <= 0) { x = 0; y = 0; w = Math.min(W, 1); h = Math.min(H, 1); }
    win.current = { x, y, w, h, s };
    if (canvas.width !== w || canvas.height !== h) canvas.setDimensions({ width: w, height: h });
    canvas.setViewportTransform([s, 0, 0, s, -x, -y]);
    const wrapper = canvas.wrapperEl;
    wrapper.style.position = 'absolute'; wrapper.style.left = `${x}px`; wrapper.style.top = `${y}px`;
    // Redimensionar apaga o bitmap do canvas: desenha já (o pedido por quadro pode não vir a tempo).
    canvas.renderAll();
  }, []);
  useLayoutEffect(() => { if (scale) placeWindow(true); }, [scale, width, height, pageIndex, placeWindow]);
  const windowFrame = useRef(0);
  useEffect(() => () => cancelAnimationFrame(windowFrame.current), []);
  /** Foto da página inteira (a janela do canvas pode mostrar só uma parte). */
  const wholePage = useCallback((options: { format: 'png' | 'jpeg'; multiplier: number; quality?: number }) => {
    const c = canvasRef.current!; const v = c.viewportTransform; const page = sizeRef.current; const z = c.getZoom();
    return c.toDataURL({ ...options, enableRetinaScaling: false, left: v[4], top: v[5], width: page.width * z, height: page.height * z });
  }, []);
  // Área da página e zoom (ajustar à tela ou fixo), com Ctrl + roda.
  useEffect(() => {
    const area = host.current;
    if (!area) return;
    const measure = (w: number, h: number) => setBox(old => Math.abs(old.width - w) < 2 && Math.abs(old.height - h) < 2 ? old : { width: w, height: h });
    measure(area.clientWidth, area.clientHeight);
    // Sempre a mesma medida (com o preenchimento, como o `clientWidth`): o `contentRect` não conta o
    // preenchimento, e alternar entre as duas mudava o zoom sem parar (a página piscava e pulava).
    const observer = new ResizeObserver(() => { measure(area.clientWidth, area.clientHeight); placeWindow(); });
    observer.observe(area);
    // Uma mudança de zoom por quadro: o touchpad manda dezenas de eventos, e cada um redesenhava
    // o canvas inteiro (travadas). O passo segue a intensidade do gesto.
    let factor = 1; let frame = 0; let at = { x: 0, y: 0 };
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey) return;
      event.preventDefault();
      const delta = event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY;
      factor *= Math.exp(-Math.max(-100, Math.min(100, delta)) * 0.0015);
      at = { x: event.clientX, y: event.clientY };
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        const k = factor; factor = 1;
        anchorZoom(at.x, at.y);
        setZoom(z => Math.min(MAX_ZOOM, Math.max(0.05, (z === 'fit' ? fitRef.current : z) * k)));
      });
    };
    area.addEventListener('wheel', wheel, { passive: false });
    return () => { observer.disconnect(); area.removeEventListener('wheel', wheel); cancelAnimationFrame(frame); };
  }, [anchorZoom, placeWindow]);

  useEffect(() => { localStorage.setItem(SIDES_KEY, JSON.stringify(sides)); }, [sides]);

  // Pincéis: com a aba Desenhar aberta, arrastar na página desenha (ou apaga, com a borracha).
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !ready) return;
    const on = panel === 'desenhar' && drawing;
    canvas.isDrawingMode = on;
    if (!on) return;
    canvas.discardActiveObject(); canvas.requestRenderAll();
    if (pixelBrush(brush)) {
      const tool = new PixelBrush(canvas);
      tool.size = Math.max(1, Math.round(brushSize)); tool.color = brushColor; tool.erase = brush === 'borracha-pixel';
      tool.page = { width: sizeRef.current.width, height: sizeRef.current.height };
      tool.onDone = changed => { if (changed) { commit(); refresh(); } };
      canvas.freeDrawingBrush = tool;
      return;
    }
    if (brush === 'borracha') {
      const eraser = new EraserBrush(canvas);
      eraser.width = brushSize;
      const off = eraser.on('end', async event => {
        event.preventDefault();
        await eraser.commit(event.detail);
        commit(); refresh();
      });
      canvas.freeDrawingBrush = eraser;
      return () => { off(); };
    }
    const tool = brush === 'spray' ? new SprayBrush(canvas) : new PencilBrush(canvas);
    tool.color = brush === 'marca-texto' ? `${brushColor}66` : brushColor;
    tool.width = brushSize;
    tool.strokeLineCap = brush === 'marca-texto' ? 'square' : 'round';
    if (tool instanceof SprayBrush) { tool.density = 24; tool.dotWidth = Math.max(1, brushSize / 10); }
    canvas.freeDrawingBrush = tool;
  }, [panel, drawing, brush, brushColor, brushSize, ready, commit, refresh]);

  const canvas = canvasRef.current;
  const active = canvas?.getActiveObject();
  const selected = canvas?.getActiveObjects() ?? [];

  function apply(props: Record<string, unknown>, target: FabricObject[] = selected) {
    for (const o of target) {
      if (isIcon(o) && ('stroke' in props || 'strokeWidth' in props)) {
        parts(o).forEach(child => child.set(props));
        o.set({ dirty: true });
      } else o.set(props);
      if (isText(o)) o.initDimensions();
      o.setCoords();
    }
    canvas?.requestRenderAll(); commit(); refresh();
  }

  function add(object: FabricObject, center = true) {
    if (!canvas) return;
    if (center) {
      const w = object.getScaledWidth(); const h = object.getScaledHeight();
      object.set({ left: (width - w) / 2, top: (height - h) / 2 });
    }
    object.setCoords();
    canvas.add(object);
    canvas.setActiveObject(object);
    canvas.requestRenderAll();
  }

  const unit = Math.min(width, height);
  function addText(kind: 'titulo' | 'subtitulo' | 'corpo') {
    const preset = { titulo: ['Adicione um título', 'Poppins', 0.09, true], subtitulo: ['Adicione um subtítulo', 'Poppins', 0.055, true], corpo: ['Adicione um pouco de texto', 'Inter', 0.035, false] }[kind];
    const [text, font, size, bold] = preset as [string, string, number, boolean];
    add(new Textbox(text, { width: width * 0.7, fontSize: Math.round(unit * size), fontFamily: fontValue(font), fontWeight: bold ? 'bold' : 'normal', fill: '#1d1d2b', textAlign: 'center' }));
  }
  function addShape(kind: 'retangulo' | 'arredondado' | 'circulo' | 'triangulo' | 'estrela' | 'linha') {
    const s = unit * 0.35; const fill = '#7c5cff';
    const star = Array.from({ length: 10 }, (_, i) => {
      const r = i % 2 ? s * 0.22 : s / 2; const a = (Math.PI / 5) * i - Math.PI / 2;
      return { x: s / 2 + r * Math.cos(a), y: s / 2 + r * Math.sin(a) };
    });
    const object = {
      retangulo: () => new Rect({ width: s * 1.4, height: s, fill }),
      arredondado: () => new Rect({ width: s * 1.4, height: s, fill, rx: s * 0.15, ry: s * 0.15 }),
      circulo: () => new Circle({ radius: s / 2, fill }),
      triangulo: () => new Triangle({ width: s, height: s, fill }),
      estrela: () => new Polygon(star, { fill }),
      linha: () => new Line([0, 0, s * 1.6, 0], { stroke: '#1d1d2b', strokeWidth: Math.max(2, Math.round(unit * 0.006)) }),
    }[kind]();
    add(object);
  }
  async function addImage(url: string, credit?: string) {
    try {
      const fitted = await fitImage(url);
      const image = await FabricImage.fromURL(fitted);
      if (credit) image.set({ credit } as Record<string, unknown>);
      const k = Math.min(1, (width * 0.6) / image.width, (height * 0.6) / image.height);
      image.scale(k);
      add(image);
    } catch (e) { setError(`Não foi possível usar a imagem: ${errorText(e)}`); }
  }
  async function addLibraryImage(item: LibraryImage) {
    setBusy('Trazendo a imagem…');
    try {
      const url = await native<string>('design_image', { file: item.file ?? null, root: item.file ? null : item.root ?? null, path: item.file ? null : item.path ?? null });
      await addImage(url);
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(null); }
  }
  async function searchOnline(query: string) {
    query = query.trim();
    if (!query) return;
    const run = ++searchRun.current;
    setError(''); setBroken(new Set());
    let sources: { id: string; label: string }[];
    try { sources = await native('design_image_sources'); }
    catch (e) { setError(errorText(e)); return; }
    if (run !== searchRun.current) return;
    setOnline({ query, banks: sources.map(b => ({ ...b, items: null })) });
    const done = (id: string, items: OnlineImage[], error?: string) => {
      if (run !== searchRun.current) return;
      setOnline(old => old && { ...old, banks: old.banks.map(b => b.id === id ? { ...b, items, error } : b) });
    };
    for (const bank of sources) {
      void native<OnlineImage[]>('design_image_search', { query, provider: bank.id }).then(items => done(bank.id, items), e => done(bank.id, [], errorText(e)));
    }
  }
  async function addOnlineImage(item: OnlineImage) {
    setBusy('Baixando a imagem…');
    try {
      const result = await native<{ url: string; credit: string }>('design_image_fetch', { item });
      await addImage(result.url, result.credit);
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(null); }
  }
  function chooseSource(source: ImageSource) { setImageSource(source); localStorage.setItem('ayla-design-imagens', source); }
  function resizeSide(side: 'left' | 'right', event: ReactPointerEvent<HTMLDivElement>) {
    event.preventDefault();
    const handle = event.currentTarget;
    try { handle.setPointerCapture(event.pointerId); } catch { /* ponteiro já solto */ }
    const startX = event.clientX; const start = sides[side];
    const move = (e: PointerEvent) => {
      const delta = side === 'left' ? e.clientX - startX : startX - e.clientX;
      setSides(old => ({ ...old, [side]: clampSidePanel(start + delta) }));
    };
    const up = () => { handle.removeEventListener('pointermove', move); handle.removeEventListener('pointerup', up); handle.removeEventListener('pointercancel', up); };
    handle.addEventListener('pointermove', move); handle.addEventListener('pointerup', up); handle.addEventListener('pointercancel', up);
  }
  function nudgeSide(side: 'left' | 'right', event: ReactKeyboardEvent) {
    const step = event.shiftKey ? 40 : 10;
    const delta = event.key === 'ArrowRight' ? step : event.key === 'ArrowLeft' ? -step : 0;
    if (!delta) return;
    event.preventDefault();
    setSides(old => ({ ...old, [side]: clampSidePanel(old[side] + (side === 'left' ? delta : -delta)) }));
  }

  function addComputerImage(file: File | undefined) {
    if (!file) return;
    if (file.size > 25 * 1024 * 1024) { setError('Imagem grande demais para o design (até 25 MB).'); return; }
    const reader = new FileReader();
    reader.onload = () => void addImage(String(reader.result));
    reader.onerror = () => setError('Não foi possível ler a imagem.');
    reader.readAsDataURL(file);
  }
  async function addIcon(svg: string) {
    try {
      const group = await iconFrom(svg, '#1d1d2b');
      group.scaleToWidth(unit * 0.25);
      add(group);
    } catch (e) { setError(`Não foi possível usar o ícone: ${errorText(e)}`); }
  }

  function setBackground(fill: Fill) {
    if (!canvas) return;
    canvas.backgroundColor = fillFrom(fill, width, height);
    canvas.requestRenderAll(); commit(); refresh();
  }

  async function restore(json: string | null) {
    if (!canvas || json === null) return;
    restoring.current = true;
    canvas.discardActiveObject();
    await canvas.loadFromJSON(json);
    if (docMode) canvas.backgroundColor = '';
    restoring.current = false;
    canvas.requestRenderAll();
    setCurrent(dataNow()); refresh();
  }
  const undo = () => { if (cropRef.current) { finishCrop(false); return; } void restore(history.current?.undo() ?? null); };
  const redo = () => { if (cropRef.current) finishCrop(false); void restore(history.current?.redo() ?? null); };

  function remove() {
    if (!canvas || !selected.length) return;
    selected.forEach(o => canvas.remove(o));
    canvas.discardActiveObject(); canvas.requestRenderAll();
  }
  async function copy() { if (active) clipboard.current = await active.clone(EXTRA); }
  async function paste() {
    if (!canvas || !clipboard.current) return;
    const clone = await clipboard.current.clone(EXTRA);
    canvas.discardActiveObject();
    clone.set({ left: clone.left + unit * 0.03, top: clone.top + unit * 0.03, evented: true });
    if (clone instanceof ActiveSelection) {
      clone.canvas = canvas;
      clone.forEachObject(o => canvas.add(o));
      clone.setCoords();
    } else canvas.add(clone);
    clipboard.current.set({ left: clipboard.current.left + unit * 0.03, top: clipboard.current.top + unit * 0.03 });
    canvas.setActiveObject(clone);
    canvas.requestRenderAll();
  }
  async function duplicate() { await copy(); await paste(); }

  function layer(move: 'front' | 'forward' | 'backward' | 'back') {
    if (!canvas || !active) return;
    for (const o of selected) {
      if (move === 'front') canvas.bringObjectToFront(o);
      else if (move === 'forward') canvas.bringObjectForward(o);
      else if (move === 'backward') canvas.sendObjectBackwards(o);
      else canvas.sendObjectToBack(o);
    }
    canvas.requestRenderAll(); commit(); refresh();
  }
  /** Alinha a seleção na página (pelo retângulo que ela ocupa, mesmo girada). */
  function align(where: 'left' | 'center' | 'right' | 'top' | 'middle' | 'bottom') {
    if (!canvas || !active) return;
    const box = active.getBoundingRect();
    const dx = where === 'left' ? -box.left : where === 'center' ? (width - box.width) / 2 - box.left : where === 'right' ? width - box.width - box.left : 0;
    const dy = where === 'top' ? -box.top : where === 'middle' ? (height - box.height) / 2 - box.top : where === 'bottom' ? height - box.height - box.top : 0;
    active.set({ left: active.left + dx, top: active.top + dy });
    active.setCoords();
    canvas.requestRenderAll(); commit(); refresh();
  }

  /** Uma página pronta como imagem (base64) e o tamanho em pixels. Designs: o JSON da página com
   * o fundo dela (JPG e PDF sem fundo saem em branco); documentos: o fundo do arquivo e a camada. */
  async function renderPage(page: PaginaDoc, format: 'png' | 'jpeg', multiplier: number): Promise<{ image: string; pixels: [number, number] }> {
    const pixels: [number, number] = [Math.max(1, Math.round(page.largura * multiplier)), Math.max(1, Math.round(page.altura * multiplier))];
    if (docMode) {
      const url = await fundoDe(page);
      return { image: await comporPagina(url ? await imagemDe(url) : null, page, multiplier, format === 'png' ? 'image/png' : 'image/jpeg', 0.92), pixels };
    }
    const element = document.createElement('canvas');
    const still = withSoftwareCanvases(() => new StaticCanvas(element, { width: page.largura, height: page.altura, renderOnAddRemove: false, enableRetinaScaling: false }));
    try {
      if (page.objetos) await still.loadFromJSON(page.objetos);
      if (format !== 'png' && !still.backgroundColor) still.backgroundColor = '#ffffff';
      still.renderAll();
      return { image: still.toDataURL({ format, quality: 0.92, multiplier, enableRetinaScaling: false }).split(',')[1], pixels };
    } finally { void still.dispose(); }
  }
  /** Prévia da lista de designs: a 1ª página. */
  async function previewNow() {
    const first = pagesRef.current[0];
    const preview = docMode ? await previa(await fundoDe(first), first) : (await renderPage(first, 'png', previewScale(first.largura, first.altura))).image;
    lastPreview.current = preview;
    return preview;
  }
  /** Guarda o design (os elementos de todas as páginas), sem tocar no arquivo do documento. */
  async function storeDesign(data: string) {
    const first = pagesRef.current[0];
    const preview = await previewNow().catch(() => lastPreview.current);
    if (!preview) throw new Error('Não foi possível montar a prévia');
    const nameNow = nameRef.current;
    const created = !idRef.current;
    const next = await native<string>('design_save', { id: idRef.current ?? null, name: designName(nameNow), width: first.largura, height: first.altura, data, preview });
    idRef.current = next; savedRef.current = data; savedNameRef.current = nameNow;
    setId(next); setSaved(data); setSavedName(nameNow);
    if (created) onSaved();
  }
  /** Salva sozinho (como o Canva): o design, nunca o arquivo do documento. */
  function persist(): Promise<boolean> {
    const run = queue.current.then(async () => {
      if (!readyRef.current || !canvasRef.current || cropRef.current) return true;
      flush();
      const data = dataNow();
      if (data === savedRef.current && nameRef.current === savedNameRef.current) return true;
      setAutosaving(true);
      try { await storeDesign(data); return true; }
      catch (e) { setError(`Não foi possível salvar o design: ${errorText(e)}`); return false; }
      finally { setAutosaving(false); }
    });
    queue.current = run.catch(() => false);
    return run;
  }
  /** Documento: grava as camadas no arquivo original (com backup) e guarda o design. */
  function saveDocument(): Promise<boolean> {
    const run = queue.current.then(async () => {
      const doc = docRef.current!; const a = opened.current;
      if (!a) return false;
      setBusy('Gravando no arquivo…'); setError('');
      let fileError = '';
      try {
        flush(); dataNow();
        const pages = pagesRef.current;
        let extra: Record<string, unknown>;
        let extraPages: PaginaDoc[] = [];
        if (doc.documento.tipo === 'pdf') {
          extra = { camadas: (await Promise.all(pages.map(async (p, i) => ({ pagina: i, png: await camada(p, PDF_LAYER) })))).filter(c => c.png), folhas: folhasDe(pages) };
        } else {
          const own = pages.find(p => p.origem === 0) ?? pages[0];
          const k = a.imagem!.largura / own.largura;
          extraPages = pages.filter(p => p !== own);
          extra = {
            imagem: await compor(a.imagem!, own),
            extras: await Promise.all(extraPages.map(async p => ({ imagem: await comporPagina(null, p, k, a.imagem!.tipo), arquivo: p.arquivo ?? null, hash: p.hash ?? null }))),
          };
        }
        const result = await native<{ atual: string; extras: { arquivo: string; hash: string; nome: string }[] }>('design_documento_gravar', { ...refOf(doc.documento), base: doc.documento.base, esperado: doc.documento.gravado, ...extra });
        doc.documento.gravado = result.atual;
        result.extras.forEach((e, i) => { if (extraPages[i]) { extraPages[i].arquivo = e.arquivo; extraPages[i].hash = e.hash; } });
        const outras = result.extras.map(e => e.nome);
        setNote(`Gravado em ${doc.documento.nome}${outras.length ? ` e em ${outras.join(', ')}` : ''}. O original ficou nos backups da Ayla.`);
      } catch (e) { fileError = errorText(e); }
      try {
        const data = dataNow();
        await storeDesign(data);
        if (!fileError) setWritten(data);
        setCurrent(data);
      } catch (e) { fileError ||= errorText(e); }
      finally { setBusy(null); }
      if (fileError) { setNote(''); setError(`Não foi gravado no arquivo: ${fileError}`); return false; }
      return true;
    });
    queue.current = run.catch(() => false);
    return run;
  }
  async function exportAs(format: 'png' | 'jpg' | 'pdf', target: 'iris' | 'computer') {
    if (!canvas) return;
    setExporting(false); setBusy('Exportando…'); setError(''); setNote('');
    try {
      canvas.discardActiveObject(); flush(); dataNow(); canvas.requestRenderAll(); refresh();
      const pages = pagesRef.current;
      const doc = docRef.current;
      let result: { cancelled?: boolean; name?: string; count?: number };
      if (doc?.documento.tipo === 'pdf' && format === 'pdf') {
        // PDF do PDF: carimbado a partir do original, com o texto selecionável.
        const camadas = (await Promise.all(pages.map(async (p, i) => ({ pagina: i, png: await camada(p, PDF_LAYER) })))).filter(c => c.png);
        result = await native('design_documento_exportar', { name: designName(name), base: doc.documento.base, camadas, folhas: folhasDe(pages), target });
      } else {
        const chosen = format === 'pdf' || exportAll ? pages : [pages[pageIndexRef.current]];
        const own = pages.find(p => p.origem === 0) ?? pages[0];
        const scaleOf = (p: PaginaDoc) => doc ? (opened.current?.imagem ? opened.current.imagem.largura / own.largura : 1) : exportScale(p.largura, p.altura, format);
        const list = [];
        for (const page of chosen) {
          const m = scaleOf(page);
          const shot = await renderPage(page, format === 'png' ? 'png' : 'jpeg', m);
          list.push({ ...shot, page: format === 'pdf' ? pdfPage(page.largura, page.altura) : null });
        }
        result = await native('design_export', { name: designName(name), format, pages: list, target });
      }
      if (!result.cancelled) {
        const many = (result.count ?? 1) > 1;
        const message = target === 'iris' ? (many ? `${result.count} imagens de ${designName(name)} estão na Iris (Arquivos).` : `${result.name} está na Iris (Arquivos).`)
          : (many ? `${result.count} imagens salvas na pasta escolhida.` : `Salvo como ${result.name}.`);
        setNote(message); onExported(message);
      }
    } catch (e) { setError(errorText(e)); }
    finally { setBusy(null); canvas.requestRenderAll(); }
  }
  async function close() {
    if (!(await persist())) return;
    onClose();
  }
  // Salvar sozinho: um instante depois de cada mudança (ou do nome), ao esconder a janela e ao sair.
  const persistRef = useRef(persist);
  persistRef.current = persist;
  useEffect(() => {
    if (!ready || !dirty) return;
    const timer = setTimeout(() => void persistRef.current(), 900);
    return () => clearTimeout(timer);
  }, [ready, dirty, current, name]);
  useEffect(() => {
    const hide = () => { if (document.visibilityState === 'hidden') void persistRef.current(); };
    const away = () => void persistRef.current();
    document.addEventListener('visibilitychange', hide);
    window.addEventListener('pagehide', away);
    window.addEventListener('beforeunload', away);
    return () => { document.removeEventListener('visibilitychange', hide); window.removeEventListener('pagehide', away); window.removeEventListener('beforeunload', away); };
  }, []);
  /** Saindo da página com o editor aberto (trocar de aba, fechar a Iris): guarda o que faltar, com
   * a última prévia (ou a da página aberta), antes de o canvas sumir. */
  const leaving = useRef<() => void>(undefined);
  leaving.current = () => {
    if (!readyRef.current || !canvasRef.current) return;
    flush();
    const data = dataNow();
    if (data === savedRef.current && nameRef.current === savedNameRef.current) return;
    let preview = lastPreview.current;
    if (!preview && !docMode) { try { preview = wholePage({ format: 'png', multiplier: previewScale(width, height) / scale }).split(',')[1]; } catch { preview = null; } }
    if (!preview) { try { preview = wholePage({ format: 'png', multiplier: 0.2 }).split(',')[1]; } catch { return; } }
    const first = pagesRef.current[0];
    const id = idRef.current;
    savedRef.current = data; savedNameRef.current = nameRef.current;
    void queue.current.then(() => native<string>('design_save', { id: idRef.current ?? id ?? null, name: designName(nameRef.current), width: first.largura, height: first.altura, data, preview })).then(() => onSaved(), () => undefined);
  };

  // Páginas em rolagem vertical (como no Canva): as outras aparecem como imagem; a aberta, editável.
  const presentation = ready && isPresentation(pagesRef.current);
  useEffect(() => {
    if (!ready) return;
    let alive = true;
    // Na apresentação, a miniatura da página aberta acompanha as mudanças (um instante depois).
    const timer = window.setTimeout(() => void (async () => {
      for (const [i, page] of [...pagesRef.current.entries()]) {
        if (!alive) return;
        if (i === pageIndexRef.current && !presentation) continue;
        const key = `${page.largura}x${page.altura}|${page.origem ?? ''}|${page.objetos ?? ''}`;
        if (thumbCache.current.get(page)?.key === key) continue;
        try {
          const kind = docMode ? 'jpeg' : 'png';
          const shot = await renderPage(page, kind, Math.min(1, 1400 / Math.max(page.largura, page.altura)));
          thumbCache.current.set(page, { key, url: `data:image/${kind};base64,${shot.image}` });
          if (alive) setThumbTick(t => t + 1);
        } catch { /* a página fica em branco até a próxima vez */ }
      }
    })(), presentation ? 400 : 0);
    return () => { alive = false; window.clearTimeout(timer); };
  }, [ready, pageIndex, pageCount, docMode, presentation, presentation ? current : null]); // eslint-disable-line react-hooks/exhaustive-deps
  /** Leva a página `i` para a tela (faixa de miniaturas). */
  async function showPage(i: number) {
    await goPage(i);
    const area = host.current; const slot = slotRefs.current[i];
    if (area && slot) area.scrollTo({ top: Math.max(0, ((slot.offsetParent as HTMLElement | null)?.offsetTop ?? 0) + slot.offsetTop - 48) });
  }
  // A página editável fica por cima do lugar dela na lista.
  useLayoutEffect(() => {
    const slot = slotRefs.current[pageIndex]; const box = pageBox.current;
    if (!slot || !box) return;
    box.style.top = `${slot.offsetTop}px`; box.style.left = `${slot.offsetLeft}px`;
    placeSpinner();
  });
  // Trocar de página pelos botões leva a página para a tela, se ela estiver fora.
  useEffect(() => {
    const area = host.current; const slot = slotRefs.current[pageIndex];
    if (!area || !slot) return;
    const top = (slot.offsetParent as HTMLElement | null)?.offsetTop ?? 0;
    const start = top + slot.offsetTop; const end = start + slot.offsetHeight;
    if (end < area.scrollTop + 40 || start > area.scrollTop + area.clientHeight - 40) area.scrollTo({ top: Math.max(0, start - 48) });
  }, [pageIndex, pageCount]);
  /** Ao parar de rolar, a página no meio da tela passa a ser a editável. */
  function onStageScroll() {
    cancelAnimationFrame(windowFrame.current);
    windowFrame.current = requestAnimationFrame(() => placeWindow());
    window.clearTimeout(scrollTimer.current);
    scrollTimer.current = window.setTimeout(() => {
      const area = host.current;
      if (!area || busy || cropRef.current || !history.current) return;
      const mid = area.scrollTop + area.clientHeight / 2;
      let best = pageIndexRef.current; let distance = Infinity;
      slotRefs.current.forEach((slot, i) => {
        if (!slot || i >= pagesRef.current.length) return;
        const top = ((slot.offsetParent as HTMLElement | null)?.offsetTop ?? 0) + slot.offsetTop;
        const d = mid < top ? top - mid : mid > top + slot.offsetHeight ? mid - top - slot.offsetHeight : 0;
        if (d < distance) { distance = d; best = i; }
      });
      if (best !== pageIndexRef.current) void goPage(best);
    }, 140);
  }

  // Atalhos (fora de campos de texto e da edição de um texto da página).
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      const field = event.target instanceof HTMLElement && event.target.closest('input, textarea, select, [contenteditable=true]');
      const editing = isText(canvasRef.current?.getActiveObject()) && (canvasRef.current?.getActiveObject() as Textbox).isEditing;
      const mod = event.ctrlKey || event.metaKey;
      if (cropRef.current && !field) {
        if (event.key === 'Enter') { event.preventDefault(); finishCrop(true); }
        else if (event.key === 'Escape') { event.preventDefault(); finishCrop(false); }
        else if (event.key === 'Delete' || event.key === 'Backspace') event.preventDefault();
        return;
      }
      if (mod && event.key.toLowerCase() === 's') { event.preventDefault(); void (docMode ? saveDocument() : persist()); return; }
      if (field || editing) return;
      if (event.key === 'Escape') { if (canvasRef.current?.getActiveObject()) { canvasRef.current.discardActiveObject(); canvasRef.current.requestRenderAll(); refresh(); } else void close(); }
      else if (event.key === 'Delete' || event.key === 'Backspace') { event.preventDefault(); remove(); }
      else if (mod && event.key.toLowerCase() === 'z') { event.preventDefault(); if (event.shiftKey) redo(); else undo(); }
      else if (mod && event.key.toLowerCase() === 'y') { event.preventDefault(); redo(); }
      else if (mod && event.key.toLowerCase() === 'c') void copy();
      else if (mod && event.key.toLowerCase() === 'v') void paste();
      else if (mod && event.key.toLowerCase() === 'd') { event.preventDefault(); void duplicate(); }
      else if (event.key.startsWith('Arrow') && canvasRef.current?.getActiveObject()) {
        event.preventDefault();
        const o = canvasRef.current.getActiveObject()!; const step = event.shiftKey ? 10 : 1;
        o.set({ left: o.left + (event.key === 'ArrowLeft' ? -step : event.key === 'ArrowRight' ? step : 0), top: o.top + (event.key === 'ArrowUp' ? -step : event.key === 'ArrowDown' ? step : 0) });
        o.setCoords(); canvasRef.current.requestRenderAll(); commit();
      }
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });

  // Imagens da Iris (só imagens paradas), carregadas ao abrir o painel.
  useEffect(() => {
    if (panel !== 'imagens' || images) return;
    void native<{ items: (LibraryImage & { kind: string })[] }>('iris_library').then(result => setImages(result.items.filter(i => i.kind === 'image' && !/\.gif$/i.test(i.name))), e => setError(errorText(e)));
  }, [panel, images]);
  const shownImages = useMemo(() => {
    const q = imageQuery.trim().toLowerCase();
    return (images ?? []).filter(i => !q || `${i.name} ${i.place}`.toLowerCase().includes(q)).slice(0, 60);
  }, [images, imageQuery]);
  // Ícones: todos, de 60 em 60, carregando mais ao rolar até o fim (ou só os da busca).
  const loadIcons = useCallback(async (query: string, offset: number) => {
    if (loadingIcons.current && offset) return;
    loadingIcons.current = true;
    try {
      const page = await native<{ items: { name: string; svg: string }[]; more: boolean }>('design_icons', { query, offset });
      setIcons(old => offset && old?.query === query ? { query, items: [...old.items, ...page.items], more: page.more } : { query, ...page });
    } catch (e) { setError(errorText(e)); }
    finally { loadingIcons.current = false; }
  }, []);
  useEffect(() => {
    if (panel !== 'icones' || !pack.installed) return;
    const timer = setTimeout(() => void loadIcons(iconQuery.trim(), 0), 200);
    return () => clearTimeout(timer);
  }, [panel, iconQuery, pack.installed, loadIcons]);
  const iconCount = icons?.items.length ?? 0;
  const iconsMore = Boolean(icons?.more);
  const iconsQuery = icons?.query ?? '';
  useEffect(() => {
    const end = iconsEnd.current;
    if (!end || !iconsMore) return;
    const observer = new IntersectionObserver(([entry]) => { if (entry.isIntersecting) void loadIcons(iconsQuery, iconCount); }, { root: end.closest('.design-panel'), rootMargin: '0px 0px 300px 0px' });
    observer.observe(end);
    return () => observer.disconnect();
  }, [iconsMore, iconCount, iconsQuery, loadIcons]);

  const fontOptions = [...fonts.map(f => f.family), ...systemFonts];
  const text = isText(active) ? active : null;
  const backgroundFill = canvas?.backgroundColor;
  const backgroundColor = solid(backgroundFill) ?? (backgroundFill instanceof Gradient ? hex(backgroundFill.colorStops[0]?.color, '#ffffff') : '#ffffff');
  const fillValue = active && !text && !(active instanceof Line) && !isIcon(active) && !(active instanceof FabricImage) && !(active instanceof ActiveSelection) ? active.fill : undefined;

  return <div className="design-editor" role="dialog" aria-modal="true" aria-label={`Design: ${name}`}>
    <header className="design-bar">
      <button className="icon-button" data-tip="Voltar aos designs (salva sozinho)" aria-label="Voltar aos designs" onClick={() => void close()}><CloseIcon size={18} /></button>
      <input className="design-name" value={name} maxLength={120} placeholder="Sem nome" aria-label="Nome do design" onChange={e => setName(e.target.value)} />
      <small className="design-size">{docMode ? `${docRef.current?.documento.nome ?? ''}` : `${width} × ${height} px`}</small>
      <span className="design-pages-nav">
        {pageCount > 1 && <>
          <Tool label="Página anterior" onClick={() => void goPage(pageIndex - 1)} disabled={pageIndex === 0 || Boolean(busy)}><span aria-hidden="true">‹</span></Tool>
          <span>Página {pageIndex + 1} de {pageCount}</span>
          <Tool label="Próxima página" onClick={() => void goPage(pageIndex + 1)} disabled={pageIndex >= pageCount - 1 || Boolean(busy)}><span aria-hidden="true">›</span></Tool>
        </>}
        <Tool label="Adicionar página depois desta" onClick={() => void addPage()} disabled={!ready || Boolean(busy)}><PlusIcon size={15} /></Tool>
        {removable(pagesRef.current[pageIndex]) && <Confirm className="icon-button" title="Apagar esta página" ariaLabel={`Apagar a página ${pageIndex + 1}`} disabled={!ready || Boolean(busy)}
          question={docMode && pagesRef.current[pageIndex]?.origem != null ? `Tirar a página ${pageIndex + 1} do arquivo? Ela sai quando você gravar no arquivo (o original fica nos backups).` : `Apagar a página ${pageIndex + 1} e o que tem nela?`}
          confirm="Apagar" onConfirm={() => void removePage(pageIndex)}><TrashIcon size={15} /></Confirm>}
      </span>
      <span className="design-bar-gap" />
      <Tool label="Desfazer (Ctrl+Z)" onClick={undo} disabled={!history.current?.canUndo}><span aria-hidden="true">↶</span></Tool>
      <Tool label="Refazer (Ctrl+Shift+Z)" onClick={redo} disabled={!history.current?.canRedo}><span aria-hidden="true">↷</span></Tool>
      <span className="design-zoom">
        <Tool label="Diminuir zoom" onClick={() => zoomTo(Math.max(0.05, scale / 1.25))}><span aria-hidden="true">−</span></Tool>
        <button className="ghost-button" title="Ajustar à tela" onClick={() => zoomTo('fit')}>{Math.round(scale * 100)}%</button>
        <Tool label="Aumentar zoom" onClick={() => zoomTo(Math.min(MAX_ZOOM, scale * 1.25))}><span aria-hidden="true">+</span></Tool>
      </span>
      {busy && <span className="design-status" role="status">{busy}</span>}
      {!busy && ready && <span className="design-status" role="status">{autosaving ? 'Salvando…' : note || (dirty ? 'Salvando…' : docMode && current !== written ? 'Salvo nos designs; falta gravar no arquivo' : id ? 'Salvo' : '')}</span>}
      {docMode && <button className={current !== written ? 'primary-action' : 'ghost-button'} disabled={!ready || Boolean(busy)} title="Grava no arquivo original (uma cópia dele fica nos backups da Ayla)" onClick={() => void saveDocument()}>Salvar no arquivo</button>}
      <span className="design-export">
        <button className={docMode ? 'ghost-button' : 'primary-action'} disabled={!ready || Boolean(busy)} aria-haspopup="menu" aria-expanded={exporting} onClick={() => setExporting(v => !v)}><DownloadIcon size={15} /> Exportar</button>
        {exporting && <div className="design-menu" role="menu">
          {pageCount > 1 && <div className="design-sources" role="radiogroup" aria-label="Páginas em PNG e JPG">
            <button role="radio" aria-checked={!exportAll} className={!exportAll ? 'active' : ''} onClick={() => setExportAll(false)}>Esta página</button>
            <button role="radio" aria-checked={exportAll} className={exportAll ? 'active' : ''} onClick={() => setExportAll(true)}>Todas ({pageCount})</button>
          </div>}
          {(['png', 'jpg', 'pdf'] as const).map(format => <div key={format} className="design-menu-row">
            <b>{format.toUpperCase()}</b>
            <button role="menuitem" className="ghost-button" onClick={() => void exportAs(format, 'iris')}>Para a Iris</button>
            <button role="menuitem" className="ghost-button" onClick={() => void exportAs(format, 'computer')}>No computador…</button>
          </div>)}
          <small>{pageCount > 1 ? `PNG e JPG: ${exportAll ? 'uma imagem por página (no computador, você escolhe a pasta)' : 'só a página aberta'}. PDF sai com todas as páginas.` : docMode ? 'PNG e JPG no tamanho do arquivo; PDF com tudo o que foi adicionado.' : `PNG e JPG com ${Math.round(width * exportScale(width, height, 'png'))} px de largura; PDF em alta resolução.`}</small>
        </div>}
      </span>
    </header>
    {error && <p role="alert" className="app-error design-error">{error} <button className="link-button" onClick={() => setError('')}>Fechar</button></p>}
    <div className="design-body">
      <nav className="design-tabs" aria-label="Elementos">
        {([['texto', 'Texto', 'T'], ['formas', 'Formas', '◆'], ['imagens', 'Imagens', null], ['icones', 'Ícones', '★'], ['desenhar', 'Desenhar', '✎'], ['fundo', 'Fundo', '▦']] as const).filter(([key]) => !docMode || key !== 'fundo').map(([key, label, glyph]) =>
          <button key={key} className={panel === key ? 'design-tab active' : 'design-tab'} aria-pressed={panel === key} onClick={() => setPanel(key)}>
            <span aria-hidden="true">{glyph ?? <ImageIcon size={18} />}</span>{label}
          </button>)}
      </nav>
      <aside className="design-panel" aria-label="Adicionar" style={{ width: sides.left }}>
        {panel === 'texto' && <div className="design-stack">
          <button className="design-add title" onClick={() => addText('titulo')}>Adicionar um título</button>
          <button className="design-add subtitle" onClick={() => addText('subtitulo')}>Adicionar um subtítulo</button>
          <button className="design-add body" onClick={() => addText('corpo')}>Adicionar um texto</button>
          <p className="design-hint">Clique duas vezes num texto da página para escrever.</p>
          {!pack.installed && <PackOffer pack={pack} what="12 fontes livres e mais de 2.000 ícones" />}
        </div>}
        {panel === 'formas' && <div className="design-shapes">
          {([['retangulo', 'Retângulo', <rect key="r" x="3" y="6" width="18" height="12" />], ['arredondado', 'Arredondado', <rect key="a" x="3" y="6" width="18" height="12" rx="4" />],
            ['circulo', 'Círculo', <circle key="c" cx="12" cy="12" r="8" />], ['triangulo', 'Triângulo', <path key="t" d="M12 4 21 20H3z" />],
            ['estrela', 'Estrela', <path key="e" d="m12 3 2.6 5.6 6.1.7-4.5 4.2 1.2 6L12 16.6 6.6 19.5l1.2-6-4.5-4.2 6.1-.7z" />], ['linha', 'Linha', <path key="l" d="M3 12h18" fill="none" strokeWidth="2.5" />]] as const)
            .map(([kind, label, shape]) => <button key={kind} className="design-shape" title={label} aria-label={label} onClick={() => addShape(kind)}>
              <svg viewBox="0 0 24 24" width="42" height="42" fill="currentColor" stroke="currentColor" aria-hidden="true">{shape}</svg><small>{label}</small>
            </button>)}
        </div>}
        {panel === 'imagens' && <div className="design-stack">
          <div className="design-sources" role="tablist" aria-label="De onde vem a imagem">
            {([['iris', 'Iris'], ['computador', 'Sistema'], ['online', 'Bancos']] as const).map(([key, label]) =>
              <button key={key} role="tab" aria-selected={imageSource === key} className={imageSource === key ? 'active' : ''} onClick={() => chooseSource(key)}>{label}</button>)}
          </div>
          {imageSource === 'iris' && <>
            <input className="organ-search" type="search" value={imageQuery} placeholder="Buscar nas imagens da Iris" aria-label="Buscar nas imagens da Iris" onChange={e => setImageQuery(e.target.value)} />
            {images === null ? <p className="design-hint" role="status">Reunindo as imagens…</p>
              : !shownImages.length ? <p className="design-hint">Nenhuma imagem encontrada.</p>
              : <div className="design-thumbs">{shownImages.map(item => <button key={item.key} title={`${item.name}\n${item.place}`} disabled={Boolean(busy)} onClick={() => void addLibraryImage(item)}>
                  <img src={mediaUrl((item.file ? { file: item.file } : { root: item.root ?? '', path: item.path ?? '' }) as MediaRef, true)} alt={item.name} loading="lazy" />
                </button>)}</div>}
          </>}
          {imageSource === 'computador' && <>
            <label className="design-drop">
              <ImageIcon size={26} />
              <b>Escolher uma imagem do computador</b>
              <small>PNG, JPG, WebP, SVG, AVIF ou BMP, até 25 MB. A imagem fica guardada dentro do design.</small>
              <input type="file" accept="image/png,image/jpeg,image/webp,image/svg+xml,image/avif,image/bmp" hidden onChange={e => { addComputerImage(e.target.files?.[0]); e.target.value = ''; }} />
            </label>
          </>}
          {imageSource === 'online' && <>
            <form className="design-online-search" onSubmit={e => { e.preventDefault(); void searchOnline(onlineQuery); }}>
              <input className="organ-search" type="search" value={onlineQuery} placeholder="Buscar fotos (em inglês acha mais)" aria-label="Buscar nos bancos de imagens" onChange={e => setOnlineQuery(e.target.value)} />
              <button className="ghost-button" type="submit" disabled={!onlineQuery.trim()}>Buscar</button>
            </form>
            {!online ? <p className="design-hint">Só o termo buscado é enviado, e só quando você busca. Openverse sempre; Unsplash, Pexels e Pixabay quando tiverem a chave em Configurações › Busca de imagens. Só aparecem imagens livres para usar e modificar.</p>
              : (() => {
                  const pending = online.banks.filter(b => b.items === null).map(b => b.label);
                  const failed = online.banks.filter(b => b.error).map(b => b.label);
                  const items = online.banks.flatMap(b => b.items ?? []).filter(item => !broken.has(`${item.provider}-${item.id}`));
                  return <>
                    <p className="design-hint" role="status">
                      {pending.length ? `Buscando em ${pending.join(', ')}… ` : !items.length ? 'Nenhuma imagem encontrada. ' : ''}
                      {failed.length ? `${failed.join(' e ')} não ${failed.length > 1 ? 'responderam' : 'respondeu'} agora.` : ''}
                    </p>
                    <div className="design-thumbs">{items.map(item => {
                      const key = `${item.provider}-${item.id}`;
                      return <button key={key} disabled={Boolean(busy)} title={`${item.author || 'Autor desconhecido'} · ${item.license_name}`} onClick={() => void addOnlineImage(item)}>
                        <img src={item.thumb} alt={item.author ? `Foto de ${item.author}` : ''} loading="lazy" referrerPolicy="no-referrer"
                          onError={() => setBroken(old => new Set(old).add(key))} />
                      </button>;
                    })}</div>
                  </>;
                })()}
          </>}
        </div>}
        {panel === 'icones' && <div className="design-stack">
          {!pack.installed ? <PackOffer pack={pack} what="mais de 2.000 ícones (Lucide) e 12 fontes livres" />
            : <>
                <input className="organ-search" type="search" value={iconQuery} placeholder="Buscar ícones (em inglês: heart, star…)" aria-label="Buscar ícones" onChange={e => setIconQuery(e.target.value)} />
                {icons === null ? <p className="design-hint" role="status">Carregando…</p> : !icons.items.length ? <p className="design-hint">Nenhum ícone com esse nome.</p>
                  : <>
                      <div className="design-icons">{icons.items.map(icon => <button key={icon.name} title={icon.name} aria-label={icon.name} onClick={() => void addIcon(icon.svg)}>
                        <img src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(icon.svg)}`} alt="" loading="lazy" />
                      </button>)}</div>
                      {icons.more && <button ref={iconsEnd} className="ghost-button" onClick={() => void loadIcons(icons.query, icons.items.length)}>Mais ícones</button>}
                    </>}
              </>}
        </div>}
        {panel === 'desenhar' && <div className="design-stack">
          <div className="design-brushes" role="radiogroup" aria-label="Pincel">
            {brushes.map(([key, label]) => <button key={key} role="radio" aria-checked={drawing && brush === key} className={drawing && brush === key ? 'active' : ''} onClick={() => { setBrush(key); setDrawing(true); }}>
              <BrushGlyph kind={key} /><small>{label}</small>
            </button>)}
          </div>
          <button className={drawing ? 'ghost-button' : 'ghost-button active'} aria-pressed={!drawing} onClick={() => setDrawing(d => !d)}>{drawing ? 'Parar de desenhar (selecionar)' : 'Voltar a desenhar'}</button>
          {brush !== 'borracha' && brush !== 'borracha-pixel' && <>
            <label className="design-field">Cor <input type="color" value={brushColor} onChange={e => brushColorPick(e.target.value)} /></label>
            <div className="design-swatches">{swatches.map(c => <button key={c} style={{ background: c }} aria-label={`Pincel ${c}`} onClick={() => brushColorPick(c)} />)}</div>
            {colorTools(brushColorPick, 'Pincel')}
          </>}
          <label className="design-field">{pixelBrush(brush) ? 'Tamanho' : 'Espessura'}: {brushSize} px <input type="range" min={1} max={pixelBrush(brush) ? 64 : Math.max(60, Math.round(unit * 0.12))} step={1} value={brushSize} onChange={e => { const v = Number(e.target.value); setBrushSizes(old => ({ ...old, [brush]: v })); }} /></label>
          <p className="design-hint">{brush === 'pixel' ? 'Pinta quadrados alinhados aos pixels da página, sem suavizar (bom com zoom alto). Cada traço vira um elemento.'
            : brush === 'borracha-pixel' ? 'Apaga pixels só dos traços do pincel Pixel (que não foram girados nem redimensionados). Ctrl+Z desfaz.'
            : brush === 'borracha' ? 'Arraste sobre traços, formas ou imagens para apagar partes deles. Ctrl+Z desfaz.' : 'Arraste na página para desenhar. Cada traço vira um elemento: dá para mover, mudar a transparência ou apagar.'}</p>
        </div>}
        {panel === 'fundo' && <div className="design-stack">
          <label className="design-field">Cor do fundo <input type="color" value={backgroundColor} onChange={e => { setBackground(e.target.value); remember(e.target.value); }} /></label>
          <div className="design-swatches">{swatches.map(c => <button key={c} style={{ background: c }} aria-label={`Fundo ${c}`} onClick={() => { setBackground(c); remember(c); }} />)}</div>
          {colorTools(c => setBackground(c), 'Fundo')}
          <p className="sidebar-label">Gradientes</p>
          <div className="design-swatches big">{gradients.map((g, i) => <button key={i} style={{ background: fillCss(g) }} aria-label={`Gradiente ${i + 1}`} onClick={() => setBackground(g)} />)}</div>
          <button className="ghost-button" onClick={() => { if (canvas) { canvas.backgroundColor = ''; canvas.requestRenderAll(); commit(); refresh(); } }}>Fundo transparente (PNG)</button>
        </div>}
      </aside>
      <div className="design-resizer" role="separator" aria-orientation="vertical" aria-label="Largura do painel da esquerda" aria-valuemin={sideLimits.min} aria-valuemax={sideLimits.max} aria-valuenow={sides.left} tabIndex={0}
        onPointerDown={e => resizeSide('left', e)} onKeyDown={e => nudgeSide('left', e)} onDoubleClick={() => setSides(old => ({ ...old, left: 264 }))} />
      <div className="design-center">
      <div className="design-stage" ref={host} onScroll={onStageScroll} onPointerDown={e => { if ((e.target === e.currentTarget || (e.target as HTMLElement).classList.contains('design-pages')) && canvas && !cropRef.current) { canvas.discardActiveObject(); canvas.requestRenderAll(); refresh(); } }}>
        <div className="design-pages">
          {pagesRef.current.map((page, i) => {
            const shown = i === pageIndex;
            const thumb = shown ? undefined : thumbCache.current.get(page)?.url;
            return <div key={keyOf(page)} className="design-slot">
              <div className="design-slot-head">Página {i + 1}{docMode && page.origem == null ? ' · nova' : ''}</div>
              <div ref={el => { slotRefs.current[i] = el; }} className={`design-slot-page${docMode ? ' doc' : ''}${shown ? ' active' : ''}`}
                style={{ width: Math.round(page.largura * scale), height: Math.round(page.altura * scale) }}
                role={shown ? undefined : 'button'} tabIndex={shown ? undefined : 0} aria-label={shown ? undefined : `Editar a página ${i + 1}`}
                onClick={shown || busy ? undefined : () => void goPage(i)} onKeyDown={shown ? undefined : e => { if (e.key === 'Enter') void goPage(i); }}>
                {thumb && <img src={thumb} alt="" draggable={false} />}
              </div>
            </div>;
          })}
          {ready && <button className="ghost-button design-add-page" disabled={Boolean(busy) || cropping} onClick={() => { const last = pagesRef.current.length - 1; void (async () => { if (pageIndexRef.current !== last) await goPage(last); await addPage(); })(); }}><PlusIcon size={15} /> Adicionar página</button>}
          <button ref={spinner} type="button" className="design-spinner" style={{ display: 'none' }} title="Segure e arraste para girar (Shift: sem encaixar)" aria-label="Girar: segure e arraste"
            onPointerDown={spin} onKeyDown={e => { if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); rotate({ by: (e.key === 'ArrowRight' ? 1 : -1) * (e.shiftKey ? 15 : 1) }); } }}>
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M20 11a8 8 0 1 1-2.3-5.7M20 4v5h-5" /></svg>
            {spinning !== null && <span className="design-spinner-angle">{spinning}°</span>}
          </button>
          <div ref={pageBox} className={docMode ? 'design-page doc' : 'design-page'} style={{ width: Math.round(width * scale), height: Math.round(height * scale), backgroundImage: backdrop ? `url(${backdrop})` : undefined, imageRendering: scale >= 4 ? 'pixelated' : undefined }}><canvas ref={element} />
            {dropper && <div className="design-dropper" role="button" aria-label="Pegar a cor deste ponto (Esc cancela)"
              onPointerMove={e => { const color = sampleAt(e.clientX, e.clientY); const r = e.currentTarget.getBoundingClientRect(); setHovered(color ? { color, x: e.clientX - r.left, y: e.clientY - r.top } : null); }}
              onPointerLeave={() => setHovered(null)}
              onPointerDown={e => { e.preventDefault(); e.stopPropagation(); const color = sampleAt(e.clientX, e.clientY); if (color) { dropper.use(color); remember(color); } setDropper(null); }}>
              {hovered && <span className="design-dropper-preview" style={{ left: hovered.x, top: hovered.y, background: hovered.color }}><small>{hovered.color}</small></span>}
            </div>}</div>
        </div>
      </div>
      {presentation && <nav className="design-strip" aria-label="Páginas da apresentação">
        {pagesRef.current.map((page, i) => {
          const thumb = thumbCache.current.get(page)?.url ?? (i === pageIndex && backdrop ? backdrop : undefined);
          return <button key={keyOf(page)} className={i === pageIndex ? 'design-strip-page active' : 'design-strip-page'} aria-current={i === pageIndex ? 'page' : undefined}
            aria-label={`Página ${i + 1}`} disabled={Boolean(busy) || cropping} onClick={() => void showPage(i)}>
            <span className={docMode ? 'design-strip-thumb doc' : 'design-strip-thumb'} style={{ width: Math.round(64 * page.largura / page.altura) }}>{thumb && <img src={thumb} alt="" draggable={false} />}</span>
            <small>{i + 1}</small>
          </button>;
        })}
        <button className="design-strip-page add" aria-label="Adicionar página no fim" disabled={Boolean(busy) || cropping} onClick={() => { const last = pagesRef.current.length - 1; void (async () => { if (pageIndexRef.current !== last) await goPage(last); await addPage(); })(); }}>
          <span className="design-strip-thumb" style={{ width: Math.round(64 * width / height) }}><PlusIcon size={20} /></span><small>Nova</small>
        </button>
      </nav>}
      </div>
      <div className="design-resizer" role="separator" aria-orientation="vertical" aria-label="Largura do painel da direita" aria-valuemin={sideLimits.min} aria-valuemax={sideLimits.max} aria-valuenow={sides.right} tabIndex={0}
        onPointerDown={e => resizeSide('right', e)} onKeyDown={e => nudgeSide('right', e)} onDoubleClick={() => setSides(old => ({ ...old, right: 264 }))} />
      <aside className="design-props" aria-label="Propriedades" style={{ width: sides.right }}>
        {cropping ? <div className="design-stack">
          <p className="sidebar-label">Recortar imagem</p>
          <p className="design-hint">Arraste o quadro e puxe as alças para escolher a parte que fica. A parte apagada sai. Enter ou clicar fora aplica; Esc desiste.</p>
          <div className="design-row">
            <button className="primary-action" onClick={() => finishCrop(true)}>Aplicar</button>
            <button className="ghost-button" onClick={() => finishCrop(false)}>Cancelar</button>
          </div>
        </div> : !active ? <div className="design-stack">
          {docMode && <>
            <p className="sidebar-label">{docRef.current?.documento.tipo === 'pdf' ? 'PDF' : 'Imagem'}</p>
            <p className="design-hint">O que você adicionar fica por cima do arquivo e é salvo sozinho aqui em Designs. "Salvar no arquivo" grava em {docRef.current?.documento.nome}{docRef.current?.documento.tipo === 'pdf' ? ' (o texto do PDF continua selecionável; páginas novas entram nele)' : ' (páginas a mais viram outras imagens na mesma pasta)'}; antes, a Ayla guarda uma cópia do original.</p>
          </>}
          {pageCount > 1 && <>
            <p className="sidebar-label">Páginas</p>
            <div className="design-page-list" role="list" aria-label="Páginas">{pagesRef.current.map((p, i) => {
              const edited = i === pageIndex ? Boolean(canvas?.getObjects().length) : Boolean(p.objetos && JSON.parse(p.objetos).objects?.length);
              const blank = docMode && p.origem == null;
              return <button key={i} role="listitem" className={i === pageIndex ? 'active' : ''} aria-current={i === pageIndex ? 'page' : undefined} disabled={Boolean(busy)}
                title={blank ? 'Página nova' : undefined} onClick={() => void goPage(i)}>{i + 1}{blank ? '+' : ''}{edited ? ' •' : ''}</button>;
            })}</div>
          </>}
          <p className="sidebar-label">Página</p>
          <p className="design-hint">{docMode ? '' : `${width} × ${height} px. `}Clique num elemento para editar; arraste para mover; use as alças para girar e redimensionar (encaixam nas guias e na margem; Shift solta). Duplo clique numa imagem recorta. Role para ver as outras páginas.</p>
          {!docMode && <label className="design-field">Fundo <input type="color" value={backgroundColor} onChange={e => { setBackground(e.target.value); remember(e.target.value); }} /></label>}
          <label className="design-check"><input type="checkbox" checked={margins} onChange={e => { setMargins(e.target.checked); localStorage.setItem('ayla-design-margens', e.target.checked ? 'sim' : 'nao'); canvas?.requestRenderAll(); }} /> Mostrar margens</label>
          <p className="design-hint">Ao arrastar, os elementos encaixam nas margens, no centro da página e nas bordas dos outros; a linha rosa mostra o alinhamento. As margens não aparecem na exportação.</p>
          <p className="design-hint">O design é salvo sozinho a cada mudança. Atalhos: Ctrl+Z desfaz, Ctrl+D duplica, Delete apaga, setas movem (Shift: 10 px){docMode ? ', Ctrl+S grava no arquivo' : ''}.</p>
        </div> : <div className="design-stack">
          {text && <>
            <p className="sidebar-label">Texto</p>
            <label className="design-field">Fonte <select value={fontName(text.fontFamily)} onChange={e => apply({ fontFamily: fontValue(e.target.value) })}>
              {!fontOptions.includes(fontName(text.fontFamily)) && <option value={fontName(text.fontFamily)}>{fontName(text.fontFamily)} (sem o pacote)</option>}
              {fontOptions.map(f => <option key={f} value={f} style={{ fontFamily: fontValue(f) }}>{f}</option>)}
            </select></label>
            <div className="design-row">
              <label className="design-field">Tamanho <input type="number" min={6} max={2000} value={Math.round(text.fontSize * (text.scaleY ?? 1))} onChange={e => apply({ fontSize: Math.max(6, Number(e.target.value) || 6) / (text.scaleY || 1) })} /></label>
              <label className="design-field">Cor <input type="color" value={hex(text.fill)} onChange={e => { apply({ fill: e.target.value }); remember(e.target.value); }} /></label>
            </div>
            {colorTools(c => apply({ fill: c }), 'Texto')}
            <div className="design-toggles" role="group" aria-label="Estilo">
              <Tool label="Negrito" active={text.fontWeight === 'bold'} onClick={() => apply({ fontWeight: text.fontWeight === 'bold' ? 'normal' : 'bold' })}><b>N</b></Tool>
              <Tool label="Itálico" active={text.fontStyle === 'italic'} onClick={() => apply({ fontStyle: text.fontStyle === 'italic' ? 'normal' : 'italic' })}><i>I</i></Tool>
              <Tool label="Sublinhado" active={Boolean(text.underline)} onClick={() => apply({ underline: !text.underline })}><u>S</u></Tool>
              {(['left', 'center', 'right', 'justify'] as const).map(a => <Tool key={a} label={{ left: 'Alinhar à esquerda', center: 'Centralizar', right: 'Alinhar à direita', justify: 'Justificar' }[a]} active={text.textAlign === a} onClick={() => apply({ textAlign: a })}>
                <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><path d={{ left: 'M4 6h16M4 10h10M4 14h16M4 18h10', center: 'M4 6h16M7 10h10M4 14h16M7 18h10', right: 'M4 6h16M10 10h10M4 14h16M10 18h10', justify: 'M4 6h16M4 10h16M4 14h16M4 18h16' }[a]} /></svg>
              </Tool>)}
            </div>
            <label className="design-field">Espaço entre letras <input type="range" min={-100} max={800} step={10} value={text.charSpacing} onChange={e => apply({ charSpacing: Number(e.target.value) })} /></label>
            <label className="design-field">Altura da linha <input type="range" min={0.7} max={2.5} step={0.05} value={text.lineHeight} onChange={e => apply({ lineHeight: Number(e.target.value) })} /></label>
          </>}
          {fillValue !== undefined && <>
            <p className="sidebar-label">Forma</p>
            <label className="design-field">Cor {fillValue instanceof Gradient && <small>(gradiente)</small>}<input type="color" value={fillValue instanceof Gradient ? hex(fillValue.colorStops[0]?.color) : hex(fillValue)} onChange={e => { apply({ fill: e.target.value }); remember(e.target.value); }} /></label>
            <div className="design-swatches">{swatches.map(c => <button key={c} style={{ background: c }} aria-label={`Cor ${c}`} onClick={() => { apply({ fill: c }); remember(c); }} />)}</div>
            {!text && colorTools(c => apply({ fill: c }), 'Cor')}
            <button className="ghost-button" onClick={() => {
              const [a, b] = fillValue instanceof Gradient ? [hex(fillValue.colorStops[0]?.color), hex(fillValue.colorStops[1]?.color)] : [hex(fillValue), '#ffffff'];
              apply({ fill: new Gradient({ type: 'linear', gradientUnits: 'pixels', coords: gradientCoords(90, active!.width, active!.height), colorStops: [{ offset: 0, color: a }, { offset: 1, color: b }] }) });
            }}>Usar gradiente</button>
            {fillValue instanceof Gradient && <label className="design-field">Cor final <input type="color" value={hex(fillValue.colorStops[1]?.color)} onChange={e => {
              const stops = fillValue.colorStops.map((s, i) => i === fillValue.colorStops.length - 1 ? { ...s, color: e.target.value } : s);
              apply({ fill: new Gradient({ type: 'linear', gradientUnits: 'pixels', coords: fillValue.coords, colorStops: stops }) });
            }} /></label>}
            {active instanceof Rect && <label className="design-field">Cantos arredondados <input type="range" min={0} max={Math.round(Math.min(active.width, active.height) / 2)} value={active.rx ?? 0} onChange={e => apply({ rx: Number(e.target.value), ry: Number(e.target.value) })} /></label>}
            <div className="design-row">
              <label className="design-field">Contorno <input type="color" value={hex(active.stroke, '#000000')} onChange={e => { apply({ stroke: e.target.value, strokeWidth: active.strokeWidth || Math.max(2, Math.round(unit * 0.004)) }); remember(e.target.value); }} /></label>
              <label className="design-field">Espessura <input type="number" min={0} max={200} value={active.stroke ? active.strokeWidth : 0} onChange={e => apply({ strokeWidth: Math.max(0, Number(e.target.value) || 0), stroke: active.stroke || '#1d1d2b' })} /></label>
            </div>
          </>}
          {(active instanceof Line || isIcon(active)) && <>
            <p className="sidebar-label">{isIcon(active) ? 'Ícone' : 'Linha'}</p>
            <div className="design-row">
              <label className="design-field">Cor <input type="color" value={hex(isIcon(active) ? parts(active)[0]?.stroke : active.stroke)} onChange={e => { apply({ stroke: e.target.value }); remember(e.target.value); }} /></label>
              <label className="design-field">Espessura <input type="number" min={0.5} max={200} step={0.5} value={(isIcon(active) ? parts(active)[0]?.strokeWidth : active.strokeWidth) ?? 1} onChange={e => apply({ strokeWidth: Math.max(0.5, Number(e.target.value) || 1) })} /></label>
            </div>
            {colorTools(c => apply({ stroke: c }), 'Cor')}
          </>}
          {typeof (active as FabricObject & { credit?: string }).credit === 'string' && <>
            <p className="sidebar-label">Crédito</p>
            <p className="design-hint design-credit">{(active as FabricObject & { credit?: string }).credit}</p>
            <button className="ghost-button" onClick={() => void navigator.clipboard?.writeText((active as FabricObject & { credit?: string }).credit ?? '')}><CopyIcon size={15} /> Copiar crédito</button>
          </>}
          {active instanceof FabricImage && <>
            <p className="sidebar-label">Imagem</p>
            <button className="ghost-button" onClick={() => startCrop(active)}>Recortar (ou duplo clique na imagem)</button>
          </>}
          <p className="sidebar-label">Girar</p>
          <div className="design-grid-buttons">
            <button className="ghost-button" onClick={() => rotate({ by: -90 })}>↺ 90°</button>
            <button className="ghost-button" onClick={() => rotate({ by: 90 })}>↻ 90°</button>
            <button className="ghost-button" onClick={() => mirror('x')}>Espelhar ↔</button>
            <button className="ghost-button" onClick={() => mirror('y')}>Espelhar ↕</button>
          </div>
          <div className="design-row design-angle">
            <label className="design-field">Ângulo <input type="range" min={0} max={359} step={1} value={Math.round(((active.angle % 360) + 360) % 360)} onChange={e => rotate({ to: Number(e.target.value) })} /></label>
            <label className="design-field">Graus <input type="number" min={-360} max={360} step={1} value={Math.round(((active.angle % 360) + 360) % 360)} aria-label="Ângulo em graus"
              onChange={e => { const v = Number(e.target.value); if (Number.isFinite(v) && e.target.value !== '') rotate({ to: v }); }} /></label>
          </div>
          <label className="design-field">Transparência <input type="range" min={0.05} max={1} step={0.05} value={active.opacity} onChange={e => apply({ opacity: Number(e.target.value) })} /></label>
          <p className="sidebar-label">Camada</p>
          <div className="design-grid-buttons">
            <button className="ghost-button" onClick={() => layer('front')}>Para a frente</button>
            <button className="ghost-button" onClick={() => layer('forward')}>Avançar</button>
            <button className="ghost-button" onClick={() => layer('backward')}>Recuar</button>
            <button className="ghost-button" onClick={() => layer('back')}>Para trás</button>
          </div>
          <p className="sidebar-label">Alinhar na página</p>
          <div className="design-grid-buttons three">
            {([['left', 'Esquerda'], ['center', 'Centro'], ['right', 'Direita'], ['top', 'Topo'], ['middle', 'Meio'], ['bottom', 'Base']] as const).map(([where, label]) => <button key={where} className="ghost-button" onClick={() => align(where)}>{label}</button>)}
          </div>
          <div className="design-row">
            <button className="ghost-button" onClick={() => void duplicate()}><CopyIcon size={15} /> Duplicar</button>
            <button className="ghost-button" onClick={remove}><TrashIcon size={15} /> Apagar</button>
          </div>
        </div>}
      </aside>
    </div>
  </div>;
}

function BrushGlyph({ kind }: { kind: Brush }) {
  if (kind === 'pixel' || kind === 'borracha-pixel') return <svg width="26" height="26" viewBox="0 0 24 24" aria-hidden="true" shapeRendering="crispEdges">
    {[[4, 16], [7, 13], [10, 13], [10, 10], [13, 7], [16, 7], [16, 4]].map(([x, y]) => <rect key={`${x}-${y}`} x={x} y={y} width="3" height="3" fill="currentColor" opacity={kind === 'borracha-pixel' ? 0.35 : 1} />)}
    {kind === 'borracha-pixel' && <path d="M5 19 19 5" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />}
  </svg>;
  const d = { caneta: 'M4 20c3-1 5-5 8-9s5-6 8-7', marcador: 'M4 18c4-2 6-8 10-10s5-2 6-2', 'marca-texto': 'M3 15h18', spray: '', borracha: 'M7 20h10M5 15l8-9 6 6-8 9H8z' }[kind];
  return <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"
    strokeWidth={{ caneta: 1.6, marcador: 3.2, 'marca-texto': 7, spray: 1, borracha: 1.8 }[kind]} opacity={kind === 'marca-texto' ? 0.5 : 1}>
    {kind === 'spray' ? [[6, 8], [9, 5], [12, 9], [15, 6], [18, 10], [8, 13], [12, 14], [16, 15], [10, 18], [14, 19]].map(([x, y]) => <circle key={`${x}-${y}`} cx={x} cy={y} r="1.1" fill="currentColor" />) : <path d={d} />}
  </svg>;
}

/** Convite para baixar o pacote de recursos (fontes e ícones), com progresso. */
export function PackOffer({ pack, what }: { pack: Pack; what: string }) {
  const mb = (pack.bytes / 1024 ** 2).toFixed(0);
  return <div className="design-pack">
    <p><b>Pacote de recursos (opcional)</b><br />{what}, de licença livre. Download de {mb} MB, feito uma vez.</p>
    {pack.progress ? <p role="status">{pack.progress}</p> : <button className="primary-action" onClick={pack.install}>Baixar pacote</button>}
  </div>;
}
