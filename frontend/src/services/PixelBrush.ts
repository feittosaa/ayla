/** Pincel Pixel do editor de designs: pinta quadrados alinhados aos pixels da página, sem
 * suavização. O traço vira uma imagem (sem suavizar ao ampliar), que pode ser movida e apagada
 * como os outros elementos; a borracha de pixel tira pixels só dessas imagens. */
import { BaseBrush, FabricImage, type Canvas, type FabricObject, type Point } from 'fabric';
import { pixelLine, pixelStamp } from './Design';

/** Marca das imagens feitas pelo pincel Pixel (guardada no design). */
export const PIXEL_FLAG = 'pixel';
export const isPixelImage = (o: FabricObject | undefined): o is FabricImage =>
  o instanceof FabricImage && Boolean((o as FabricImage & { pixel?: boolean }).pixel);

export class PixelBrush extends BaseBrush {
  /** Lado do quadrado, em px da página. */
  size = 1;
  erase = false;
  page = { width: 0, height: 0 };
  onDone: (changed: boolean) => void = () => {};
  private cells = new Set<string>();
  private last: [number, number] | null = null;

  constructor(canvas: Canvas) { super(canvas); }

  private stamp(point: Point) {
    const at: [number, number] = [Math.floor(point.x), Math.floor(point.y)];
    const fresh: [number, number][] = [];
    for (const [x, y] of pixelLine(this.last, at)) {
      const [sx, sy] = pixelStamp(x, y, this.size);
      const key = `${sx},${sy}`;
      if (!this.cells.has(key)) { this.cells.add(key); fresh.push([sx, sy]); }
    }
    this.last = at;
    this.paint(fresh);
  }
  /** Prévia na camada de cima (a mesma transformação da vista). */
  private paint(cells: [number, number][]) {
    const ctx = this.canvas.contextTop;
    if (!ctx || !cells.length) return;
    this._saveAndTransform(ctx);
    ctx.fillStyle = this.erase ? 'rgba(255, 61, 119, 0.45)' : this.color;
    for (const [x, y] of cells) ctx.fillRect(x, y, this.size, this.size);
    ctx.restore();
  }
  onMouseDown(pointer: Point) { this.cells.clear(); this.last = null; this.canvas.clearContext(this.canvas.contextTop); this.stamp(pointer); }
  onMouseMove(pointer: Point) { this.stamp(pointer); }
  onMouseUp() {
    const cells = [...this.cells].map(k => k.split(',').map(Number) as [number, number]);
    this.cells.clear(); this.last = null;
    this.canvas.clearContext(this.canvas.contextTop);
    void (this.erase ? this.eraseCells(cells) : this.add(cells)).then(changed => this.onDone(changed), () => this.onDone(false));
    return false;
  }
  _render() {
    const cells = [...this.cells].map(k => k.split(',').map(Number) as [number, number]);
    this.canvas.clearContext(this.canvas.contextTop);
    this.paint(cells);
  }

  /** Células dentro da página. */
  private inside(cells: [number, number][]) {
    const { width, height } = this.page;
    return cells.filter(([x, y]) => x + this.size > 0 && y + this.size > 0 && x < width && y < height);
  }
  private async add(all: [number, number][]) {
    const cells = this.inside(all);
    if (!cells.length) return false;
    const n = this.size;
    const left = Math.max(0, Math.min(...cells.map(c => c[0]))); const top = Math.max(0, Math.min(...cells.map(c => c[1])));
    const right = Math.min(this.page.width, Math.max(...cells.map(c => c[0] + n))); const bottom = Math.min(this.page.height, Math.max(...cells.map(c => c[1] + n)));
    const el = document.createElement('canvas');
    el.width = right - left; el.height = bottom - top;
    const ctx = el.getContext('2d')!;
    ctx.fillStyle = this.color;
    for (const [x, y] of cells) ctx.fillRect(x - left, y - top, n, n);
    const image = await FabricImage.fromURL(el.toDataURL('image/png'));
    image.set({ left, top, originX: 'left', originY: 'top', imageSmoothing: false, objectCaching: false, [PIXEL_FLAG]: true } as Record<string, unknown>);
    this.canvas.add(image);
    this.canvas.requestRenderAll();
    return true;
  }
  /** Tira os pixels das imagens do pincel Pixel que estão sem giro nem escala (as outras ficam). */
  private async eraseCells(all: [number, number][]) {
    const cells = this.inside(all);
    if (!cells.length) return false;
    const n = this.size;
    let changed = false;
    for (const o of this.canvas.getObjects()) {
      if (!isPixelImage(o) || o.angle || o.scaleX !== 1 || o.scaleY !== 1 || o.flipX || o.flipY) continue;
      const { left, top } = o.getBoundingRect();
      const x0 = Math.round(left); const y0 = Math.round(top);
      const hit = cells.filter(([x, y]) => x + n > x0 && y + n > y0 && x < x0 + o.width && y < y0 + o.height);
      if (!hit.length) continue;
      const el = document.createElement('canvas');
      el.width = o.width; el.height = o.height;
      const ctx = el.getContext('2d')!;
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(o.getElement(), 0, 0);
      for (const [x, y] of hit) ctx.clearRect(x - x0, y - y0, n, n);
      const blank = !ctx.getImageData(0, 0, el.width, el.height).data.some((v, i) => i % 4 === 3 && v > 0);
      if (blank) this.canvas.remove(o);
      else { o.setElement(el); o.set({ dirty: true }); }
      changed = true;
    }
    this.canvas.requestRenderAll();
    return changed;
  }
}
