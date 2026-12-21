import { errorText, native } from '../services/Desktop';
import * as O from '../services/Odin';

export function ResultadosCatalogos({ resultados, fail }: {
  resultados: O.ResultadoCatalogo[]; fail: (mensagem: string) => void;
}) {
  const abrir = (url: string) => void native('open_web', { url, background: false }).catch(e => fail(errorText(e)));
  return resultados.map(resultado => <section className="odin-catalogo" key={resultado.dominio}>
    <h3>{resultado.dominio}</h3>
    <p className="panel-muted">{[resultado.direta, resultado.busca_dominio].filter(Boolean).join(' · ')} · {resultado.ms} ms</p>
    {!!resultado.itens.length && <ul className="odin-catalogo-itens">
      {resultado.itens.map(item => <li key={item.url}>
        <button className="link-button" onClick={() => abrir(item.url)}>{item.titulo || item.url}</button>
        <small className="panel-muted">{item.motores.join(', ')}</small>
      </li>)}
    </ul>}
    {!resultado.itens.length && <div className="odin-actions">
      {resultado.abrir_direta && <button className="ghost-button" onClick={() => abrir(resultado.abrir_direta!)}>Abrir busca no navegador</button>}
      <button className="ghost-button" onClick={() => abrir(resultado.abrir_dominio)}>Abrir busca por domínio no navegador</button>
    </div>}
  </section>);
}

