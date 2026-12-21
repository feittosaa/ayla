import { StrictMode, lazy, Suspense } from 'react'
import { createRoot } from 'react-dom/client'
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow'
import './index.css'
import App from './App.tsx'
import { installSelectionHandoff } from './services/SelectionHandoff'
import { installScrollbarAoRolar } from './services/ScrollbarAoRolar'

// A janela "athena" é a Athena como bloco de notas; as demais são a Ayla.
const AthenaPad = lazy(() => import('./pad/AthenaPad.tsx'))
// A janela "urgente" é só o modal dos lembretes urgentes.
const UrgentModal = lazy(() => import('./components/UrgentModal.tsx'))
let label = 'main'
try { label = getCurrentWebviewWindow().label } catch { /* fora do Tauri */ }

installSelectionHandoff()
installScrollbarAoRolar()

createRoot(document.getElementById('root')).render(
  <StrictMode>
    {label === 'athena' ? <Suspense fallback={null}><AthenaPad /></Suspense>
      : label === 'urgente' ? <Suspense fallback={null}><UrgentModal /></Suspense> : <App />}
  </StrictMode>,
)
