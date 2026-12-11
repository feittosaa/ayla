# Auditoria da Ayla em dezembro de 2026

A revisão foi feita na branch `feature/auditoria-codigo`, criada de `development` no commit `3000358`. Usei a revisão defensiva da Cloudflare e os critérios de Hallmark, Impeccable, Ponytail e Matt Pocock. O plano Cloudflare tem 52 resultados de unidade. O código e os testes foram conferidos na branch atual.

## Mudanças

- **Conversa e memória.** A conversa ganhou um teste com servidor de texto simulado antes da extração dos atalhos de `chat()`. A nota manual e o vetor agora são gravados na mesma transação. A leitura do vetor remoto pode ser cancelada e tem limite de tamanho.
- **Athena e Iris.** A gravação de notas, arquivos protegidos, documentos e progresso usa arquivos temporários exclusivos nas áreas revisadas. Edições sucessivas de documentos mantêm cópias anteriores distintas. Criação e importação concorrentes na Athena preservam as duas notas ao disputar um nome. O editor detecta conflitos por versão em milissegundos. Os dois leitores EPUB desativam scripts da publicação e aplicam controles sobre recursos dos documentos. O carregamento de PDFs e vídeos confere os intervalos recebidos, e o processamento de PDFs de fichas ganhou limites.
- **Hand, Odin e bases.** As opções de leitura do Hand são conferidas antes de executar sem confirmação. A conferência de pastas considera o destino real e o cancelamento encerra o grupo de processos. O modelo pode propor rotinas de notificação ou mensagem. O Odin ganhou controles de endereços públicos e de tamanho e profundidade das respostas. As migrações de bases externas rodam com permissões limitadas à montagem da cópia local.
- **Interface, instalação e manutenção.** Cores e espaçamentos passaram para tokens. O instalador Linux recupera entradas legadas ilegíveis e preserva os backups da integração com QuickShell. A integração de tema da Moneta valida a mensagem recebida. O backend Python legado foi removido.
- **Desempenho.** As leituras de preferências passaram a usar cache. A indexação das notas e de seus vetores passou a gravar em lote. A conversa evita reanalisar todas as mensagens a cada parte da resposta. Em uma medição local, comparar um arquivo vazio com 1.200 linhas caiu de 16,1 ms para 0,2 ms.

## Verificação de 11 de dezembro

- Rust passou com 419 testes aprovados e 46 ignorados na suíte padrão. Um dos testes ignorados, de edição de vídeo com FFmpeg, passou separadamente.
- A criação e importação concorrentes passaram no conjunto de 19 testes focados da Athena.
- O cliente passou com 80 testes, checagem de tipos, lint e build.
- A release Linux compilou. A inicialização, o encerramento e a integridade do SQLite passaram em perfil descartável. O executável local foi substituído e comparado byte a byte com a compilação.
- No WebKitGTK sobre um monitor Wayland virtual, os dois layouts abriram, permitiram seleção de texto e passaram pela troca de capítulos com eventos de teclado e roda no contêiner e por navegação direta. O teste conferiu que os iframes estavam com scripts desativados. A falha anterior ocorreu porque o ambiente Broadway entregou ao paginador uma área de exibição de tamanho zero.

- Uma política de conteúdo experimental em WebKitGTK passou com Mermaid, PDF.js e os dois layouts de EPUB, servidos por HTTP local. Em uma release experimental do Tauri, o IPC gravou o resultado numa nota descartável, Athena e Iris devolveram trechos válidos de PDF, Mermaid e PDF.js renderizaram e a Biblioteca abriu os dois EPUBs. A navegação por seta no EPUB fluido expirou no ensaio nativo. O iframe local de tema da Moneta emitiu o evento de carga. A navegação, o conteúdo incorporado da Moneta e as imagens HTTPS ainda precisam de verificação antes de adotar a política.

## Pendências

- Decidir o fluxo de confirmação ao editar ou gerar outra resposta na nuvem manual. Também está em aberto a portabilidade da aprovação de comandos de rotinas entre computadores.
- Validar a política de conteúdo na janela nativa e nos protocolos personalizados. Revisar a troca de chaves de pastas protegidas, a identificação de serviços locais e os casos ambíguos do classificador de privacidade.
- Os testes desta rodada usaram arquivos e perfis sintéticos, sem provedores reais ou contas conectadas.

Os commits da branch e a seção **Auditoria do código** de `pipeline.md` registram a relação entre as mudanças e suas verificações.
