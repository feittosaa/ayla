# Auditoria da Ayla em dezembro de 2026

A revisão foi feita na branch `feature/auditoria-codigo`, criada de `development` no commit `3000358`. Usei a revisão defensiva da Cloudflare e os critérios de Hallmark, Impeccable, Ponytail e Matt Pocock. O plano Cloudflare tem 52 resultados de unidade. O código e os testes foram conferidos na branch atual.

## Mudanças

- **Conversa e memória.** A conversa ganhou um teste com servidor de texto simulado antes da extração dos atalhos de `chat()`. A nota manual e o vetor agora são gravados na mesma transação. A leitura do vetor remoto pode ser cancelada e tem limite de tamanho. Antes do envio de uma nota à nuvem, o conteúdo relido passa de novo pela checagem local. A oferta é vinculada ao pedido, à conversa, à versão e aos trechos apresentados. Ela expira em dez minutos e só pode ser usada uma vez.
- **Athena e Iris.** A gravação de notas, arquivos protegidos, documentos e progresso usa arquivos temporários exclusivos nas áreas revisadas. Edições sucessivas de documentos mantêm cópias anteriores distintas. Criação e importação concorrentes na Athena preservam as duas notas ao disputar um nome. O editor detecta conflitos por versão em milissegundos e impede que salvar abas e recentes conceda acesso a novos caminhos. Sessões de versões anteriores continuam restauráveis. Os dois leitores EPUB desativam scripts da publicação e aplicam controles sobre recursos dos documentos. O carregamento de PDFs e vídeos confere os intervalos recebidos, e o processamento de PDFs de fichas ganhou limites.
- **Hand, Odin e bases.** As opções de leitura do Hand são conferidas antes de executar sem confirmação. A conferência de pastas considera o destino real e o cancelamento encerra o grupo de processos. O modelo pode propor rotinas de notificação ou mensagem. O Odin ganhou controles de endereços públicos e de tamanho e profundidade das respostas. As migrações de bases externas rodam com permissões limitadas à montagem da cópia local.
- **Interface, instalação e manutenção.** Cores e espaçamentos passaram para tokens. O instalador Linux recupera entradas legadas ilegíveis e preserva os backups da integração com QuickShell. A integração de tema da Moneta valida a mensagem recebida. A ponte da Moneta confere a origem da página antes de encaminhar pedidos de escrita. O backend Python legado foi removido.
- **Desempenho.** As leituras de preferências passaram a usar cache. A indexação das notas e de seus vetores passou a gravar em lote. A conversa evita reanalisar todas as mensagens a cada parte da resposta. Em uma medição local, comparar um arquivo vazio com 1.200 linhas caiu de 16,1 ms para 0,2 ms.

## Verificação de 11 de dezembro

- Rust passou com 424 testes aprovados e 47 ignorados na suíte padrão. Um dos testes ignorados, de edição de vídeo com FFmpeg, passou separadamente.
- A criação e importação concorrentes passaram no conjunto de 19 testes focados da Athena.
- O cliente passou com 80 testes, checagem de tipos, lint e build.
- A release Linux compilou. A inicialização, o encerramento e a integridade do SQLite passaram em perfil descartável. O executável local foi substituído e comparado byte a byte com a compilação.
- No WebKitGTK sobre um monitor Wayland virtual, os dois layouts abriram, permitiram seleção de texto e passaram pela troca de capítulos com eventos de teclado e roda no contêiner e por navegação direta. O teste conferiu que os iframes estavam com scripts desativados. A falha anterior ocorreu porque o ambiente Broadway entregou ao paginador uma área de exibição de tamanho zero.

- A checagem de origem da Moneta passou em nove testes focados. Formulários e pedidos JavaScript sintéticos confirmaram quais cabeçalhos o WebKitGTK fornece. Um teste separado também passou com o servidor oficial da Moneta no commit do manifesto, executado pelo Node 22 com um banco descartável. O teste conferiu o GET autenticado e o encaminhamento de dois POSTs de consulta. A execução via Docker e o Windows ainda precisam de validação.
- Uma política de conteúdo experimental em WebKitGTK passou com Mermaid, PDF.js e os dois layouts de EPUB, servidos por HTTP local. Em uma release experimental do Tauri, o IPC gravou o resultado numa nota descartável, Athena e Iris devolveram trechos válidos de PDF, Mermaid e PDF.js renderizaram e a Biblioteca abriu os dois EPUBs. A navegação por seta no EPUB fluido expirou no ensaio nativo. O iframe local de tema da Moneta emitiu o evento de carga. A navegação, o conteúdo incorporado da Moneta e as imagens HTTPS ainda precisam de verificação antes de adotar a política.

## Cobertura da revisão defensiva

O relatório consolidado da Cloudflare registrou 52 de 52 unidades revisadas no commit de referência `f827f4c`. Ele reuniu 62 achados iniciais dos revisores, classificados como 2 críticos, 9 altos, 11 médios e 40 baixos. A segunda verificação recebeu as sete respostas e examinou os 62 achados. Ela confirmou 49, classificou quatro como fraquezas que dependem de outra condição, refutou sete, descartou um por estar fora da segurança e deixou um inconclusivo. A consolidação entre unidades recebeu três das seis respostas e registrou sete novos achados preliminares. Faltam as três respostas e a segunda checagem dos achados novos. As classificações abaixo são as do relatório inicial. A situação foi conferida na branch atual pelo código e pelas verificações já registradas.

| Achados críticos ou altos | Situação na branch |
| --- | --- |
| Isolamento dos capítulos EPUB e limpeza de SVG (3) | Os scripts ficaram desativados nos dois iframes. A política passou a cobrir os textos de capítulo e a limpeza de SVG remove recursos ativos. |
| Gravação temporária da Athena (1) | O salvamento usa um temporário exclusivo antes de substituir o destino. |
| Montagem de migrações SQLite externas (1) | A conexão usa uma política de autorização própria durante as migrações. |
| Abrir links no Windows (1) | A chamada deixou de passar pelo interpretador de comandos. O Windows ainda precisa de verificação nativa. |
| Opções e operandos de utilitários do Hand (2) | As opções revisadas têm uma lista de permissões. Combinações ambíguas exigem confirmação. |
| Aprovação de comando em rotinas propostas pelo modelo (1) | As propostas automáticas aceitam ações de notificação e mensagem. |
| Confirmação de ações do agente de tela do Hand (1) | O modelo ainda participa da classificação que determina se a ação exige confirmação. |
| Política da janela principal do Tauri (1) | A configuração de produção continua aberta. Há resultados parciais no experimento descrito acima. |

## Correções registradas durante a interrupção

O commit `0c15510` passou a manter localmente pedidos com endereços privados explícitos ou links assinados reconhecidos. Também limitou respostas da busca reversa do Odin, conferiu os destinos das miniaturas, reduziu o custo de decodificar entidades HTML, aplicou um tempo limite à extração de texto de fichas e conferiu caminhos ao remover a proteção de pastas. Os testes usaram dados sintéticos e nenhuma consulta de rede foi necessária para classificar os links.

## Pendências

- Decidir o fluxo de confirmação ao editar ou gerar outra resposta na nuvem manual. Também está em aberto a portabilidade da aprovação de comandos de rotinas entre computadores.
- O manifesto IPC passou a limitar os comandos da Ayla à janela principal e à Athena, com um teste que recusa um comando na janela separada da Moneta. A integração no iframe da janela principal continua em revisão.
- Validar a política de conteúdo na janela nativa e nos protocolos personalizados. Revisar a troca de chaves de pastas protegidas, a identificação de serviços locais e os casos ambíguos do classificador de privacidade.
- Os testes desta rodada usaram arquivos e perfis sintéticos, sem provedores reais ou contas conectadas.

Os commits da branch e a seção **Auditoria do código** de `pipeline.md` registram a relação entre as mudanças e suas verificações.
