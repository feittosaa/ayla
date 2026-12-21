import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useContextMenu } from './useContextMenu';
import { listen } from '@tauri-apps/api/event';
import ProjectSources, { type ProjectSource } from './ProjectSources';
import ProjectLook, { IconMask } from './ProjectLook';
import { PROJECT_COLORS } from '../services/ProjectLook';
import Chat from './Chat';
import MemoryPanel from './MemoryPanel';
import AppVersion from './AppVersion';
import { native, errorText, fileLabels, formatBytes, type Conversation, type FileInfo, type Project, type Snapshot } from '../services/Desktop';
import { ChevronLeftIcon, ChevronRightIcon, CloudIcon, DatabaseIcon, EyeOffIcon, WarningIcon, ImageIcon, ComputerIcon, FileIcon, FolderIcon, PencilIcon, PinIcon, UnreadIcon, PlusIcon, SidebarIcon, TrashIcon } from './Icons';
import BrandMark from './BrandMark';
import BasesDialog from './BasesDialog';
import { listBases, onBasesChanged, basesChanged, type Base } from '../services/Bases';
import { ACADEMIC_SOURCES, IMAGE_SOURCES, type KeyStatus, type Source } from '../services/Sources';

type View = 'chat' | 'overview' | 'memory' | 'files';
/** Arquivos que chegaram pelo "Abrir com Ayla": entram como anexos de uma conversa nova. */
export type Incoming = { id: number; paths: string[] };
type Slot = { key: string; conversation: Conversation | null; busy: boolean; attach?: Incoming };
let slotCounter = 0;
/** Aviso entre os espaços abertos: uma conversa mudou de lugar. */
const MOVED_EVENT = 'ayla-conversation-moved';
type Props = {
  snapshot: Snapshot; refresh: () => Promise<void>;
  /** `null` é o espaço geral da Ayla; senão, um projeto. */
  project: Project | null;
  /** Espaço visível no momento. */
  active: boolean;
  compact?: boolean;
  quickOpening?: number | null;
  /** Muda a cada entrada no projeto pelo menu: abre uma conversa nova. */
  entering?: number | null;
  onOpenSource?: (source: ProjectSource) => void;
  onDeleted?: () => void;
  onOpenSettings?: (section: string) => void;
  /** Na barra da Ayla: lista de projetos, abrir e criar. */
  projects?: Project[];
  onOpenProject?: (id: string) => void;
  onOpenNote?: (path: string) => void;
  onNewProject?: () => void;
  /** No projeto: voltar para a conversa geral da Ayla. */
  onBack?: () => void;
  incoming?: Incoming | null;
};

/** Avatar do projeto: o ícone escolhido (Lucide) ou as iniciais, sobre a cor de fundo (automática pelo id, escolhida ou sem cor). */
export function ProjectAvatar({ project, size = 36 }: { project: Pick<Project, 'id' | 'name' | 'icon_svg' | 'color'>; size?: number }) {
  const palette = PROJECT_COLORS.slice(0, 6);
  const hash = [...project.id].reduce((sum, c) => sum + c.charCodeAt(0), 0);
  const initials = project.name.trim().split(/\s+/).slice(0, 2).map(word => word[0]).join('').toUpperCase() || '?';
  const plain = project.color === 'none';
  const background = plain ? 'transparent' : project.color || palette[hash % palette.length];
  return <span className={plain ? 'avatar plain' : 'avatar'} style={{ width: size, height: size, background, fontSize: Math.max(10, Math.round(size * 0.38)) }} aria-hidden="true">
    {project.icon_svg ? <IconMask svg={project.icon_svg} size={Math.round(size * 0.7)} /> : initials}
  </span>;
}

/** Um espaço: a conversa geral da Ayla ou um projeto, com barra própria. */
function readPinnedConversations(key: string): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === 'string') : [];
  } catch { return []; }
}

export default function Space({ snapshot, refresh, project, active, compact = false, quickOpening, entering, onDeleted, onOpenSettings, onOpenNote, onOpenSource, projects = [], onOpenProject, onNewProject, onBack, incoming }: Props) {
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const menu = useContextMenu();
  // Cada conversa respondendo fica montada (oculta) para a resposta seguir enquanto outra é aberta.
  const [slots, setSlots] = useState<Slot[]>([{ key: 'c0', conversation: null, busy: false }]);
  const [activeKey, setActiveState] = useState('c0');
  // A conversa ativa também numa referência: o efeito que desmonta as conversas paradas pode rodar
  // depois de um clique em "Nova conversa" com o valor antigo e apagaria a conversa recém-criada.
  const activeKeyRef = useRef('c0');
  const setActiveKey = useCallback((key: string) => { activeKeyRef.current = key; setActiveState(key); }, []);
  const conversation = slots.find(s => s.key === activeKey)?.conversation ?? null;
  /** Troca a conversa em todas as abas onde ela aparece (título, permissão). */
  const replaceConversation = useCallback((id: string, change: (c: Conversation) => Conversation | null) => {
    setSlots(prev => prev.map(s => s.conversation?.id === id ? { ...s, conversation: change(s.conversation) } : s));
  }, []);
  const [view, setView] = useState<View>('chat');
  const [narrow, setNarrow] = useState(() => window.matchMedia('(max-width: 1000px)').matches);
  const [normalSidebar, setNormalSidebar] = useState(true);
  const [overlaySidebar, setOverlaySidebar] = useState(false);
  useEffect(() => {
    const query = window.matchMedia('(max-width: 1000px)');
    const update = () => { setNarrow(query.matches); setOverlaySidebar(false); };
    query.addEventListener('change', update);
    return () => query.removeEventListener('change', update);
  }, []);
  const [compactSidebar, setCompactSidebar] = useState(false);
  const sidebar = compact ? compactSidebar : narrow ? overlaySidebar : normalSidebar;
  const setSidebar = compact ? setCompactSidebar : narrow ? setOverlaySidebar : setNormalSidebar;
  // "Nova conversa" põe o cursor na barra de mensagem (cada clique é um pedido novo de foco).
  const [newChatFocus, setNewChatFocus] = useState<number | null>(null);
  const focusComposer = compact && active ? quickOpening : null;
  useLayoutEffect(() => {
    if (focusComposer == null) return;
    setView('chat');
    setCompactSidebar(false);
  }, [focusComposer]);
  const [error, setError] = useState('');
  const [editing, setEditing] = useState<string | null>(null); const [draftTitle, setDraftTitle] = useState(''); const [confirming, setConfirming] = useState<string | null>(null);
  const projectId = project?.id ?? null;
  const pinKey = `ayla-conversation-pins:${projectId ?? 'general'}`;
  const [pins, setPins] = useState(() => readPinnedConversations(pinKey));
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === pinKey || event.key === null) setPins(readPinnedConversations(pinKey));
    };
    window.addEventListener('storage', sync);
    return () => window.removeEventListener('storage', sync);
  }, [pinKey]);
  function pinConversation(id: string, pinned: boolean) {
    const next = readPinnedConversations(pinKey).filter(item => item !== id);
    if (pinned) next.push(id);
    try {
      localStorage.setItem(pinKey, JSON.stringify(next));
      setPins(next);
    } catch { setError('Não foi possível guardar as conversas fixadas.'); }
  }
  const byId = new Map(conversations.map(item => [item.id, item]));
  const pinnedIds = new Set(pins);
  const orderedConversations = [...pins.flatMap(id => byId.get(id) ?? []), ...conversations.filter(item => !pinnedIds.has(item.id))];
  const mode = snapshot.preferences.usage_mode;
  const where = mode === 'local_only' ? 'Tudo roda neste computador' : mode === 'cloud_only' ? 'Respostas pela nuvem, com sua revisão' : 'Nuvem disponível';

  useEffect(() => {
    const load = () => void native<Conversation[]>('conversations', { project: projectId }).then(setConversations).catch(e => setError(errorText(e)));
    load();
    // Conversa movida em outro espaço: as listas abertas (origem e destino) se refazem.
    window.addEventListener(MOVED_EVENT, load);
    return () => window.removeEventListener(MOVED_EVENT, load);
  }, [projectId]);
  // Título resumido pela Ayla depois da primeira resposta.
  useEffect(() => {
    const stop = listen<{ id: string; title: string }>('conversation-updated', event => {
      const { id, title } = event.payload;
      setConversations(prev => prev.map(c => c.id === id ? { ...c, title } : c));
      replaceConversation(id, current => ({ ...current, title }));
    });
    return () => { void stop.then(unlisten => unlisten()); };
  }, [replaceConversation]);
  const onConversation = useCallback((key: string, item: Conversation) => {
    setSlots(prev => prev.map(s => s.key === key ? { ...s, conversation: item } : s));
    setConversations(prev => prev.some(c => c.id === item.id) ? prev.map(c => c.id === item.id ? item : c) : [item, ...prev]);
  }, []);
  /** Conversa que recebeu uma mensagem sobe na lista (ordem pela modificação mais recente). */
  const toTop = useCallback((id: string) => {
    setConversations(prev => {
      const at = prev.findIndex(c => c.id === id);
      return at <= 0 ? prev : [prev[at], ...prev.slice(0, at), ...prev.slice(at + 1)];
    });
  }, []);
  /** Não lida: destaque na lateral até abrir a conversa (guardado no banco). */
  const markUnread = useCallback((id: string, unread: boolean) => {
    setConversations(prev => prev.map(c => c.id === id ? { ...c, unread } : c));
    setSlots(prev => prev.map(s => s.conversation?.id === id ? { ...s, conversation: { ...s.conversation, unread } } : s));
    void native('conversation_unread', { id, unread }).catch(e => setError(errorText(e)));
  }, []);
  // Para saber, quando uma resposta termina, se a pessoa está olhando para aquela conversa.
  const watching = useRef({ activeKey: 'c0', view: 'chat' as View, active: true, slots: [] as Slot[] });
  /** Uma conversa que terminou de responder fora da tela deixa de ficar montada e fica não lida. */
  const setSlotBusy = useCallback((key: string, busy: boolean) => {
    const now = watching.current;
    const slot = now.slots.find(s => s.key === key);
    if (slot && slot.busy && !busy && slot.conversation && (key !== now.activeKey || now.view !== 'chat' || !now.active)) markUnread(slot.conversation.id, true);
    setSlots(prev => {
      const slot = prev.find(s => s.key === key);
      if (!slot || slot.busy === busy) return prev;
      return prev.map(s => s.key === key ? { ...s, busy } : s);
    });
  }, [markUnread]);
  useEffect(() => { setSlots(prev => { const active = activeKeyRef.current; return prev.some(s => s.key !== active && !s.busy) ? prev.filter(s => s.key === active || s.busy) : prev; }); }, [slots, activeKey]);
  const busyIds = new Set(slots.filter(s => s.busy && s.conversation).map(s => s.conversation!.id));
  useEffect(() => { watching.current = { activeKey, view, active, slots }; });
  /** Atualiza uma conversa na lista (e a aberta) sem trocar de conversa. */
  const patch = useCallback((item: Conversation) => {
    setConversations(prev => prev.map(c => c.id === item.id ? item : c));
    replaceConversation(item.id, () => item);
  }, [replaceConversation]);
  async function rename(item: Conversation) {
    const title = draftTitle.trim(); setEditing(null);
    if (!title || title === item.title) return;
    try { await native('rename_conversation', { id: item.id, title }); patch({ ...item, title }); } catch (e) { setError(errorText(e)); }
  }
  // Destinos possíveis: o geral (de dentro de um projeto) e os outros projetos.
  const destinations = Boolean(project) || snapshot.projects.length > 0;
  const openMove = (item: Conversation) => { setEditing(null); setConfirming(null); setMoving({ id: item.id, to: project ? '' : snapshot.projects[0]?.id ?? '' }); };
  /** Destino escolhido no "Mover para…" (a conversa da linha e o projeto; vazio é o geral). */
  const [moving, setMoving] = useState<{ id: string; to: string } | null>(null);
  const [moved, setMoved] = useState('');
  async function move(item: Conversation, to: string | null) {
    setMoving(null); setError('');
    if (to === projectId) return;
    try {
      await native('move_conversation', { id: item.id, project: to });
      if (pinnedIds.has(item.id)) pinConversation(item.id, false);
      setConversations(prev => prev.filter(c => c.id !== item.id));
      replaceConversation(item.id, () => null);
      const name = to ? snapshot.projects.find(p => p.id === to)?.name ?? 'o projeto' : 'Ayla (geral)';
      setMoved(`“${item.title}” foi para ${name}.`);
      window.dispatchEvent(new Event(MOVED_EVENT));
      await refresh();
    } catch (e) { setError(errorText(e)); }
  }
  useEffect(() => { if (!moved) return; const id = setTimeout(() => setMoved(''), 5000); return () => clearTimeout(id); }, [moved]);
  // Arrastar a conversa até um projeto (ou até a Ayla, para o geral). Arrasto próprio, pelo
  // ponteiro: os alvos marcam `data-drop-project` (vazio = geral) em qualquer parte da janela.
  const [dragging, setDragging] = useState<{ item: Conversation; x: number; y: number; target: string | null } | null>(null);
  const swallowClick = useRef(false);
  function startDrag(item: Conversation, e: React.PointerEvent) {
    if (e.button !== 0 || busyIds.has(item.id)) return;
    const start = { x: e.clientX, y: e.clientY };
    let live = false; let over: HTMLElement | null = null;
    const targetAt = (x: number, y: number) => {
      const el = (document.elementFromPoint(x, y) as HTMLElement | null)?.closest<HTMLElement>('[data-drop-project]') ?? null;
      return el && (el.dataset.dropProject || null) !== projectId ? el : null;
    };
    const onMove = (ev: PointerEvent) => {
      if (!live && Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
      live = true;
      const el = targetAt(ev.clientX, ev.clientY);
      if (el !== over) { over?.classList.remove('drop-target'); el?.classList.add('drop-target'); over = el; }
      setDragging({ item, x: ev.clientX, y: ev.clientY, target: el ? el.dataset.dropProject ?? '' : null });
    };
    const finish = (ev: PointerEvent | KeyboardEvent) => {
      window.removeEventListener('pointermove', onMove); window.removeEventListener('pointerup', finish); window.removeEventListener('keydown', cancel);
      over?.classList.remove('drop-target'); setDragging(null);
      if (!live) return;
      swallowClick.current = true; setTimeout(() => { swallowClick.current = false; }, 0);
      if (ev instanceof PointerEvent && over) void move(item, over.dataset.dropProject || null);
    };
    const cancel = (ev: KeyboardEvent) => { if (ev.key === 'Escape') { over = null; finish(ev); } };
    window.addEventListener('pointermove', onMove); window.addEventListener('pointerup', finish); window.addEventListener('keydown', cancel);
  }
  async function remove(item: Conversation) {
    setConfirming(null);
    try {
      await native('delete_conversation', { id: item.id });
      if (pinnedIds.has(item.id)) pinConversation(item.id, false);
      setConversations(prev => prev.filter(c => c.id !== item.id));
      replaceConversation(item.id, () => null);
      await refresh();
    } catch (e) { setError(errorText(e)); }
  }
  // Bases de dados na barra (só no espaço geral): recolhidas ao abrir; clicar escolhe a base
  // para a próxima mensagem da conversa aberta.
  const [basesOpen, setBasesOpen] = useState(false); const [bases, setBases] = useState<Base[]>([]); const [keys, setKeys] = useState<KeyStatus | null>(null);
  const [picked, setPicked] = useState<{ id: string; name: string; local?: boolean }[]>([]);
  const [addingBase, setAddingBase] = useState(false); const [removingBase, setRemovingBase] = useState<string | null>(null);
  useEffect(() => {
    if (project) return;
    const load = () => {
      void listBases().then(list => { setBases(list); setPicked(prev => prev.filter(p => !list.some(b => b.id === p.id && !b.installed))); }).catch(() => setBases([]));
      void native<KeyStatus>('image_keys_status').then(status => { setKeys(status); setPicked(prev => prev.filter(p => { const s = IMAGE_SOURCES.find(i => i.id === p.id); return !s?.key || status[s.key]; })); }).catch(() => setKeys(null));
    };
    load();
    return onBasesChanged(load);
  }, [project]);
  const togglePick = (item: { id: string; name: string }) => setPicked(prev => prev.some(p => p.id === item.id) ? prev.filter(p => p.id !== item.id) : [...prev, { id: item.id, name: item.name }]);
  /** Fonte indisponível: o aviso explica o que falta e o clique leva à configuração. */
  const sourceRow = (source: Source, warning: string | null, icon: React.ReactNode) => removingBase === source.id
    ? confirmRemoval(source.id, source.name, 'Ela sai da barra e não é mais consultada. Dá para trazer de volta pelo +.')
    : <div key={source.id} className="conversation-row">
    <button className="conversation-item base-item" aria-pressed={!warning && picked.some(p => p.id === source.id)}
      title={warning ? `${source.name}: ${warning}` : `${source.name} · ${source.hint}\nClique para usar na próxima mensagem`}
      onClick={() => warning ? onOpenSettings?.('imagens') : togglePick(source)}>{icon}<span>{source.name}</span>
      {warning && <span className="source-warning" aria-label={warning}><WarningIcon size={14} /></span>}</button>
    {removeButton(source.id, source.name)}
  </div>;
  // Qualquer item da barra pode sair: bases (baixadas perdem os dados), fontes de imagens e acadêmicas.
  // Volta pelo "+"; não é um bloqueio permanente.
  const hidden = snapshot.preferences.hidden_sources ?? [];
  async function removeSource(id: string) {
    setRemovingBase(null); setPicked(prev => prev.filter(p => p.id !== id && `base:${p.id}` !== id));
    try { await native('source_remove', { id }); basesChanged(); await refresh(); } catch (e) { setError(errorText(e)); }
  }
  const confirmRemoval = (id: string, name: string, detail: string) => <div key={id} className="conversation-confirm" role="group" aria-label="Confirmar remoção">
    <span>Remover “{name}”?</span><small>{detail}</small>
    <div className="row-actions"><button className="danger-action" onClick={() => void removeSource(id)}>Remover</button><button className="ghost-button" onClick={() => setRemovingBase(null)}>Cancelar</button></div>
  </div>;
  const removeButton = (id: string, name: string) => <span className="row-tools"><button className="icon-button tiny" aria-label={`Remover “${name}”`} title="Remover" onClick={() => setRemovingBase(id)}><TrashIcon size={15} /></button></span>;
  // "Abrir com Ayla": uma conversa nova com os arquivos na caixa de mensagem, sem enviar.
  const handled = useRef(0);
  useEffect(() => {
    if (!incoming || incoming.id === handled.current) return;
    handled.current = incoming.id;
    const current = slots.find(s => s.key === activeKey);
    if (current && !current.busy) setSlots(prev => prev.map(s => s.key === activeKey ? { ...s, conversation: null, attach: incoming } : s));
    else {
      const key = `c${++slotCounter}`;
      setSlots(prev => [...prev, { key, conversation: null, busy: false, attach: incoming }]); setActiveKey(key);
    }
    setView('chat');
    if (compact || narrow) setSidebar(false);
    // Só um pedido novo (`id`) abre outra conversa.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [incoming]);
  useEffect(() => {
    if (entering != null) openConversation(null);
    // Só uma entrada nova (`entering`) abre outra conversa.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [entering]);
  function openConversation(item: Conversation | null) {
    if (item?.unread) markUnread(item.id, false);
    const open = item && slots.find(s => s.conversation?.id === item.id);
    const current = slots.find(s => s.key === activeKey);
    if (open) setActiveKey(open.key);
    else if (current && !current.busy) setSlots(prev => prev.map(s => s.key === activeKey ? { ...s, conversation: item } : s));
    else {
      const key = `c${++slotCounter}`;
      setSlots(prev => [...prev, { key, conversation: item, busy: false }]); setActiveKey(key);
    }
    setView('chat');
    if (compact || narrow) setSidebar(false);
    if (!item) setNewChatFocus(n => (n ?? 0) + 1);
  }

  return <div className="chat-layout">
    {menu.element}
    {addingBase && <BasesDialog hidden={hidden} onClose={() => setAddingBase(false)} onRestored={() => { basesChanged(); void refresh(); }} />}
    {(compact || narrow) && sidebar && <div className="sidebar-backdrop" aria-hidden="true" onClick={() => setSidebar(false)} />}
    {dragging && <div className="drag-ghost" style={{ left: dragging.x + 14, top: dragging.y + 10 }}>{dragging.item.title}{dragging.target !== null && <small> → {dragging.target ? snapshot.projects.find(p => p.id === dragging.target)?.name : 'Ayla (geral)'}</small>}</div>}
    {sidebar && <aside className="sidebar" aria-label={project ? `Projeto ${project.name}` : 'Conversas'}>
      {project && onBack && <button className="ghost-button back-to-ayla" data-drop-project="" onClick={onBack}><ChevronLeftIcon size={16} />Ayla</button>}
      <div className="brand">
        {project ? <ProjectAvatar project={project} size={28} /> : <BrandMark name="ayla" size={24} />}
        <span className="brand-name" title={project?.name}>{project ? project.name : 'Ayla'}</span>
        <button className="icon-button" aria-label="Recolher a barra lateral" onClick={() => setSidebar(false)}><SidebarIcon /></button>
      </div>
      {project && <nav className="space-nav" aria-label="Seções do projeto">
        <button className="conversation-item" aria-current={view === 'overview' ? 'page' : undefined} onClick={() => setView('overview')}>Visão geral</button>
        <button className="conversation-item" aria-current={view === 'memory' ? 'page' : undefined} onClick={() => setView('memory')}>Memória</button>
        <button className="conversation-item" aria-current={view === 'files' ? 'page' : undefined} onClick={() => setView('files')}>Arquivos e fontes</button>
      </nav>}
      <button className="new-chat" onClick={() => openConversation(null)}><PlusIcon size={18} />Nova conversa</button>
      <nav className="conversation-list" aria-label="Conversas e projetos">
        {!project && <>
          <div className="sidebar-label-row">
            <button className="sidebar-toggle" aria-expanded={basesOpen} onClick={() => setBasesOpen(o => !o)}><ChevronRightIcon size={16} />Bases</button>
            <button className="icon-button small" aria-label="Adicionar base de dados" title="Adicionar base de dados" onClick={() => setAddingBase(true)}><PlusIcon size={16} /></button>
          </div>
          {basesOpen && <div className="sources-list">
            <p className="sources-group">Dados</p>
            {bases.filter(base => !hidden.includes(`base:${base.id}`)).map(base => removingBase === `base:${base.id}`
              ? confirmRemoval(`base:${base.id}`, base.name, base.origin === 'voce' ? 'Os dados saem deste computador e ela sai do seu catálogo; dá para sugerir o link de novo.' : base.installed ? 'Os dados saem deste computador e ela sai da barra. Dá para baixar de novo pelo +.' : 'Ela sai da barra. Dá para trazer de volta pelo +.')
              : <div key={base.id} className="conversation-row">
                  <button className="conversation-item base-item" aria-pressed={Boolean(base.installed) && picked.some(p => p.id === base.id)}
                    title={base.installed ? `${base.name} · ${base.publisher}\nClique para usar na próxima mensagem` : `${base.name}: ainda não baixada. Clique para baixar em Configurações.`}
                    onClick={() => base.installed ? togglePick(base) : onOpenSettings?.('bases')}><DatabaseIcon size={16} /><span>{base.name}</span>
                    {!base.installed && <span className="source-warning" aria-label="Ainda não baixada"><WarningIcon size={14} /></span>}</button>
                  {removeButton(`base:${base.id}`, base.name)}
                </div>)}
            <p className="sources-group">Imagens</p>
            {IMAGE_SOURCES.filter(source => !hidden.includes(source.id)).map(source => sourceRow(source, source.key && keys && !keys[source.key] ? 'falta a chave da API. Clique para configurar.' : null, <ImageIcon size={16} />))}
            <p className="sources-group">Acadêmico</p>
            {ACADEMIC_SOURCES.filter(source => !hidden.includes(source.id)).map(source => sourceRow(source, null, <FileIcon size={16} />))}
          </div>}
          <div className="sidebar-label-row"><p className="sidebar-label">Projetos</p><button className="icon-button small" aria-label="Novo projeto" title="Novo projeto" onClick={onNewProject}><PlusIcon size={16} /></button></div>
          {!projects.length && <button className="conversation-item muted" onClick={onNewProject}>Criar um projeto…</button>}
          {projects.map(item => <button key={item.id} className="conversation-item project-item" data-drop-project={item.id} onClick={() => onOpenProject?.(item.id)}><ProjectAvatar project={item} size={22} /><span>{item.name}</span></button>)}
        </>}
        {conversations.length > 0 && <p className="sidebar-label">Conversas</p>}
        {orderedConversations.map(item => editing === item.id
          ? <form key={item.id} className="conversation-edit" onSubmit={e => { e.preventDefault(); void rename(item); }}>
              <input autoFocus aria-label="Título da conversa" value={draftTitle} maxLength={120} onChange={e => setDraftTitle(e.target.value)} onBlur={() => void rename(item)} onKeyDown={e => { if (e.key === 'Escape') { e.preventDefault(); setEditing(null); } }} />
            </form>
          : moving?.id === item.id
          ? <form key={item.id} className="conversation-confirm conversation-move" aria-label={`Mover “${item.title}”`} onSubmit={e => { e.preventDefault(); void move(item, moving.to || null); }}>
              <span>Mover “{item.title}” para</span>
              <select autoFocus aria-label="Destino" value={moving.to} onChange={e => setMoving({ id: item.id, to: e.target.value })}>
                {project && <option value="">Ayla (geral)</option>}
                {snapshot.projects.filter(p => p.id !== projectId).map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
              </select>
              <small>Memórias de trabalho, projeto e objetivo criadas nela vão junto; as pessoais ficam no geral.</small>
              <div className="row-actions"><button className="primary-action">Mover</button><button type="button" className="ghost-button" onClick={() => setMoving(null)}>Cancelar</button></div>
            </form>
          : confirming === item.id
          ? <div key={item.id} className="conversation-confirm" role="group" aria-label="Confirmar exclusão">
              <span>Apagar “{item.title}”?</span>
              <small>Mensagens e arquivos dela somem. O que a Ayla aprendeu fica em Memória.</small>
              <div className="row-actions"><button className="danger-action" onClick={() => void remove(item)}>Apagar</button><button className="ghost-button" onClick={() => setConfirming(null)}>Cancelar</button></div>
            </div>
          : <div key={item.id} className="conversation-row" onContextMenu={menu.open(() => [
              { label: 'Abrir', onSelect: () => openConversation(item) },
              { label: item.unread ? 'Marcar como lida' : 'Marcar como não lida', icon: <UnreadIcon size={15} />, onSelect: () => markUnread(item.id, !item.unread) },
              { label: pinnedIds.has(item.id) ? 'Desafixar do topo' : 'Fixar no topo', icon: <PinIcon size={15} />, onSelect: () => pinConversation(item.id, !pinnedIds.has(item.id)) },
              { label: 'Renomear', icon: <PencilIcon size={15} />, onSelect: () => { setConfirming(null); setEditing(item.id); setDraftTitle(item.title); } },
              ...(destinations ? [{ label: 'Mover para…', icon: <FolderIcon size={15} />, disabled: busyIds.has(item.id), onSelect: () => openMove(item) }] : []),
              'separator',
              { label: 'Apagar…', icon: <TrashIcon size={15} />, danger: true, disabled: busyIds.has(item.id), onSelect: () => { setEditing(null); setConfirming(item.id); } },
            ], `Opções de “${item.title}”`)}>
              <button className={item.unread ? 'conversation-item unread' : 'conversation-item'} onPointerDown={e => startDrag(item, e)} onClickCapture={e => { if (swallowClick.current) { e.preventDefault(); e.stopPropagation(); } }} aria-current={view === 'chat' && item.id === conversation?.id ? 'page' : undefined} onClick={() => openConversation(item)} onDoubleClick={() => { setEditing(item.id); setDraftTitle(item.title); }} title={busyIds.has(item.id) ? `${item.title} · respondendo…` : item.title}>{busyIds.has(item.id) && <span className="conversation-spinner" role="status" aria-label="Respondendo"><i /><i /><i /></span>}{item.unread && <span className="conversation-unread" role="img" aria-label="Não lida" />}{item.private && <span className="conversation-private" role="img" aria-label="Sensível" title="Sensível: fica só neste computador"><EyeOffIcon size={13} /></span>}{item.title}</button>
              <span className="row-tools">
                {destinations && <button className="icon-button tiny" title="Mover para…" aria-label={`Mover “${item.title}” para outro lugar`} disabled={busyIds.has(item.id)} onClick={() => openMove(item)}><FolderIcon size={15} /></button>}
                <button className="icon-button tiny conversation-pin" aria-pressed={pinnedIds.has(item.id)} title={pinnedIds.has(item.id) ? 'Desafixar do topo' : 'Fixar no topo'}
                  aria-label={`${pinnedIds.has(item.id) ? 'Desafixar' : 'Fixar'} “${item.title}”`} onClick={() => pinConversation(item.id, !pinnedIds.has(item.id))}><PinIcon size={15} /></button>
              </span>
            </div>)}
        {moved && <p className="sidebar-note" role="status">{moved}</p>}
        {error && view === 'chat' && <p className="sidebar-error" role="alert">{error}</p>}
      </nav>
      {!project && <div className="sidebar-footer"><p className="where">{mode === 'cloud_only' ? <CloudIcon size={18} /> : <ComputerIcon size={18} />}{where}</p><AppVersion /></div>}
    </aside>}

    {/* A conversa fica montada ao ver a visão geral ou a memória: uma resposta em andamento continua. */}
    {slots.map(slot => <div key={slot.key} className="chat-slot" hidden={view !== 'chat' || slot.key !== activeKey}>
      <Chat snapshot={snapshot} refresh={refresh} project={project} conversation={slot.conversation} onConversation={item => onConversation(slot.key, item)} onBusy={busy => { setSlotBusy(slot.key, busy); if (busy && slot.conversation) toTop(slot.conversation.id); }} onShowSidebar={sidebar ? undefined : () => setSidebar(true)} active={active && view === 'chat' && slot.key === activeKey} focusComposer={slot.key === activeKey ? focusComposer ?? newChatFocus : null} onOpenSettings={onOpenSettings} onOpenNote={onOpenNote} attach={slot.attach}
        bases={slot.key === activeKey ? picked : []} onBasesUsed={() => setPicked([])} onRemoveBase={id => setPicked(prev => prev.filter(p => p.id !== id))}
        onDiscarded={id => setConversations(prev => prev.filter(c => c.id !== id))} />
    </div>)}
    {project && view === 'overview' && <ProjectOverview project={project} conversations={conversations} refresh={refresh} onOpen={openConversation} onDeleted={onDeleted} onShowSidebar={sidebar ? undefined : () => setSidebar(true)} error={error} />}
    {project && view === 'memory' && <main className="settings-main"><div className="settings-content">
      {!sidebar && <button className="ghost-button back-button-inline" onClick={() => setSidebar(true)}><SidebarIcon size={18} />Mostrar a barra lateral</button>}
      <MemoryPanel snapshot={snapshot} refresh={refresh} project={project} />
    </div></main>}
    {project && view === 'files' && <ProjectFiles project={project} sources={<ProjectSources project={project.id} open={s => onOpenSource?.(s)} removed={id => setPicked(prev => prev.filter(s => s.id !== 'project-source:' + id))}
      use={s => { const id = 'project-source:' + s.id; setPicked(prev => prev.some(x => x.id === id) ? prev : [...prev,{id, name:s.name, local:s.kind !== 'folder'}]); setView('chat'); }} />} onShowSidebar={sidebar ? undefined : () => setSidebar(true)} />}
  </div>;
}

type OverviewProps = {
  project: Project; conversations: Conversation[]; refresh: () => Promise<void>; error: string;
  onOpen: (conversation: Conversation | null) => void; onDeleted?: () => void; onShowSidebar?: () => void;
};
function ProjectOverview({ project, conversations, refresh, onOpen, onDeleted, onShowSidebar, error: loadError }: OverviewProps) {
  const [editing, setEditing] = useState(false); const [name, setName] = useState(project.name); const [description, setDescription] = useState(project.description);
  const [confirmDelete, setConfirmDelete] = useState(false); const [saving, setSaving] = useState(false); const [error, setError] = useState('');
  async function save() {
    setSaving(true); setError('');
    try { await native('update_project', { id: project.id, name, description }); await refresh(); setEditing(false); }
    catch (e) { setError(errorText(e)); } finally { setSaving(false); }
  }
  async function remove() {
    setSaving(true); setError('');
    try { await native('delete_project', { id: project.id }); await refresh(); onDeleted?.(); }
    catch (e) { setError(errorText(e)); setSaving(false); }
  }
  return <main className="settings-main"><div className="settings-content">
    {onShowSidebar && <button className="ghost-button back-button-inline" onClick={onShowSidebar}><SidebarIcon size={18} />Mostrar a barra lateral</button>}
    <header className="project-header">
      <ProjectAvatar project={project} size={48} />
      <div className="row-text"><h1>{project.name}</h1><p className="row-hint">{project.conversations} {project.conversations === 1 ? 'conversa' : 'conversas'} · {project.memories} {project.memories === 1 ? 'memória' : 'memórias'}</p></div>
      <button className="primary-action with-icon" onClick={() => onOpen(null)}><PlusIcon size={18} />Nova conversa</button>
    </header>
    {(error || loadError) && <p role="alert" className="app-error">{error || loadError}</p>}

    <section className="settings-group" aria-labelledby="look-title"><h2 id="look-title">Nome, ícone e cor</h2>
      <ProjectLook key={project.id} project={project} refresh={refresh} preview={look => <ProjectAvatar project={{ id: project.id, ...look }} size={48} />} />
    </section>

    <section className="settings-group" aria-labelledby="about-title"><h2 id="about-title">Sobre o projeto</h2>
      <div className="group-card">
        {editing ? <div className="group-row stacked">
          <label className="row-title" htmlFor="project-name">Nome</label>
          <input id="project-name" value={name} maxLength={80} onChange={e => setName(e.target.value)} />
          <label className="row-title" htmlFor="project-about">Sobre o projeto</label>
          <span className="row-hint">A Ayla usa isso para entender o foco das conversas deste projeto (só nas respostas neste computador).</span>
          <textarea id="project-about" rows={4} maxLength={2000} value={description} onChange={e => setDescription(e.target.value)} placeholder="Ex.: TCC sobre energia solar no Nordeste; entrega em junho." />
          <div className="row-actions"><button className="primary-action" disabled={saving || !name.trim()} onClick={() => void save()}>Salvar</button><button className="ghost-button" onClick={() => { setEditing(false); setName(project.name); setDescription(project.description); }}>Cancelar</button></div>
        </div> : <div className="group-row">
          <span className="row-text"><span className={project.description ? 'about-text' : 'row-hint'}>{project.description || 'Conte à Ayla do que se trata este projeto para ela manter o foco.'}</span></span>
          <button onClick={() => { setName(project.name); setDescription(project.description); setEditing(true); }}>Editar</button>
        </div>}
      </div>
    </section>

    <section className="settings-group" aria-labelledby="recent-title"><h2 id="recent-title">Conversas recentes</h2>
      <div className="group-card">
        {!conversations.length && <div className="group-row"><span className="row-hint">Nenhuma conversa ainda. Comece uma nova; ela fica guardada neste projeto.</span></div>}
        {conversations.slice(0, 6).map(item => <button key={item.id} className="group-row link-row" onClick={() => onOpen(item)}><span className="row-text"><span className="row-title">{item.title}</span></span><ChevronRightIcon size={18} /></button>)}
      </div>
    </section>

    <section className="settings-group" aria-labelledby="danger-title"><h2 id="danger-title">Apagar projeto</h2>
      <div className="group-card">
        {confirmDelete ? <div className="group-row stacked" role="group" aria-label="Confirmar exclusão">
          <span>Apagar <b>{project.name}</b> com {project.conversations} {project.conversations === 1 ? 'conversa' : 'conversas'} e {project.memories} {project.memories === 1 ? 'memória' : 'memórias'}? Isso não pode ser desfeito; o backup em Configurações guarda uma cópia antes. As notas do projeto vão para a lixeira da Athena (Athena › .trash).</span>
          <div className="row-actions"><button className="danger-action" disabled={saving} onClick={() => void remove()}>Apagar de vez</button><button className="ghost-button" onClick={() => setConfirmDelete(false)}>Cancelar</button></div>
        </div> : <div className="group-row">
          <span className="row-text"><span className="row-hint">Remove o projeto, as conversas, as memórias e os arquivos dele. As pastas da Athena ligadas a ele continuam onde estão, e as memórias gerais não são afetadas.</span></span>
          <button onClick={() => setConfirmDelete(true)}>Apagar…</button>
        </div>}
      </div>
    </section>
  </div></main>;
}

/** Arquivos guardados no projeto: enviados nas conversas ou adicionados aqui. */
function ProjectFiles({ project, sources, onShowSidebar }: { project: Project; sources: React.ReactNode; onShowSidebar?: () => void }) {
  const [items, setItems] = useState<FileInfo[] | null>(null); const [error, setError] = useState('');
  const [busy, setBusy] = useState(false); const [confirm, setConfirm] = useState<string | null>(null);
  const load = useCallback(() => native<FileInfo[]>('project_files', { project: project.id }).then(setItems).catch(e => setError(errorText(e))), [project.id]);
  useEffect(() => { void load(); }, [load]);
  async function add() {
    setError('');
    try {
      const paths = await native<string[]>('pick_files');
      setBusy(true);
      for (const path of paths) await native('add_file', { path, project: project.id, keep: true });
    } catch (e) { setError(errorText(e)); } finally { setBusy(false); await load(); }
  }
  async function remove(id: string) {
    setConfirm(null); setError('');
    try { await native('remove_file', { id }); } catch (e) { setError(errorText(e)); } finally { await load(); }
  }
  return <main className="settings-main"><div className="settings-content">
    {onShowSidebar && <button className="ghost-button back-button-inline" onClick={onShowSidebar}><SidebarIcon size={18} />Mostrar a barra lateral</button>}
    <header className="project-header">
      <div className="row-text"><h1>Arquivos</h1><p className="row-hint">Cópias guardadas pela Ayla neste computador. Entram no backup e nunca vão para a nuvem.</p></div>
      <button className="primary-action with-icon" disabled={busy} onClick={() => void add()}><PlusIcon size={18} />{busy ? 'Guardando…' : 'Adicionar arquivos'}</button>
    </header>
    {sources}
    {error && <p role="alert" className="app-error">{error}</p>}
    <div className="group-card">
      {items && !items.length && <div className="group-row"><span className="row-hint">Nenhum arquivo ainda. Anexe nas conversas do projeto ou adicione aqui: imagens, GIFs, PDFs, textos, áudios e vídeos.</span></div>}
      {items?.map(file => <div key={file.id} className="group-row">
        <FileIcon size={20} />
        <span className="row-text"><span className="row-title file-title">{file.name}</span><span className="row-hint">{fileLabels[file.kind]} · {formatBytes(file.bytes)} · {new Date(file.created_at * 1000).toLocaleDateString('pt-BR')}{file.message_id ? ' · enviado numa conversa' : ''}</span></span>
        {confirm === file.id
          ? <span className="row-actions"><button className="danger-action" onClick={() => void remove(file.id)}>Apagar</button><button className="ghost-button" onClick={() => setConfirm(null)}>Cancelar</button></span>
          : <button onClick={() => setConfirm(file.id)}>Apagar…</button>}
      </div>)}
    </div>
  </div></main>;
}
