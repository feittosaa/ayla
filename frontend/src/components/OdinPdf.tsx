import { useRef, useState } from 'react';
import { errorText, native } from '../services/Desktop';
import * as O from '../services/Odin';

const abrirWeb = (url: string, fail: (m: string) => void) => void native('open_web', { url, background: false }).catch(e => fail(errorText(e)));
const novoPedido = () => `odin-pdf-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
const dominio = (url: string) => { try { return new URL(url).hostname.replace(/^www\./, ''); } catch { return url; } };

type Andamento = { fase: string; consultas: string[]; lidos: number; total: number };

/** Trecho em PDF: cola uma frase (de um livro, apostila, artigo) e o Odin acha os PDFs da web em que
 * ela aparece, com a página. */
export function BuscaPdf({ fail, onInicio, onPronta }: { fail: (m: string) => void; onInicio?: (titulo: string) => void; onPronta: (id?: string) => void }) {
  const [texto, setTexto] = useState('');
  const [andamento, setAndamento] = useState<Andamento>();
  const pedido = useRef<string>(undefined);

  async function buscar() {
    const trecho = texto.trim();
    if (!trecho || pedido.current) return;
    const id = novoPedido(); pedido.current = id;
    onInicio?.(trecho);
    setAndamento({ fase: 'Começando…', consultas: [], lidos: 0, total: 0 });
    const muda = (f: (a: Andamento) => Andamento) => setAndamento(a => a ? f(a) : a);
    try {
      const feita = await O.trechoPdf(id, trecho, e => {
        if (e.type === 'fase') muda(a => ({ ...a, fase: e.texto }));
        else if (e.type === 'consultas') muda(a => ({ ...a, consultas: e.lista }));
        else if (e.type === 'lido') muda(a => ({ ...a, lidos: e.n, total: e.total }));
      });
      setTexto(''); setAndamento(undefined);
      onPronta(feita.id);
    } catch (e) { fail(errorText(e)); setAndamento(undefined); onPronta(); }
    finally { pedido.current = undefined; }
  }
  async function parar() { if (pedido.current) await O.cancelar(pedido.current).catch(() => undefined); }

  return <div className="odin-panel">
    <textarea className="odin-question" value={texto} rows={4} autoFocus disabled={!!andamento}
      placeholder={'Cole um trecho de um livro, manual ou artigo. Ex.: "Sua mão causa 6d6 pontos de dano de trevas e você recupera PV"'}
      onChange={e => setTexto(e.target.value)} onKeyDown={e => { if (e.key === 'Enter' && e.ctrlKey) { e.preventDefault(); void buscar(); } }} />
    <div className="row-actions">
      {andamento ? <button type="button" onClick={() => void parar()}>Interromper</button>
        : <button type="button" className="primary-action" disabled={!texto.trim()} onClick={() => void buscar()}>Procurar em PDFs</button>}
    </div>
    <small className="panel-muted">O Odin procura o trecho em PDFs públicos da web, abre cada um e mostra em que página ele aparece. Ctrl+Enter também procura.</small>
    {andamento && <div className="odin-pdf-progress" role="status">
      <p>{andamento.fase}{andamento.total ? ` (${andamento.lidos}/${andamento.total})` : ''}</p>
      {andamento.consultas.length > 0 && <small className="panel-muted">{andamento.consultas.join(' · ')}</small>}
    </div>}
  </div>;
}

export function ResultadoPdf({ item, fail, onNova }: { item: O.TrechoPdf; fail: (m: string) => void; onNova: () => void }) {
  const pagina = (r: O.AchadoPdf) => r.impressa ? `p. ${r.impressa}` : `p. ${r.pagina} do PDF`;
  return <div className="odin-panel">
    <div className="odin-asked"><b>{item.pergunta}</b><button className="ghost-button" onClick={onNova}>Nova busca</button></div>
    {item.estado === 'interrompida' && <p className="panel-muted">Busca interrompida.</p>}
    {item.resultados.length === 0
      ? <p className="panel-muted">{item.lidos ? `O trecho não apareceu nos ${item.lidos} PDFs lidos.` : 'Nenhum PDF encontrado para este trecho. Os buscadores gratuitos costumam ignorar a busca por PDF; com a chave da Brave nas extensões, a busca fica bem melhor.'}</p>
      : <ol className="odin-pdf-list">{item.resultados.map(r => <li key={r.url}>
          <button type="button" className="link-button" onClick={() => abrirWeb(r.url, fail)}>{r.titulo || dominio(r.url)}</button>
          <small className="panel-muted"> · {dominio(r.url)} · {pagina(r)} · {r.exato ? 'trecho exato' : `parecido (${Math.round(r.cobertura * 100)}% das palavras)`}</small>
          <blockquote>{r.contexto}</blockquote>
        </li>)}</ol>}
    {item.falhas.length > 0 && <details className="odin-measures"><summary>{item.falhas.length} PDF{item.falhas.length === 1 ? '' : 's'} sem o trecho ou que não abri{item.falhas.length === 1 ? 'u' : 'ram'}</summary>
      <ul>{item.falhas.map(f => <li key={f.url}><small>{dominio(f.url)} — {f.motivo}</small></li>)}</ul></details>}
    <small className="panel-muted">{item.lidos} PDF{item.lidos === 1 ? '' : 's'} lido{item.lidos === 1 ? '' : 's'} em {(item.medidas.total_ms / 1000).toFixed(1)} s.</small>
  </div>;
}
