# Folio fuera de su sitio: «Mover a Aplicaciones» (macOS) y «Añadir a las aplicaciones» (Linux).
# Pantallas de `crates/ui/mockup/instalador/` (MAC y LNX); las frases de Quill salen de ahí.
# $app es el nombre de la aplicación («Folio», «Folio Nightly»).

relocate-not-now = Agora não
relocate-start = Começar
relocate-back = Voltar
relocate-retry = Tentar de novo
relocate-keep-notebooks = Seus cadernos ficam no seu computador
relocate-in-apps = Em Aplicativos
relocate-in-menu = Nos seus aplicativos
# $from y $to son versiones: «0.1.0 → 0.2.0».
relocate-versions = { $from } → { $to }

## macOS: mover a Aplicaciones
relocate-mac-title = Coloque o { $app } em Aplicativos
relocate-mac-lead-volume = Você está abrindo pela imagem de disco. Em Aplicativos ele se atualiza sozinho e aparece no Launchpad e no Spotlight.
relocate-mac-lead-downloads = Você está abrindo pela pasta Downloads. Em Aplicativos ele se atualiza sozinho e aparece no Launchpad e no Spotlight.
relocate-mac-lead-temporary = Você está abrindo de um local temporário. Em Aplicativos ele se atualiza sozinho e aparece no Launchpad e no Spotlight.
relocate-mac-move = Mover para Aplicativos
relocate-mac-q-move = Olá! Sou Quill. Antes de começar, vamos para Aplicativos: assim eu me atualizo sozinho.
relocate-mac-replace-title = Você já tem o { $app } em Aplicativos
relocate-mac-replace-note = Só o programa é substituído. Seus cadernos e suas configurações não mudam.
relocate-mac-replace = Substituir e abrir
relocate-mac-q-replace = Já havia um Folio mais antigo em Aplicativos. Troco por este; nos seus cadernos, nem encosto.
relocate-mac-newer-title = Em Aplicativos já há uma versão mais nova
relocate-mac-newer-note = A que está em Aplicativos é igual ou mais nova que esta. Melhor abrir aquela: seus cadernos e configurações não mudam.
relocate-mac-open-existing = Abrir o de Aplicativos
relocate-mac-q-newer = Você já tem um igual ou mais novo em Aplicativos. Vamos abrir aquele.
relocate-mac-moving = Movendo para Aplicativos…
relocate-mac-copying = Copiando { $app }…
relocate-mac-reopening = Reabrindo a partir de Aplicativos e ejetando o disco…
relocate-mac-q-moving = Estou me mudando… No fim ejeto o disco, que não é mais preciso.
relocate-mac-moved-title = O { $app } está em Aplicativos
relocate-mac-moved-lead-disk = Ele vai se atualizar sozinho. O disco já foi ejetado; você pode apagar o arquivo baixado.
relocate-mac-moved-lead = Ele vai se atualizar sozinho. Você pode apagar o arquivo baixado.
relocate-mac-q-moved = Já estou em casa! Agora, seu primeiro caderno.
relocate-mac-later-lead = Você pode usar o { $app } daqui, mas ele não vai se atualizar sozinho. Dá para movê-lo quando quiser em Configurações › Atualizações.
relocate-mac-q-later = Certo, mas daqui não consigo me atualizar. Vou lembrar você em Configurações.

## Linux: añadir a las aplicaciones
relocate-linux-title = Adicione o { $app } aos seus aplicativos
relocate-linux-lead = Você está abrindo como AppImage. Se adicionar, ele aparece no menu, se atualiza sozinho no lugar e abre seus backups.
relocate-linux-fact-folder = Fica em ~/Applications, sem senha
relocate-linux-add = Adicionar aos aplicativos
relocate-linux-q-add = Olá! Sou Quill. Se me adicionar aos aplicativos, você me acha no menu e eu me atualizo sozinho.
relocate-linux-replace-title = Você já tem o { $app } nos seus aplicativos
relocate-linux-replace-note = Só o programa é substituído. Seus cadernos e suas configurações não mudam.
relocate-linux-replace = Substituir e abrir
relocate-linux-q-replace = Já havia um Folio mais antigo nos seus aplicativos. Troco por este; nos seus cadernos, nem encosto.
relocate-linux-newer-title = Nos seus aplicativos já há uma versão mais nova
relocate-linux-newer-note = A que está nos seus aplicativos é igual ou mais nova que esta. Melhor abrir aquela: seus cadernos e configurações não mudam.
relocate-linux-open-existing = Abrir o dos meus aplicativos
relocate-linux-q-newer = Você já tem um igual ou mais novo nos seus aplicativos. Vamos abrir aquele.
relocate-linux-adding = Adicionando aos aplicativos…
relocate-linux-q-adding = Vou me registrar no menu…
relocate-linux-done-title = O { $app } já está nos seus aplicativos
relocate-linux-done-lead = Procure no menu como qualquer outro. Você já pode apagar o arquivo baixado.
relocate-linux-q-done = Já estou no menu! Agora, seu primeiro caderno.
relocate-linux-later-lead = Você pode usar o { $app } assim; ele não vai aparecer no menu. Dá para adicionar quando quiser em Configurações › Atualizações.
relocate-linux-q-later = Certo. Não vou aparecer no menu, mas vou lembrar você em Configurações.

## Las dos
relocate-later-title = Combinado
relocate-error-title = Não consegui terminar
# $error es el motivo, en una frase.
relocate-error-lead = { $error } Você pode tentar de novo ou continuar como está.
relocate-q-error = Ops, não deu certo. Você pode tentar de novo ou continuar como está.
relocate-q-language = Certo, em português.
relocate-error-write = Não consigo gravar nessa pasta.
relocate-error-copy = Não consegui copiar o { $app }.
relocate-error-open = Não consegui abrir a cópia nova.

## Ajustes › Actualizaciones
relocate-settings-mac-title = Mover para Aplicativos
relocate-settings-mac-detail = O Folio está sendo aberto fora de Aplicativos, então não se atualiza sozinho. Mova-o e ele fica em dia, com Launchpad e Spotlight.
relocate-settings-linux-title = Adicionar aos aplicativos
relocate-settings-linux-detail = O Folio está sendo aberto como um AppImage solto, sem entrada no menu. Adicione e ele aparece nos aplicativos, abre os backups e fica em dia.

## Entrada del menú de aplicaciones de Linux (.desktop)
relocate-desktop-comment = Notas, tarefas, calendário e reuniões
