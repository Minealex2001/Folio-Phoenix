# Textos que dependen del sistema operativo (crates/app/src/wording.rs). Solo este fichero puede escribir
# «bandeja», «Windows», «Explorador» o «Ctrl»: una prueba lo vigila.
shell-wording-tray-windows = bandeja
shell-wording-tray-linux = bandeja
shell-wording-tray-macos = barra de menus
shell-wording-tray-icon-windows = o ícone da bandeja
shell-wording-tray-icon-linux = o ícone da bandeja
shell-wording-tray-icon-macos = o ícone da barra de menus

shell-wording-subject-windows = O Windows
shell-wording-subject-macos = O macOS
shell-wording-subject-linux = O sistema

shell-wording-file-manager-windows = o Explorador
shell-wording-file-manager-macos = o Finder
shell-wording-file-manager-linux = o gerenciador de arquivos

shell-wording-system-windows = Windows
shell-wording-system-macos = macOS
shell-wording-system-linux = Linux

shell-wording-key-store-windows = Gerenciador de Credenciais do Windows
shell-wording-key-store-macos = chaveiro do macOS
shell-wording-key-store-linux = chaveiro do sistema
shell-wording-key-store-web = armazenamento deste navegador

shell-wording-calendar-name-windows = Calendário do Windows
shell-wording-calendar-name-macos = Calendário do macOS
shell-wording-calendar-name-linux = Calendário do sistema
shell-wording-calendar-desc-macos = As contas que você já tem no Calendário do Mac, inclusive Exchange ou Outlook do trabalho.
shell-wording-calendar-desc-windows = Os calendários das contas que você adicionou no Windows.
shell-wording-calendar-desc-linux = Os calendários do GNOME Calendar e do Evolution, com suas contas.
shell-wording-calendar-prompt-macos = O macOS vai perguntar se o Folio pode acessar seus calendários. A janela fala em “acesso total” porque o macOS não tem uma permissão somente de leitura, mas o Folio só lê.
shell-wording-calendar-prompt-windows = O Windows pode perguntar se o Folio pode acessar seu calendário.
shell-wording-calendar-go-allow = Permitir acesso
shell-wording-calendar-go-search = Buscar calendários
shell-wording-calendar-allow-macos = Dê a permissão em Ajustes do Sistema › Privacidade e Segurança › Calendários e verifique de novo.
shell-wording-calendar-allow-windows = Dê a permissão em Configurações › Privacidade e segurança › Calendário e verifique de novo.
shell-wording-calendar-allow-linux = Verifique se o calendário do sistema está em execução e tente de novo.

shell-wording-show-folder-windows = Mostrar no Explorador
shell-wording-show-folder-macos = Mostrar no Finder
shell-wording-show-folder-linux = Abrir a pasta

# Nombres de teclas (la clave interna es siempre la española: «Mayús», «Supr», «Intro»…).
shell-wording-key-shift = Shift
shell-wording-key-delete = Delete
shell-wording-key-enter = Enter
shell-wording-key-space = Espaço
shell-wording-key-click = clique
shell-wording-key-or-drag = ou arraste
shell-wording-key-ctrl = Ctrl

shell-wording-tray-notice-title = O Folio continua na { $tray }
shell-wording-tray-notice-body = Fechar a janela não fecha o Folio. Para sair de vez, use “Sair do Folio” no menu deste ícone.
shell-wording-tray-close-title = Continuar na { $tray } ao fechar a janela
shell-wording-tray-close-detail-macos = Fechar a janela não fecha o Folio. Para sair de vez, use o menu do ícone na barra de menus.
shell-wording-tray-close-detail-linux = Fechar a janela não fecha o Folio. Para sair de vez, use o menu do ícone da bandeja. No GNOME, o ícone só aparece com a extensão AppIndicator.
shell-wording-tray-close-detail-windows = Fechar a janela não fecha o Folio. Para sair de vez, use o menu do ícone da bandeja.
shell-wording-minimize-title = Minimizar para a { $tray }
shell-wording-minimize-detail = Ao minimizar, a janela é ocultada e o Folio fica na { $tray }.
shell-wording-tray-intro = O Folio pode continuar disponível com a janela fechada: { $icon } abre a busca, inicia uma reunião ou a encerra.
shell-wording-autostart-title-windows = Abrir o Folio ao iniciar o Windows
shell-wording-autostart-title-session = Abrir o Folio ao iniciar a sessão
shell-wording-autostart-detail = Inicia na { $tray }, sem janela.

shell-wording-general-words-windows = bandeja segundo plano fechar minimizar iniciar windows inicialização registro log relatórios falha erro privacidade
shell-wording-general-words-macos = barra de menus bandeja segundo plano fechar minimizar iniciar sessão inicialização macos registro log relatórios falha erro privacidade
shell-wording-general-words-linux = bandeja segundo plano fechar minimizar iniciar sessão inicialização linux registro log relatórios falha erro privacidade

shell-wording-system-theme-note-windows = “Sistema” segue o modo claro ou escuro do Windows.
shell-wording-system-theme-note-macos = “Sistema” segue o modo claro ou escuro do macOS.
shell-wording-system-theme-note-web = “Sistema” segue o modo claro ou escuro do seu dispositivo.
shell-wording-system-theme-note-linux = “Sistema” segue o modo claro ou escuro da área de trabalho.
shell-wording-theme-note-windows = Sistema segue o modo claro ou escuro do Windows.
shell-wording-theme-note-macos = Sistema segue o modo claro ou escuro do macOS.
shell-wording-theme-note-linux = Sistema segue o modo claro ou escuro da área de trabalho.

shell-wording-mic-permission-windows = Na primeira vez que você gravar, o Windows pode pedir permissão para o microfone. Se “Privacidade › Microfone” estiver desativado para aplicativos de área de trabalho, o Folio leva você a essa configuração.
shell-wording-mic-permission-macos = Na primeira vez que você gravar, o macOS vai pedir permissão para usar o microfone. Isso pode ser alterado em Ajustes do Sistema › Privacidade e Segurança › Microfone.
shell-wording-mic-permission-linux = No Linux não é preciso dar permissão: o Folio usa o microfone pelo servidor de som (PipeWire ou PulseAudio).
shell-wording-mic-refused = { $system } não deixa o Folio usar o microfone. Nada foi gravado.
shell-wording-mic-refused-fix-macos = Permita em Ajustes do Sistema › Privacidade e Segurança › Microfone.
shell-wording-mic-refused-fix-linux = Verifique as permissões do servidor de som (PipeWire ou PulseAudio).
shell-wording-no-mic = { $system } não encontra nenhum microfone. Conecte um ou grave só o áudio do sistema.
shell-wording-no-devices = { $system } não encontra nenhum

shell-wording-search-hint-macos = Buscar com ⌘K
shell-wording-search-hint-other = Buscar com Ctrl+K
shell-wording-search-task-macos = Experimentar ⌘K para buscar
shell-wording-search-task-other = Experimentar Ctrl+K para buscar

shell-wording-quick-title-hello = Windows Hello
shell-wording-quick-title-touch-id = Touch ID
shell-wording-quick-title-mac-password = Senha do Mac
shell-wording-quick-title-keyring = Chaveiro do sistema
shell-wording-quick-button-hello = Usar Windows Hello
shell-wording-quick-button-touch-id = Usar Touch ID
shell-wording-quick-button-mac-password = Usar a senha do Mac
shell-wording-quick-button-keyring = Abrir com o chaveiro
shell-wording-quick-detail-hello = Abra este caderno com sua digital, seu rosto ou seu PIN do Windows. A senha continua funcionando.
shell-wording-quick-detail-touch-id = Abra este caderno com o Touch ID ou com a senha do seu Mac. A senha do caderno continua funcionando.
shell-wording-quick-detail-mac-password = Abra este caderno com a senha do seu Mac (este Mac não tem Touch ID). A senha do caderno continua funcionando.
shell-wording-quick-detail-keyring = O Linux não oferece leitor de digitais: o caderno é aberto com o chaveiro da sua sessão, sem perguntar enquanto ela estiver aberta. Um programa executado com seu usuário poderia ler essa chave. A senha continua funcionando.
shell-wording-quick-waiting-hello = Aguardando o Windows Hello…
shell-wording-quick-waiting-mac = Aguardando o macOS confirmar que é você…
shell-wording-quick-waiting-keyring = Pedindo a chave ao chaveiro do sistema…
shell-wording-quick-no-keyring = Nenhum chaveiro em execução (Secret Service: GNOME Keyring, KWallet ou KeePassXC). Instale ou abra um para usar.
shell-wording-quick-mac-no-password = Este Mac não tem senha de login nem Touch ID, então o macOS não pode confirmar que é você.
shell-wording-quick-hello-missing = O Windows Hello não está configurado neste computador. Configure em Configurações › Contas › Opções de entrada.
shell-wording-quick-hello-locked = O Windows Hello foi bloqueado por excesso de tentativas. Desbloqueie com seu PIN e tente de novo.
shell-wording-quick-hello-error = O Windows Hello não conseguiu concluir a operação
