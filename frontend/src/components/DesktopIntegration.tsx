import { useEffect, useState } from 'react';
import { errorText, native } from '../services/Desktop';
import type { Options } from '../services/DesktopView';

export function DesktopSettings({value, saving, save, run}: {
  value: Options; saving: boolean; save: (value: Options) => void; run: (action: string) => void;
}) {
  const [custom,setCustom] = useState(value);
  // Só sincroniza o editor quando o estilo salvo muda (ajuste durante a renderização, sem efeito).
  const style = [value.panel_color,value.panel_accent,value.panel_font,value.panel_radius].join('|');
  const [synced,setSynced] = useState(style);
  if (synced !== style) { setSynced(style); setCustom(value); }
  // Padrão do sistema para imagens e PDF (lido e gravado no mimeapps.list, não nas preferências).
  const [iris,setIris] = useState<boolean | null>(null);
  const [irisError,setIrisError] = useState('');
  useEffect(() => { void native<boolean>('iris_default').then(setIris, () => setIris(false)); }, []);
  const toggleIris = (on: boolean) => { setIrisError(''); void native<boolean>('iris_default_set', { on }).then(setIris, e => setIrisError(errorText(e))); };
  return <section id="desktop" className="settings-group"><h2>Integração com o sistema</h2><div className="group-card">
    {([['autostart','Iniciar com a sessão'],['background','Continuar em segundo plano ao fechar'],['system_theme','Usar a aparência do sistema na visão rápida']] as const).map(([key,label]) =>
      <label key={key} className="group-row" data-search={key === 'system_theme' && value.system_theme ? 'Cor de fundo cor de destaque fonte cantos' : undefined}><span className="row-text">{label}</span><input className="switch" role="switch" type="checkbox" checked={value[key]} disabled={saving} onChange={e => save({...value,[key]:e.target.checked})} /></label>)}
    <label className="group-row" data-search="padrão duplo clique explorador de arquivos abrir com imagens pdf iris">
      <span className="row-text">Abrir imagens e PDFs na Iris<small>Duplo clique no explorador de arquivos abre na Iris (PNG, JPEG, GIF, WebP, BMP, SVG, AVIF e PDF). Desligar devolve os aplicativos de antes. A Ayla continua em "Abrir com" para anexar na conversa.</small></span>
      <input className="switch" role="switch" type="checkbox" checked={Boolean(iris)} disabled={iris === null} onChange={e => toggleIris(e.target.checked)} />
    </label>
    {irisError && <p role="alert" className="app-error">{irisError}</p>}
    {!value.system_theme && <div className="group-row stacked panel-editor">
      <label>Cor de fundo<input type="color" value={custom.panel_color} onChange={e=>setCustom({...custom,panel_color:e.target.value})} /></label>
      <label>Cor de destaque<input type="color" value={custom.panel_accent} onChange={e=>setCustom({...custom,panel_accent:e.target.value})} /></label>
      <label>Fonte<input maxLength={100} value={custom.panel_font} onChange={e=>setCustom({...custom,panel_font:e.target.value})} /></label>
      <label>Cantos ({custom.panel_radius} px)<input type="range" min="0" max="48" value={custom.panel_radius} onChange={e=>setCustom({...custom,panel_radius:Number(e.target.value)})} /></label>
      <button disabled={saving} onClick={()=>save({...value,panel_color:custom.panel_color,panel_accent:custom.panel_accent,panel_font:custom.panel_font,panel_radius:custom.panel_radius})}>Salvar aparência</button>
    </div>}
    <div className="group-row row-actions">
      <button onClick={() => run('quick')}>Abrir visão rápida</button>
      <button onClick={() => run('quit')}>Encerrar Ayla</button>
      <button onClick={() => run('restart')}>Reiniciar Ayla</button>
    </div>
  </div></section>;
}
