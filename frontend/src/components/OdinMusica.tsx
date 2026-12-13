import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { MicIcon, MusicIcon, PauseIcon, PlayIcon, StopIcon } from './Icons';
import { errorText, native } from '../services/Desktop';
import { recordWav, type Recording } from '../services/Audio';
import * as O from '../services/Odin';

const abrirWeb = (url: string, fail: (m: string) => void) => void native('open_web', { url, background: false }).catch(e => fail(errorText(e)));
const novoPedido = () => `odin-musica-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
const tempo = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;

type Andamento = { fase: string; transcricoes: O.Transcricao[]; shazam?: O.Reconhecida; consultas: string[] };

/** Busca de música: trecho da letra (como lembrar), descrição, gravação inteira pelo microfone ou um arquivo de áudio. */
export function BuscaMusica({ fail, onInicio, onPronta }: { fail: (m: string) => void; onInicio?: (titulo: string) => void; onPronta: (id?: string) => void }) {
  const [texto, setTexto] = useState('');
  const [gravando, setGravando] = useState<Recording>();
  const [segundos, setSegundos] = useState(0);
  const [andamento, setAndamento] = useState<Andamento>();
  const pedido = useRef<string>(undefined);
  useEffect(() => {
    if (!gravando) return;
    const inicio = Date.now();
    const t = setInterval(() => setSegundos((Date.now() - inicio) / 1000), 250);
    return () => clearInterval(t);
  }, [gravando]);

  async function buscar(arg: { texto?: string; audio?: string; arquivo?: string }) {
    if (pedido.current) return;
    const id = novoPedido(); pedido.current = id;
    onInicio?.(arg.texto?.trim() || 'Busca de música');
    setAndamento({ fase: 'Começando…', transcricoes: [], consultas: [] });
    const muda = (f: (a: Andamento) => Andamento) => setAndamento(a => a ? f(a) : a);
    try {
      const feita = await O.musica(id, arg, e => {
        if (e.type === 'fase') muda(a => ({ ...a, fase: e.texto }));
        else if (e.type === 'transcricao') muda(a => ({ ...a, transcricoes: [...a.transcricoes, e.transcricao] }));
        else if (e.type === 'shazam') muda(a => ({ ...a, shazam: e.musica }));
        else if (e.type === 'consultas') muda(a => ({ ...a, consultas: e.lista }));
      });
      setTexto(''); setAndamento(undefined);
      onPronta(feita.id);
    } catch (e) { fail(errorText(e)); setAndamento(undefined); onPronta(); }
    finally { pedido.current = undefined; }
  }

  async function microfone() {
    if (gravando) { gravando.stop(); return; }
    try {
      // Ouve até a pessoa parar (até 10 minutos): a gravação inteira vai para a busca.
      const r = await recordWav();
      setSegundos(0); setGravando(r);
      r.result.then(audio => { setGravando(undefined); void buscar({ audio, texto: texto.trim() || undefined }); })
        .catch(e => { setGravando(undefined); fail(errorText(e)); });
    } catch (e) { fail(`Não deu para usar o microfone: ${errorText(e)}`); }
  }

  if (andamento) return <div className="odin-panel">
    <div className="odin-asked"><b>{texto.trim() || 'Gravação'}</b><button className="ghost-button" onClick={() => pedido.current && void O.cancelar(pedido.current)}>Interromper</button></div>
    <p className="odin-phase" role="status"><span className="odin-spinner" aria-hidden="true" />{andamento.fase}</p>
    {andamento.shazam && <p className="odin-done">Shazam reconheceu: <b>{andamento.shazam.titulo}</b> – {andamento.shazam.artista}</p>}
    {andamento.transcricoes.length > 0 && <Transcricoes lista={andamento.transcricoes} aberto />}
  </div>;

  return <div className="odin-panel odin-ask">
    <p className="panel-muted">Escreva o trecho da letra do jeito que lembrar (pode estar errado, ouvido errado ou escrito como se fala), descreva a música, ou cante e deixe o Odin ouvir.</p>
    <textarea className="odin-question" value={texto} rows={3} autoFocus placeholder={'Ex.: "is dis de ril laif", "a música do queen que fala mama just killed a man", "eu sei q vou te amar pela minha vida toda"'}
      onChange={e => setTexto(e.target.value)} onKeyDown={e => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && texto.trim()) { e.preventDefault(); void buscar({ texto: texto.trim() }); } }} />
    <div className="odin-row">
      <button className={gravando ? 'primary-action odin-mic gravando' : 'ghost-button odin-mic'} aria-pressed={!!gravando} onClick={() => void microfone()}>
        {gravando ? <><StopIcon size={15} />Parar e buscar ({tempo(segundos)})</> : <><MicIcon size={15} />Ouvir</>}
      </button>
      <button className="ghost-button" disabled={!!gravando} onClick={() => void O.escolherAudio().then(p => p && void buscar({ arquivo: p, texto: texto.trim() || undefined })).catch(e => fail(errorText(e)))}><MusicIcon size={15} />Arquivo de áudio</button>
      <button className="primary-action" disabled={!texto.trim() || !!gravando} onClick={() => void buscar({ texto: texto.trim() })}>Buscar</button>
    </div>
    <small className="panel-muted">O microfone ouve tudo até você parar: tocando a música (o Shazam reconhece pela assinatura do som, o áudio não sai do computador) ou cantando do seu jeito (a Ayla transcreve aqui de vários jeitos e procura nas letras). Os trechos de letra vão aos sites de letras e ao YouTube.</small>
  </div>;
}

function Transcricoes({ lista, aberto }: { lista: O.Transcricao[]; aberto?: boolean }) {
  return <details className="odin-details" open={aberto || undefined}>
    <summary>{lista.length} {lista.length === 1 ? 'leitura' : 'leituras'} da gravação</summary>
    <ul className="odin-transcricoes">{lista.map((t, i) => <li key={i}><small>{t.leitura}</small><span>{t.texto}</span></li>)}</ul>
  </details>;
}

/** Uma busca de música do histórico. */
export function ResultadoMusica({ item, fail, onNova }: { item: O.Musica; fail: (m: string) => void; onNova: () => void }) {
  const quando = new Date(item.criada * 1000).toLocaleString('pt-BR', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' });
  return <div className="odin-panel">
    <header className="odin-item-head">
      <div className="odin-item-title">
        <h3>{item.pergunta || item.titulo}</h3>
        <small className="panel-muted">{[item.audio ? (item.arquivo ?? `gravação de ${tempo(item.duracao_s)}`) : '', quando].filter(Boolean).join(' · ')}</small>
      </div>
      <button className="primary-action odin-new" onClick={onNova}><MusicIcon size={15} />Nova busca</button>
    </header>
    {item.avisos.map((a, i) => <p key={i} className="odin-warning">{a}</p>)}
    <ol className="odin-musicas">{item.resultados.map((r, i) => <Cartao key={`${r.titulo}-${r.artista}-${i}`} r={r} primeira={i === 0} fail={fail} />)}</ol>
    {item.transcricoes.length > 0 && <Transcricoes lista={item.transcricoes} />}
    {item.consultas.length > 0 && <details className="odin-details"><summary>{item.consultas.length} buscas nas letras</summary>
      <ul className="odin-queries">{item.consultas.map(c => <li key={c}><code>{c}</code></li>)}</ul></details>}
  </div>;
}

function Cartao({ r, primeira, fail }: { r: O.Achada; primeira: boolean; fail: (m: string) => void }) {
  return <li className="odin-musica" data-primeira={primeira || undefined}>
    {r.capa ? <img src={r.capa} alt="" /> : <span className="odin-noimg"><MusicIcon size={22} /></span>}
    <div className="odin-musica-corpo">
      <header>
        <b>{r.titulo}</b><span>{r.artista}{r.ano ? ` · ${r.ano}` : ''}</span>
      </header>
      {r.lembrados.slice(0, 2).map((l, i) => <blockquote key={i} className="odin-lembrado">
        {l.linhas.map((x, j) => <span key={j}>{x}</span>)}
        {l.frase && <small>você: “{l.frase}”</small>}
      </blockquote>)}
      {r.versoes.length > 0 && <small className="panel-muted">Também gravada por {r.versoes.slice(0, 4).join(', ')}{r.versoes.length > 4 ? '…' : ''}</small>}
      <div className="odin-actions">
        {r.youtube && <button className="ghost-button" onClick={() => abrirWeb(`https://www.youtube.com/watch?v=${r.youtube!.id}`, fail)}>Ouvir no YouTube</button>}
        {r.genius && <button className="ghost-button" onClick={() => abrirWeb(r.genius!, fail)}>Letra</button>}
        {r.shazam && <button className="ghost-button" onClick={() => abrirWeb(r.shazam!, fail)}>Shazam</button>}
        {r.deezer?.link && <button className="ghost-button" onClick={() => abrirWeb(r.deezer!.link!, fail)}>Deezer</button>}
      </div>
    </div>
    <div className="odin-musica-lado">
      <small className="odin-encaixe" title="Quanto o que você lembrou encaixa na letra">{r.shazam ? 'Shazam' : `${r.pontos}%`}</small>
      {r.deezer?.previa && <Previa src={r.deezer.previa} titulo={r.titulo} />}
    </div>
  </li>;
}

/** Prévia de 30 s: o mesmo botão em todos os cartões, à direita; tocar uma pausa as outras. */
function Previa({ src, titulo }: { src: string; titulo: string }) {
  const audio = useRef<HTMLAudioElement>(null);
  const [tocando, setTocando] = useState(false);
  const [pos, setPos] = useState(0);
  const [dur, setDur] = useState(30);
  function alternar() {
    const a = audio.current; if (!a) return;
    if (a.paused) { document.querySelectorAll<HTMLAudioElement>('.odin-previa audio').forEach(o => { if (o !== a) o.pause(); }); void a.play(); }
    else a.pause();
  }
  const fracao = dur ? Math.min(1, pos / dur) : 0;
  return <div className="odin-previa">
    <audio ref={audio} src={src} preload="none" onPlay={() => setTocando(true)} onPause={() => setTocando(false)} onEnded={() => { setTocando(false); setPos(0); }}
      onTimeUpdate={e => setPos(e.currentTarget.currentTime)} onLoadedMetadata={e => Number.isFinite(e.currentTarget.duration) && setDur(e.currentTarget.duration)} />
    <button className="odin-play" style={{ '--odin-prog': `${fracao * 360}deg` } as CSSProperties} aria-label={tocando ? `Pausar a prévia de ${titulo}` : `Tocar a prévia de ${titulo}`} aria-pressed={tocando} onClick={alternar}>
      {tocando ? <PauseIcon size={16} /> : <PlayIcon size={16} />}
    </button>
    <small>{pos > 0 ? tempo(pos) : 'Prévia'}</small>
  </div>;
}
