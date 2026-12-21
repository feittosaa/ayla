import { OPEN_DESIGN_EVENT } from './services/Design';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { emitTo, listen } from '@tauri-apps/api/event';
import SettingsSearch from './components/SettingsSearch';
import AppearanceSettings from './components/AppearanceSettings';
import BrandMark from './components/BrandMark';
import { AppearanceContext, DEFAULT_APPEARANCE, applyAppearance, palette, useMode, useSystemIcon, type Appearance } from './services/Appearance';
import { DesktopSettings } from './components/DesktopIntegration';
import { quickStyle, useDesktopView } from './services/DesktopView';
import type { ProjectSource } from './components/ProjectSources';
import Space, { type Incoming } from './components/Space';
import Models from './components/Models';
import Capabilities from './components/Capabilities';
import MemoryPanel from './components/MemoryPanel';
import McpSettings from './components/McpSettings';
import McpServidores from './components/McpServidores';
import CloudSettings from './components/CloudSettings';
import Reminders from './components/Reminders';
import Confirm from './components/Confirm';
import Athena from './components/Athena';
import Iris from './components/Iris';
import Hand from './components/Hand';
import Odin from './components/Odin';
import OdinSettings from './components/OdinSettings';
import { ODIN_REVERSA_EVENT } from './services/Odin';
import AthenaSettings from './components/AthenaSettings';
import BasesSettings from './components/BasesSettings';
import ImageSearchSettings from './components/ImageSearchSettings';
import { OrganIcon, OrganInstallDialog, OrganSettings, OrganSpace } from './components/Organ';
import { shareAppearance, useOrgan } from './services/Organ';
import { ChevronLeftIcon, ChevronRightIcon, ExpandIcon, SettingsIcon } from './components/Icons';
import { desktopSnapshot, supports, errorText, formatBytes, gib, native, savePreferences, type Preferences, type Profile, type Project, type Snapshot } from './services/Desktop';
import './App.css';

const profiles: { id: Profile | null; title: string; percent?: number; text: string }[] = [
  { id: null, title: 'Automático', text: 'A Ayla ajusta os recursos ao seu computador.' },
  { id: 'light', title: 'Leve', percent: 25, text: 'Até 25% da memória. Prioriza economia.' },
  { id: 'moderate', title: 'Moderado', percent: 50, text: 'Até 50% da memória. Equilibra recursos e capacidade.' },
  { id: 'maximum', title: 'Máximo', percent: 75, text: 'Até 75% da memória. Prioriza capacidade.' },
];
const sections = [
  { id: 'desktop', label: 'Integração com o sistema' }, { id: 'aparencia', label: 'Aparência' }, { id: 'uso', label: 'Uso e personalidade' }, { id: 'microfone', label: 'Microfone' }, { id: 'notificacoes', label: 'Notificações' }, { id: 'lembretes', label: 'Lembretes' }, { id: 'athena', label: 'Athena' }, { id: 'odin', label: 'Odin' }, { id: 'nuvem', label: 'Nuvem' },
  { id: 'memoria', label: 'Memória' }, { id: 'orgaos', label: 'Órgãos' }, { id: 'bases', label: 'Bases de dados' }, { id: 'imagens', label: 'Imagens e pesquisa' }, { id: 'backups', label: 'Backups' }, { id: 'avancado', label: 'Opções avançadas' }, { id: 'sessao', label: 'Encerrar ou reiniciar' },
];
type Page = 'models' | 'capabilities' | 'settings';
/** Espaço aberto: a conversa geral ("ayla"), um órgão ("moneta") ou as configurações. */
type SpaceId = 'ayla' | 'settings' | 'moneta' | 'athena' | 'iris' | 'hand' | 'odin';
/** "Abrir com" do gerenciador de arquivos, entregue pelo núcleo. */
type OpenRequest = { target: 'ayla' | 'athena' | 'iris'; paths: string[] };
let openCounter = 0;

/** Leva até uma seção de Configurações e a mantém no topo enquanto as seções de cima terminam de
 * carregar (elas crescem depois e empurrariam a seção para baixo). Para se a pessoa rolar. */
function revealSection(id: string, frames = 90) {
  const target = document.getElementById(id);
  const content = target?.closest('.settings-main');
  // A tela de Configurações pode ainda estar montando: espera a seção aparecer (até ~1,5 s).
  if (!target || !content) { if (frames > 0) requestAnimationFrame(() => revealSection(id, frames - 1)); return; }
  let stopped = false;
  const stop = () => { stopped = true; };
  const align = () => { if (!stopped) target.scrollIntoView({ block: 'start' }); };
  align();
  const observer = new ResizeObserver(align);
  observer.observe(content.querySelector('.settings-content') ?? content);
  content.addEventListener('wheel', stop, { once: true, passive: true });
  content.addEventListener('touchstart', stop, { once: true, passive: true });
  window.addEventListener('keydown', stop, { once: true });
  setTimeout(() => { observer.disconnect(); content.removeEventListener('wheel', stop); content.removeEventListener('touchstart', stop); window.removeEventListener('keydown', stop); }, 2000);
  target.classList.remove('section-reveal');
  void target.offsetWidth;
  target.classList.add('section-reveal');
}

export default function App() {
  const [space, setSpace] = useState<SpaceId>('ayla'); const [page, setPage] = useState<Page>('settings');
  // Projeto aberto dentro da Ayla; projetos já abertos continuam montados
  // (conversas e respostas em andamento não se perdem ao trocar).
  const [openProject, setOpenProject] = useState<string | null>(null);
  const [visited, setVisited] = useState<string[]>([]);
  const [creating, setCreating] = useState(false); const [projectName, setProjectName] = useState(''); const [projectAbout, setProjectAbout] = useState(''); const [projectError, setProjectError] = useState('');
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [draft, setDraft] = useState<Preferences | null>(null); const [error, setError] = useState(''); const [notice, setNotice] = useState(''); const [saving, setSaving] = useState(false);
  const [key, setKey] = useState(''); const [remember, setRemember] = useState(false);
  const [desktopError, setDesktopError] = useState('');
  const organ = useOrgan(); const [organVisited, setOrganVisited] = useState(false); const [athenaVisited, setAthenaVisited] = useState(false); const [irisVisited, setIrisVisited] = useState(false); const [handVisited, setHandVisited] = useState(false); const [odinVisited, setOdinVisited] = useState(false); const [odinReverso, setOdinReverso] = useState<{ caminho: string; id: number }>(); const [askOrgan, setAskOrgan] = useState(false);
  const organInstalled = Boolean(organ.status?.installed);
  useEffect(() => { if (!organInstalled) { setOrganVisited(false); setSpace(prev => prev === 'moneta' ? 'ayla' : prev); } }, [organInstalled]);
  const onQuick = useCallback(() => { setSpace('ayla'); setDesktopError(''); }, []);
  const { view, markShown } = useDesktopView(onQuick, setDesktopError);
  const panelReady = Boolean((snapshot && draft) || error);
  // Aparência: a salva nas preferências, ou a prévia enquanto a pessoa ajusta em Configurações.
  const [preview, setPreview] = useState<Appearance | null>(null);
  const savedLook = snapshot?.preferences.appearance ?? DEFAULT_APPEARANCE;
  const look = preview ?? savedLook;
  // A prévia sai quando o valor salvo alcança o que está na tela.
  useEffect(() => {
    if (preview && (Object.keys(preview) as (keyof Appearance)[]).every(k => preview[k] === savedLook[k])) setPreview(null);
  }, [preview, savedLook]);
  const mode = useMode(look);
  useLayoutEffect(() => {
    applyAppearance(look, mode);
    // A Moneta, aberta dentro da Ayla, acompanha fundo, superfícies, texto e o modo claro ou escuro.
    shareAppearance(palette(look, mode), mode === 'claro');
    // A Athena aberta como bloco de notas (janela própria) acompanha a mudança na hora, inclusive a prévia.
    void emitTo('athena', 'ayla-appearance', look).catch(() => {});
  }, [look, mode]);
  useSystemIcon(savedLook, useMode(savedLook), Boolean(snapshot));
  useLayoutEffect(() => {
    const generation = view.pending;
    if (panelReady && view.quick && generation != null) {
      void native('quick_ready', { generation }).then(() => markShown(generation)).catch(e => setDesktopError(errorText(e)));
    }
  }, [panelReady, view.quick, view.pending, markShown]);
  function desktopAction(action: string) {
    void native('desktop_action', {action}).catch(e => setDesktopError(errorText(e)));
  }
  const refresh = useCallback(async () => {
    try { const value = await desktopSnapshot(); setSnapshot(value); setDraft(prev => prev || value.preferences); }
    catch (e) { setError(errorText(e)); }
  }, []);
  useEffect(() => { void refresh(); }, [refresh]);
  // O preparo automático começa no núcleo ao abrir; acompanhar enquanto estiver ativo.
  const preparing = Boolean(snapshot?.setup?.active) || (snapshot !== null && snapshot.preferences.usage_mode !== 'cloud_only' && !snapshot.models.some(m => supports(m, 'text')));
  useEffect(() => {
    if (!preparing) return;
    let timer: ReturnType<typeof setInterval> | undefined;
    function sync() {
      clearInterval(timer);
      if (!document.hidden) { void refresh(); timer = setInterval(() => void refresh(), 1000); }
    }
    sync();
    document.addEventListener('visibilitychange', sync);
    return () => { clearInterval(timer); document.removeEventListener('visibilitychange', sync); };
  }, [preparing, refresh]);
  function openSpace(id: SpaceId) {
    setSpace(id); setNotice(''); setError('');
    if (id === 'moneta') setOrganVisited(true);
    if (id === 'athena') setAthenaVisited(true);
    if (id === 'iris') setIrisVisited(true);
    if (id === 'hand') setHandVisited(true);
    if (id === 'odin') setOdinVisited(true);
  }
  // Design criado na conversa: "Abrir no editor" leva à Iris › Designs.
  useEffect(() => {
    const open = () => { setSpace('iris'); setIrisVisited(true); setNotice(''); setError(''); };
    window.addEventListener(OPEN_DESIGN_EVENT, open);
    return () => window.removeEventListener(OPEN_DESIGN_EVENT, open);
  }, []);
  // "Busca reversa no Odin" (clique direito numa imagem da Iris).
  useEffect(() => {
    const open = (e: Event) => { setOdinReverso({ caminho: (e as CustomEvent<string>).detail, id: Date.now() }); setSpace('odin'); setOdinVisited(true); setNotice(''); setError(''); };
    window.addEventListener(ODIN_REVERSA_EVENT, open);
    return () => window.removeEventListener(ODIN_REVERSA_EVENT, open);
  }, []);
  // "Abrir com": Ayla anexa numa conversa nova; Iris mostra a mídia; Athena abre o texto.
  const [opened, setOpened] = useState<Partial<Record<OpenRequest['target'], Incoming>>>({});
  const [projectTarget, setProjectTarget] = useState<{ target: 'athena' | 'iris'; item: ProjectSource; id: number }>();
  function openProjectSource(item: ProjectSource) {
    const target = item.kind === 'folder' || item.kind === 'image' ? 'iris' : 'athena';
    openSpace(target);
    setProjectTarget({ target, item, id: ++openCounter });
  }
  const openFiles = useRef<(request: OpenRequest) => void>(() => {});
  openFiles.current = request => {
    const incoming = { id: ++openCounter, paths: request.paths };
    if (request.target === 'ayla') showProject(null); else openSpace(request.target);
    setOpened(prev => ({ ...prev, [request.target]: incoming }));
  };
  useEffect(() => {
    const take = () => void native<OpenRequest[]>('open_requests').then(list => list.forEach(r => openFiles.current(r))).catch(e => setDesktopError(errorText(e)));
    take();
    const stop = listen('open-files', take);
    return () => { void stop.then(unlisten => unlisten()); };
  }, []);
  // Cada entrada num projeto pelo menu abre uma conversa nova nele (pedido do usuário, 16/12/2026).
  const [projectEntry, setProjectEntry] = useState<{ id: string; n: number } | null>(null);
  function showProject(id: string | null) {
    setSpace('ayla'); setOpenProject(id);
    if (id) setProjectEntry(prev => ({ id, n: (prev?.n ?? 0) + 1 }));
    if (id) setVisited(prev => prev.includes(id) ? prev : [...prev, id]);
  }
  // Seção de Configurações em que a pessoa está (marcada na lateral). Ao clicar num tópico, ele fica
  // marcado até a pessoa rolar (a seção pode não chegar ao topo quando é das últimas).
  const [currentSection, setCurrentSection] = useState(sections[0].id);
  const pinnedSection = useRef(false);
  function go(next: Page, section?: string) {
    setSpace('settings'); setPage(next); setNotice(''); setError('');
    setCurrentSection(next === 'settings' ? section ?? sections[0].id : '');
    pinnedSection.current = Boolean(section);
    if (section) setTimeout(() => revealSection(section), 0);
    // Subpáginas (Modelos, Recursos) começam no topo, sem herdar a rolagem das Configurações.
    else setTimeout(() => document.querySelector('.settings-main')?.scrollTo({ top: 0 }), 0);
  }
  function update(values: Partial<Preferences>) { setDraft(prev => prev ? { ...prev, ...values } : prev); setNotice(''); }
  /** Salva na hora uma mudança simples (interruptores e perfil), sem mexer no que está em edição. */
  async function quickSave(values: Partial<Preferences>, message = '') {
    if (!snapshot || saving) return; setSaving(true); setError(''); setNotice('');
    try { await savePreferences({ ...snapshot.preferences, ...values, onboarding_complete: true }); setDraft(prev => prev ? { ...prev, ...values } : prev); await refresh(); if (message) setNotice(message); }
    catch (e) { setError(errorText(e)); } finally { setSaving(false); }
  }
  async function apply(message = 'Preferências salvas.') {
    if (!draft || saving) return; setSaving(true); setNotice(''); setError('');
    try { const value = { ...draft, onboarding_complete: true }; await savePreferences(value); setDraft(value); await refresh(); setNotice(message); }
    catch (e) { setError(errorText(e)); } finally { setSaving(false); }
  }
  async function saveKey() {
    setSaving(true); setError('');
    try { await native('cloud_key', { key, remember, endpoint: draft?.cloud_endpoint || '' }); setKey(''); setNotice(remember ? 'Chave guardada no cofre do sistema.' : 'Chave disponível somente nesta sessão.'); }
    catch (e) { setError(errorText(e)); } finally { setSaving(false); }
  }
  function closeNewProject() { setCreating(false); setProjectName(''); setProjectAbout(''); setProjectError(''); }
  async function createProject(event: FormEvent) {
    event.preventDefault(); setProjectError('');
    try { const project = await native<Project>('create_project', { name: projectName, description: projectAbout }); await refresh(); closeNewProject(); showProject(project.id); }
    catch (e) { setProjectError(errorText(e)); }
  }
  function toggleVoice(voice: boolean) {
    void quickSave({ voice }).then(() => { if (voice) void native('setup_start').catch(err => setError(errorText(err))).finally(() => void refresh()); });
  }

  if (!snapshot || !draft) return <div className="app-shell"><main className="loading">{error ? <p role="alert" className="app-error">{error}</p> : <p role="status">Preparando seu espaço…</p>}</main></div>;

  const prefs = snapshot.preferences;
  const providerSaved = Boolean(draft.cloud_endpoint) && draft.cloud_endpoint === prefs.cloud_endpoint;
  const automatic = prefs.profile === null && prefs.resource_percent === null;
  const current = automatic ? profiles[0] : profiles.find(p => p.id === prefs.profile && prefs.resource_percent === null);
  const profile = draft.profile || snapshot.recommended_profile || 'moderate';
  const transcriber = snapshot.models.some(m => supports(m, 'transcription'));

  return <AppearanceContext.Provider value={look}><div className={view.quick ? 'app-shell quick-view' : 'app-shell'} style={view.quick ? quickStyle(view.theme, prefs.desktop) : undefined}>
    {view.quick && <div className="quick-toolbar"><span>Visão rápida</span><button type="button" className="icon-button quick-expand" title="Abrir janela da Ayla" aria-label="Abrir janela da Ayla" onClick={() => desktopAction('open')}><ExpandIcon size={18} /></button></div>}
    {desktopError && <div className="desktop-error" role="alert">{desktopError} <button onClick={()=>setDesktopError('')}>Fechar</button></div>}
    <nav className="rail" aria-label="Espaços">
      <button className="rail-item" data-drop-project="" aria-label="Ayla" title="Ayla" aria-current={space === 'ayla' ? 'page' : undefined} onClick={() => openSpace('ayla')}><BrandMark name="ayla" size={24} /></button>
      {/* Athena: parte da própria Ayla (notas). */}
      <button className="rail-item" aria-label="Athena" title="Athena · notas" aria-current={space === 'athena' ? 'page' : undefined} onClick={() => openSpace('athena')}><BrandMark name="athena" size={26} /></button>
      {/* Iris: imagens, vídeos e PDFs de toda a Ayla (Athena, chat e imagens geradas). */}
      <button className="rail-item" aria-label="Iris" title="Iris · imagens, vídeos e PDFs" aria-current={space === 'iris' ? 'page' : undefined} onClick={() => openSpace('iris')}><BrandMark name="iris" size={24} /></button>
      {/* Hand: a mão da Ayla no computador (capturas, busca, organizar, programas, comandos). */}
      <button className="rail-item" aria-label="Hand" title="Hand · mexer no computador" aria-current={space === 'hand' ? 'page' : undefined} onClick={() => openSpace('hand')}><BrandMark name="hand" size={24} /></button>
      {/* Odin: pesquisa profunda na internet e busca reversa de imagens. */}
      <button className="rail-item" aria-label="Odin" title="Odin · pesquisa profunda e busca reversa" aria-current={space === 'odin' ? 'page' : undefined} onClick={() => openSpace('odin')}><BrandMark name="odin" size={24} /></button>
      {/* Órgãos: sempre visíveis; apagados enquanto não baixados, e o clique oferece a instalação. */}
      <div className="rail-projects">
        {organ.status && <>
          <span className="rail-divider" aria-hidden="true" />
          <button className={organ.status.installed ? 'rail-item' : 'rail-item organ-missing'} aria-label={organ.status.installed ? organ.status.name : `${organ.status.name} (não instalada)`} title={organ.status.installed ? organ.status.name : `${organ.status.name} · não instalada`} aria-current={space === 'moneta' ? 'page' : undefined}
            onClick={() => organ.status?.installed ? openSpace('moneta') : setAskOrgan(true)}><OrganIcon status={organ.status} /></button>
        </>}
      </div>
      <button className="rail-item" aria-label="Configurações" title="Configurações" aria-current={space === 'settings' ? 'page' : undefined} onClick={() => go('settings')}><SettingsIcon /></button>
    </nav>

    <div className="spaces">
      <div className="page" hidden={space !== 'ayla' || openProject !== null}>
        <Space compact={view.quick} quickOpening={view.pending} snapshot={snapshot} refresh={refresh} project={null} active={space === 'ayla' && openProject === null} onOpenSettings={section => go('settings', section)} onOpenNote={path => openFiles.current({ target: 'athena', paths: [path] })}
          projects={snapshot.projects} onOpenProject={showProject} onNewProject={() => setCreating(true)} incoming={opened.ayla} />
      </div>
      {visited.map(id => {
        const project = snapshot.projects.find(item => item.id === id);
        if (!project) return null;
        const shown = space === 'ayla' && openProject === id;
        return <div key={id} className="page" hidden={!shown}><Space compact={view.quick} quickOpening={view.pending} snapshot={snapshot} refresh={refresh} project={project} entering={projectEntry?.id === id ? projectEntry.n : null} onOpenSource={openProjectSource} active={shown} onOpenSettings={section => go('settings', section)} onOpenNote={path => openFiles.current({ target: 'athena', paths: [path] })}
          onBack={() => showProject(null)} onDeleted={() => { setVisited(prev => prev.filter(item => item !== id)); showProject(null); }} /></div>;
      })}

      {athenaVisited && !view.quick && <div className="page" hidden={space !== 'athena'}>
        <Athena active={space === 'athena'} onOpenSettings={() => go('settings', 'athena')} projectTarget={projectTarget?.target === 'athena' ? projectTarget : undefined} external={opened.athena} />
      </div>}
      {irisVisited && !view.quick && <div className="page" hidden={space !== 'iris'}>
        <Iris active={space === 'iris'} projectTarget={projectTarget?.target === 'iris' ? projectTarget : undefined} external={opened.iris} onOpenInAyla={path => openFiles.current({ target: 'ayla', paths: [path] })} />
      </div>}
      {odinVisited && !view.quick && <div className="page" hidden={space !== 'odin'}>
        <Odin active={space === 'odin'} reverso={odinReverso} onOpenSettings={() => go('settings', 'odin')} />
      </div>}
      {handVisited && !view.quick && <div className="page" hidden={space !== 'hand'}>
        <Hand active={space === 'hand'} />
      </div>}
      {organ.status?.installed && organVisited && !view.quick && <div className="page" hidden={space !== 'moneta'}>
        <OrganSpace status={organ.status} active={space === 'moneta'} refresh={organ.refresh} onOpenSettings={() => go('settings', 'orgaos')} />
      </div>}

    {space === 'settings' && <div className="settings-layout">
      <aside className="sidebar settings-sidebar" aria-label="Seções das configurações">
        <div className="brand"><span className="brand-name">Configurações</span></div>
        <nav className="conversation-list" aria-label="Seções">
          {sections.map(item => <button key={item.id} className="conversation-item" aria-current={page === 'settings' && currentSection === item.id ? 'location' : undefined} onClick={() => go('settings', item.id)}>{item.label}</button>)}
        </nav>
      </aside>

      <main className="settings-main" onWheel={() => { pinnedSection.current = false; }} onTouchStart={() => { pinnedSection.current = false; }} onKeyDown={() => { pinnedSection.current = false; }}
        onScroll={event => {
          if (pinnedSection.current || page !== 'settings') return;
          const main = event.currentTarget; const top = main.getBoundingClientRect().top + 80;
          // No fim da rolagem, a última seção visível; senão, a última cujo título já passou do topo.
          const atEnd = main.scrollTop + main.clientHeight >= main.scrollHeight - 4;
          const found = sections.map(item => document.getElementById(item.id)).filter((el): el is HTMLElement => Boolean(el));
          const passed = found.filter(el => el.getBoundingClientRect().top <= (atEnd ? main.getBoundingClientRect().bottom - 40 : top));
          const id = (passed[passed.length - 1] ?? found[0])?.id;
          if (id) setCurrentSection(id);
        }}>
        <div className="settings-content">
          {page === 'models' && <><button className="ghost-button back-button" onClick={() => go('settings', 'avancado')}><ChevronLeftIcon size={18} />Configurações</button><Models snapshot={snapshot} refresh={refresh} /></>}
          {page === 'capabilities' && <><button className="ghost-button back-button" onClick={() => go('settings', 'avancado')}><ChevronLeftIcon size={18} />Configurações</button><Capabilities snapshot={snapshot} refresh={refresh} /></>}

          {page === 'settings' && <>
            <header className="settings-header"><h1>Configurações</h1><p>A Ayla cuida das escolhas do dia a dia. Mude só o que quiser.</p><SettingsSearch /></header>
            {error && <p role="alert" className="app-error">{error}</p>}

            <section id="uso" className="settings-group" aria-labelledby="uso-title"><h2 id="uso-title">Uso e personalidade</h2>
              <div className="group-card">
                <fieldset className="group-row stacked">
                  <legend className="row-title">Preferência de uso</legend>
                  <span className="row-hint">Quanto do computador a Ayla pode usar. Mudar aqui não baixa nem carrega modelos.</span>
                  <div className="segmented">{profiles.map(item => <label key={item.title}><input type="radio" name="profile" checked={current === item} disabled={saving} onChange={() => void quickSave({ profile: item.id, resource_percent: null }, `Preferência de uso: ${item.title}.`)} /><span>{item.title}</span></label>)}</div>
                  <span className="row-hint">{current ? current.text : `Personalizado: até ${prefs.resource_percent ?? profiles.find(p => p.id === prefs.profile)?.percent}% da memória.`}{automatic && ` Sugestão para este computador: ${profiles.find(p => p.id === snapshot.recommended_profile)?.title}.`}</span>
                </fieldset>
                <div className="group-row stacked">
                  <label className="row-title" htmlFor="personality">Personalidade</label>
                  <span className="row-hint">Como você quer que a Ayla converse: tom, humor e nível de detalhe. Não muda as regras de privacidade.</span>
                  <textarea id="personality" rows={4} maxLength={4000} value={draft.personality} placeholder="Ex.: seja acolhedora, direta e use humor leve. Explique com exemplos simples." onChange={e => update({ personality: e.target.value })} />
                  <div className="row-actions">
                    <button className="primary-action" disabled={saving || draft.personality === prefs.personality} onClick={() => void apply('Personalidade salva.')}>Salvar</button>
                    <button className="ghost-button" disabled={saving || !prefs.personality.trim()} onClick={() => { setDraft(prev => prev ? { ...prev, personality: '' } : prev); void quickSave({ personality: '' }, 'Personalidade original restaurada.'); }}>Restaurar a original</button>
                  </div>
                </div>
              </div>
            </section>

            <DesktopSettings value={prefs.desktop} saving={saving} save={desktop => void quickSave({desktop})} run={desktopAction} />
            <AppearanceSettings saved={prefs.appearance} onPreview={setPreview} onSaved={() => void refresh()} />
            <section id="microfone" className="settings-group" aria-labelledby="mic-title"><h2 id="mic-title">Microfone</h2>
              <div className="group-card">
                <label className="group-row">
                  <span className="row-text"><span className="row-title">Falar com a Ayla</span><span className="row-hint">{prefs.voice === false ? 'A transcrição roda neste computador; a Ayla responde em texto.' : transcriber ? 'Pronto neste computador. A Ayla responde em texto.' : snapshot.setup?.active ? 'Preparando o microfone…' : 'Ativado, mas ainda falta preparar a transcrição.'}</span></span>
                  <input type="checkbox" role="switch" className="switch" checked={prefs.voice !== false} disabled={saving} onChange={e => toggleVoice(e.target.checked)} />
                </label>
                {prefs.voice !== false && !transcriber && !snapshot.setup?.active && <div className="group-row"><span className="row-text"><span className="row-title">Transcrição</span></span><button onClick={() => void native('setup_start').catch(err => setError(errorText(err))).finally(() => void refresh())}>Preparar agora</button></div>}
              </div>
            </section>

            <section id="notificacoes" className="settings-group" aria-labelledby="notify-title"><h2 id="notify-title">Notificações</h2>
              <div className="group-card">
                <label className="group-row">
                  <span className="row-text"><span className="row-title">Resposta pronta</span><span className="row-hint">Quando você estiver em outra janela</span></span>
                  <input type="checkbox" role="switch" className="switch" checked={prefs.notifications.reply} disabled={saving} onChange={e => void quickSave({ notifications: { ...prefs.notifications, reply: e.target.checked } })} />
                </label>
                <label className="group-row">
                  <span className="row-text"><span className="row-title">Lembretes</span><span className="row-hint">Na hora marcada, com o texto do lembrete</span></span>
                  <input type="checkbox" role="switch" className="switch" checked={prefs.notifications.reminders} disabled={saving} onChange={e => void quickSave({ notifications: { ...prefs.notifications, reminders: e.target.checked } })} />
                </label>
                <label className="group-row">
                  <span className="row-text"><span className="row-title">Preparo de modelos</span><span className="row-hint">Quando um download termina ou dá erro</span></span>
                  <input type="checkbox" role="switch" className="switch" checked={prefs.notifications.setup} disabled={saving} onChange={e => void quickSave({ notifications: { ...prefs.notifications, setup: e.target.checked } })} />
                </label>
              </div>
              <div className="row-actions"><button className="ghost-button" onClick={() => { void native('notify_test').then(() => setNotice('Notificação enviada. Se não apareceu, confira as notificações do sistema.')).catch(e => setError(errorText(e))); }}>Testar notificação</button></div>
              <p className="group-note">As notificações nunca mostram o conteúdo das conversas; os lembretes mostram só o texto do próprio lembrete.</p>
            </section>

            <Reminders />

            <AthenaSettings prefs={prefs} saving={saving} save={quickSave} />

            <OdinSettings fontes={prefs.odin_sources ?? []} saving={saving} save={quickSave} />

            <CloudSettings snapshot={snapshot} saving={saving} save={quickSave} />

            <MemoryPanel snapshot={snapshot} refresh={refresh} />

            <OrganSettings status={organ.status} refresh={organ.refresh} />

            <BasesSettings />

            <ImageSearchSettings />

            <section id="backups" className="settings-group" aria-labelledby="backups-title"><h2 id="backups-title">Backups</h2>
              <div className="group-card">
                <div className="group-row"><span className="row-text"><span className="row-title">Pasta de backups</span><span className="row-hint">Cópias de antes das mudanças, só neste computador: fichas de RPG antes da primeira edição pela Ayla e os dados antes das atualizações.</span></span>
                  <button onClick={() => void native('backups_abrir').catch(err => setError(errorText(err)))}>Abrir a pasta</button></div>
              </div>
            </section>

            <section id="avancado" className="settings-group" aria-labelledby="advanced-title"><h2 id="advanced-title">Opções avançadas</h2>
              <div className="group-card">
                <button className="group-row link-row" data-search="modelos recomendados biblioteca local importar modelo capacidade nome componentes de execução" onClick={() => go('models')}><span className="row-text"><span className="row-title">Modelos e componentes</span><span className="row-hint">Baixar, importar e remover modelos e motores</span></span><ChevronRightIcon size={18} /></button>
                <button className="group-row link-row" data-search="voz memória semântica privacidade transcrever arquivo WAV gravar áudio guardar nota buscar por significado solicitar provedor cloud" onClick={() => go('capabilities')}><span className="row-text"><span className="row-title">Ferramentas de transcrição e memória</span><span className="row-hint">Transcrever arquivos e buscar memórias por significado</span></span><ChevronRightIcon size={18} /></button>
              </div>
              <details className="group-card advanced-details">
                <summary>Recursos, nuvem e dados</summary>
                <McpServidores />
                <McpSettings />
                <div className="advanced-block"><h3>Seu computador</h3>
                  <p><b>{gib(snapshot.hardware.ram_total_bytes)} GB</b> de memória · <b>{snapshot.hardware.logical_cpus}</b> processadores lógicos</p>
                  <p>{snapshot.hardware.gpus.length ? snapshot.hardware.gpus.map(g => `${g.vendor}${g.vram_total_bytes ? ` · ${gib(g.vram_total_bytes)} GB gráficos detectados` : ' · memória gráfica não identificada'}`).join(' / ') : 'Memória gráfica não identificada. Isso não impede o uso da Ayla.'}</p>
                  <p>Orçamento disponível agora: {formatBytes(snapshot.memory_budget_bytes)}, com reserva para o sistema.</p>
                  <button onClick={() => void refresh()}>Atualizar</button>
                </div>
                <div className="advanced-block"><h3>Limites técnicos</h3>
                  <label>Limite personalizado de memória (%)<input type="number" min={5} max={90} value={draft.resource_percent ?? profiles.find(p => p.id === profile)?.percent ?? 50} onChange={e => update({ resource_percent: Number(e.target.value) })} /></label>
                  <label className="check"><input type="checkbox" checked={draft.context_auto ?? draft.context_tokens === 8192} onChange={e => update(e.target.checked ? { context_auto: true, context_tokens: 8192 } : { context_auto: false })} /> Contexto automático: 32.768 tokens com placa de vídeo, 8.192 sem</label>
                  <label>Contexto máximo do modelo (tokens)<input type="number" min={512} max={32768} step={512} disabled={draft.context_auto ?? draft.context_tokens === 8192} value={draft.context_tokens} onChange={e => update({ context_auto: false, context_tokens: Number(e.target.value) })} /></label>
                  <label>Liberar modelo após inatividade (segundos)<input type="number" min={0} max={3600} value={draft.idle_seconds} onChange={e => update({ idle_seconds: Number(e.target.value) })} /></label>
                  <label>Mensagens recentes no contexto<input type="number" min={2} max={200} value={draft.history_messages} onChange={e => update({ history_messages: Number(e.target.value) })} /></label>
                  <label>Limite de caracteres do histórico<input type="number" min={1000} max={200000} value={draft.history_chars} onChange={e => update({ history_chars: Number(e.target.value) })} /></label>
                  <p>O orçamento limita a estimativa de carregamento; o consumo real varia entre arquiteturas. Respostas interrompidas ficam identificadas e não entram no contexto.</p>
                  <button className="primary-action" disabled={saving} onClick={() => void apply('Limites salvos.')}>Salvar limites</button>
                </div>
                <div className="advanced-block"><h3>Outro provedor compatível</h3>
                  <p>Para um serviço compatível com a API da OpenAI que não está na lista de Nuvem. O modo Automático classifica a privacidade do pedido neste computador antes de usar a nuvem.</p>
                  <label>Endereço HTTPS<input type="url" value={draft.cloud_endpoint} onChange={e => update({ cloud_endpoint: e.target.value })} placeholder="https://seu-provedor/v1" /></label>
                  <label>Modelo<input value={draft.cloud_model} onChange={e => update({ cloud_model: e.target.value })} /></label>
                  <button className="primary-action" disabled={saving || !draft.cloud_endpoint} onClick={() => { const value = { ...draft, cloud_provider: 'custom', onboarding_complete: true }; setDraft(value); void savePreferences(value).then(() => refresh()).then(() => setNotice('Provedor próprio salvo e em uso.')).catch(e => setError(errorText(e))); }}>Usar este provedor</button>
                  <label>Chave do provedor<input type="password" autoComplete="off" value={key} onChange={e => setKey(e.target.value)} /></label>
                  <label className="check"><input type="checkbox" checked={remember} onChange={e => setRemember(e.target.checked)} />Guardar no cofre do sistema</label>
                  <div className="row-actions">
                    <button disabled={saving || !key || !providerSaved} onClick={() => void saveKey()}>{remember ? 'Guardar chave no cofre' : 'Usar chave nesta sessão'}</button>
                    <Confirm disabled={saving || !providerSaved} question="Esquecer a chave deste provedor neste computador?" confirm="Esquecer" onConfirm={() => { void native('cloud_key', { key: '', remember: false, endpoint: draft.cloud_endpoint }).then(() => setNotice('Chave removida.')).catch(e => setError(errorText(e))); }}>Esquecer chave deste provedor</Confirm>
                  </div>
                </div>
                <div className="advanced-block"><h3>Dados</h3>
                  <p>As conversas ficam isoladas no banco local. O histórico antigo permanece guardado, sem resumos automáticos.</p>
                  <div className="row-actions">
                    <button onClick={() => { void native('backup_data').then(() => setNotice('Backup criado na pasta de dados da Ayla.')).catch(e => setError(errorText(e))); }}>Criar backup</button>
                    <button onClick={() => { void native<number | null>('import_legacy').then(count => { if (count !== null) setNotice(`Histórico importado: ${count} mensagens em uma conversa separada. Fonte original preservada.`); }).catch(e => setError(errorText(e))); }}>Importar histórico anterior</button>
                  </div>
                </div>
                <div className="advanced-block"><h3>Medições locais</h3>
                  <p>Tempo até o primeiro trecho, duração e quantidade de trechos das últimas respostas.</p>
                  {!snapshot.metrics.length && <p>Ainda sem medições.</p>}
                  {snapshot.metrics.slice(0, 5).map((m, i) => <p key={i}>Primeiro trecho: {m.first_token_ms ?? '—'} ms · duração: {m.duration_ms} ms · {m.chunks} trechos{m.prompt_tps != null ? ` · leitura: ${Math.round(m.prompt_tps)} tok/s (${m.prompt_tokens ?? 0} novos${m.cache_tokens ? `, ${m.cache_tokens} do cache` : ''})` : ''}{m.decode_tps != null ? ` · geração: ${m.decode_tps.toFixed(1)} tok/s` : ''}{m.cancelled ? ' · interrompida' : ''}</p>)}
                </div>
              </details>
            </section>

            <section id="sessao" className="settings-group" aria-labelledby="session-title"><h2 id="session-title">Encerrar ou reiniciar</h2>
              <div className="group-card">
                <div className="group-row"><span className="row-text"><span className="row-title">Reiniciar a Ayla</span><span className="row-hint">Fecha e abre de novo, com conversas e configurações guardadas.{organ.status?.container ? ' A Moneta reinicia junto.' : ''}</span></span>
                  <button onClick={() => desktopAction('restart')}>Reiniciar</button></div>
                <div className="group-row"><span className="row-text"><span className="row-title">Encerrar a Ayla</span><span className="row-hint">Fecha a Ayla, inclusive em segundo plano.{organ.status?.container ? ' A Moneta aberta por ela também é encerrada.' : ''}</span></span>
                  <button onClick={() => desktopAction('quit')}>Encerrar</button></div>
              </div>
            </section>
          </>}
          {notice && <p role="status" className="notice">{notice}</p>}
        </div>
      </main>
    </div>}
    </div>

    {askOrgan && organ.status && <OrganInstallDialog status={organ.status} refresh={organ.refresh} onClose={() => setAskOrgan(false)} onInstalled={() => { setAskOrgan(false); openSpace('moneta'); }} />}

    {creating && <div className="dialog-backdrop" onClick={closeNewProject}>
      <form className="dialog" role="dialog" aria-modal="true" aria-labelledby="new-project-title" onSubmit={e => void createProject(e)} onClick={e => e.stopPropagation()} onKeyDown={e => { if (e.key === 'Escape') closeNewProject(); }}>
        <h2 id="new-project-title">Novo projeto</h2>
        <p>Um espaço com conversas e memória próprias, focado em algo específico. O que a Ayla aprende nele fica nele.</p>
        <label>Nome<input autoFocus value={projectName} maxLength={80} onChange={e => setProjectName(e.target.value)} placeholder="Ex.: Mudança para Recife" /></label>
        <label>Sobre o projeto (opcional)<textarea rows={3} maxLength={2000} value={projectAbout} onChange={e => setProjectAbout(e.target.value)} placeholder="Do que se trata, objetivos, prazos…" /></label>
        {projectError && <p role="alert" className="app-error">{projectError}</p>}
        <div className="row-actions"><button className="primary-action" disabled={!projectName.trim()}>Criar projeto</button><button type="button" className="ghost-button" onClick={closeNewProject}>Cancelar</button></div>
      </form>
    </div>}
  </div></AppearanceContext.Provider>;
}
