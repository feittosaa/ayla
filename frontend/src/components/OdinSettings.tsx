import { useState } from 'react';
import { errorText, native, type Preferences } from '../services/Desktop';

export default function OdinSettings({ fontes, saving, save }: {
  fontes: string[]; saving: boolean; save: (values: Partial<Preferences>) => Promise<void>;
}) {
  const [entrada, setEntrada] = useState('');
  const [erro, setErro] = useState('');
  const [aviso, setAviso] = useState('');

  /** Importa um JSON de fontes (soma às atuais) ou exporta as atuais para um arquivo. */
  async function importar() {
    setErro(''); setAviso('');
    try {
      const r = await native<{ cancelled?: boolean; novas: number; ignoradas: number; fontes: string[] }>('odin_fontes_importar');
      if (r.cancelled) return;
      await save({ odin_sources: r.fontes });
      setAviso(`${r.novas} ${r.novas === 1 ? 'fonte importada' : 'fontes importadas'}${r.ignoradas ? `; ${r.ignoradas} ignorada${r.ignoradas === 1 ? '' : 's'} (repetida ou inválida)` : ''}.`);
    } catch (e) { setErro(errorText(e)); }
  }
  async function exportar() {
    setErro(''); setAviso('');
    try {
      const r = await native<{ cancelled?: boolean; total: number }>('odin_fontes_exportar');
      if (!r.cancelled) setAviso(`${r.total} ${r.total === 1 ? 'fonte exportada' : 'fontes exportadas'}.`);
    } catch (e) { setErro(errorText(e)); }
  }

  async function adicionar(texto: string) {
    const dominio = texto.trim().toLowerCase().replace(/^https?:\/\//, '').replace(/\/$/, '');
    if (fontes.some(f => f.trim().toLowerCase() === dominio)) {
      setErro('Esta fonte já está cadastrada.');
      return;
    }
    if (dominio.length > 253 || !/^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9-]*[a-z][a-z0-9-]*$/.test(dominio)
      || /\.(localhost|local|internal)$/.test(dominio)) {
      setErro('Informe um domínio público, como exemplo.org.');
      return;
    }
    setErro('');
    await save({ odin_sources: [...fontes, dominio] });
    if (texto === entrada) setEntrada('');
  }

  return <section id="odin" className="settings-group">
    <h2>Odin</h2>
    <div className="group-card">
      <div className="group-row"><div className="row-text">
        <span className="row-title">Fontes de pesquisa</span>
        <span className="row-hint">O Odin consulta todos os domínios cadastrados em cada pesquisa de texto público.</span>
      </div></div>
      {fontes.map(dominio => <div className="group-row" key={dominio}>
        <span className="row-title">{dominio}</span>
        <button className="ghost-button" type="button" disabled={saving} aria-label={`Remover ${dominio}`}
          onClick={() => void save({ odin_sources: fontes.filter(f => f !== dominio) })}>Remover</button>
      </div>)}
      <form className="group-row" onSubmit={e => { e.preventDefault(); void adicionar(entrada); }}>
        <label className="row-text"><span className="row-title">Adicionar domínio</span>
          <input value={entrada} onChange={e => { setEntrada(e.target.value); setErro(''); }} placeholder="exemplo.org" maxLength={262} />
        </label>
        <button type="submit" disabled={saving || !entrada.trim()}>Adicionar</button>
      </form>
      <div className="group-row"><div className="row-actions">
        <button type="button" disabled={saving} onClick={() => void importar()}>Importar JSON</button>
        <button type="button" disabled={saving || !fontes.length} onClick={() => void exportar()}>Exportar JSON</button>
      </div></div>
      {erro && <p className="group-note" role="alert">{erro}</p>}
      {aviso && <p className="group-note" role="status">{aviso}</p>}
    </div>
  </section>;
}
