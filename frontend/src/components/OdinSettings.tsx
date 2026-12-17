import { useState } from 'react';
import type { Preferences } from '../services/Desktop';

export default function OdinSettings({ fontes, saving, save }: {
  fontes: string[]; saving: boolean; save: (values: Partial<Preferences>) => Promise<void>;
}) {
  const [entrada, setEntrada] = useState('');
  const [erro, setErro] = useState('');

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
      {erro && <p className="group-note" role="alert">{erro}</p>}
    </div>
  </section>;
}
