import { useState } from 'react';
import { errorText, native, type CreatedNote, type NotaEscolha } from '../services/Desktop';
import Confirm from './Confirm';

/** Nota reescrita pela Ayla: a pessoa escolhe na hora se vira nota nova ao lado ou substitui a original. */
export default function ChatNotaEscolha({ item, conversa, onSalva }: { item: NotaEscolha; conversa?: string; onSalva: (nota: CreatedNote, escolha: 'nova' | 'substituir') => void }) {
  const [salvando, setSalvando] = useState(false);
  const [error, setError] = useState('');
  if (item.estado) return null;
  async function escolher(escolha: 'nova' | 'substituir') {
    if (!conversa) return;
    setSalvando(true); setError('');
    try { onSalva(await native<CreatedNote>('nota_escolher', { conversa, original: item.original, escolha }), escolha); }
    catch (e) { setError(errorText(e)); }
    finally { setSalvando(false); }
  }
  return <section className="chat-ficha chat-nota-escolha" aria-label={`Guardar a nova versão de ${item.titulo}`}>
    <header><b>Guardar a nova versão de “{item.titulo}”</b><small>A substituição guarda antes uma cópia da versão atual.</small></header>
    <div className="row-actions">
      <button type="button" className="primary-action" disabled={salvando} onClick={() => void escolher('nova')}>Criar nota nova ao lado</button>
      <Confirm className="ghost-button" disabled={salvando} question={`Substituir “${item.titulo}” por esta versão?`} confirm="Substituir" onConfirm={() => void escolher('substituir')}>Substituir “{item.titulo}”</Confirm>
    </div>
    {error && <p role="alert" className="app-error">{error}</p>}
  </section>;
}
