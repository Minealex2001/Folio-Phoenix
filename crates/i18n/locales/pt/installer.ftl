# Instalador propio de Windows (crates/setup, docs/INSTALADOR.md). Textos de la maqueta
# crates/ui/mockup/instalador/index.html. El instalador solo corre en Windows: el nombre del sistema llega en
# $system para que ningún texto lo escriba a mano (regla de crates/app/src/wording.rs).

## Ventana
installer-window-install = Instalar { $app }
installer-window-uninstall = Desinstalar { $app }
installer-lang-tip = Idioma / Language
installer-minimize = Minimizar
installer-close = Fechar
installer-lang-said = Certo, em português.

## Bienvenida
installer-welcome-chip = Só para você · sem permissão de administrador
installer-welcome-title = Instalar { $app }
installer-welcome-lead = Suas notas, tarefas, calendário e reuniões, no seu computador.
installer-welcome-lead-nightly = O Nightly é instalado à parte, com os próprios dados: não mexe no seu Folio.
installer-welcome-size = Ocupa { $mb } MB no seu disco
installer-welcome-private = Seus cadernos ficam no seu computador
installer-license-before = Ao instalar, você aceita a
installer-license-link = licença de uso
installer-license-after = .
installer-options = Opções
installer-install = Instalar
installer-q-welcome = Oi! Sou Quill. Instalo o Folio em um instante e depois acompanho você lá dentro.
installer-q-welcome-nightly = Oi! O Nightly fica à parte, com os próprios dados. Aqui testamos as novidades.

## Bienvenida si ya está instalado
installer-update-chip = Instalado: { $from } → { $to }
installer-update-title = Atualizar { $app }
installer-update-lead = A versão instalada é substituída, na mesma pasta e com os mesmos atalhos.
installer-update-callout = Seus cadernos e configurações não são alterados.
installer-update-callout-inno = A instalação anterior (feita com o instalador antigo) é removida sozinha.
installer-update = Atualizar
installer-q-update = Você por aqui de novo! Trago a { $version }. Seus cadernos, nem encosto.

## Opciones
installer-options-title = Opções
installer-options-where = Onde instalar
installer-options-change = Alterar…
installer-options-pick = Escolha onde instalar o { $app }
installer-options-space = Precisa de { $need } MB · { $free } livres em { $drive }
installer-options-start = Atalho no menu Iniciar
installer-options-start-sub = Para procurar como qualquer aplicativo
installer-options-desktop = Atalho na área de trabalho
installer-options-launch = Abrir o { $app } ao terminar
installer-back = Voltar
installer-q-options = Deixo como você preferir. Na dúvida, o padrão serve bem.
installer-q-desktop-on = Na área de trabalho, à mão.
installer-q-desktop-off = Sem área de trabalho. Mais limpo.
installer-q-start-on = No menu Iniciar, onde se procura tudo.
installer-q-start-off = Sem menu Iniciar… você vai ter que lembrar onde estou.
installer-q-launch-on = Assim que terminar, nos vemos lá dentro.
installer-q-launch-off = Certo. Espero quando você quiser.

## Licencia
installer-license-title = Licença de uso
installer-q-license = As letras miúdas. Leia com calma.

## Folio está abierto
installer-busy-chip = É preciso fechar para continuar
installer-busy-title = O { $app } está aberto
installer-busy-lead = Fechamos para você. O Folio salva tudo antes de fechar e abre de novo ao terminar.
installer-busy-lead-uninstall = Fechamos para você. O Folio salva tudo antes de fechar.
installer-busy-callout = Se estiver gravando uma reunião, não fecha: encerre a reunião e o instalador segue sozinho.
installer-busy-continue = Fechar o { $app } e continuar
installer-cancel = Cancelar
installer-q-busy = O Folio está aberto. Eu fecho: ele salva tudo antes de sair.

## Instalando
installer-progress-installing = Instalando…
installer-progress-updating = Atualizando…
installer-progress-note = Pode fazer outras coisas; avisamos ao terminar.
installer-progress-cancelling = Desfazendo…
installer-step-close = Fechando a versão anterior
installer-step-copy = Copiando o Folio
installer-step-engines = Motor de reuniões e de Quill
installer-step-shortcuts = Atalhos
installer-step-register = Registrando em Aplicativos do { $system }
installer-step-mb = { $done } de { $total } MB
installer-q-step-close = Primeiro fecho a versão anterior.
installer-q-step-copy = Agora copio o Folio. É o que mais demora.
installer-q-step-engines = Meu motor e o das reuniões. Sem eles não ouço nem respondo você.
installer-q-step-shortcuts = Atalhos, para nos acharmos rápido.
installer-q-step-register = Me inscrevo em Aplicativos do { $system }. Quase lá.
installer-q-cancelled = Desfeito. Está tudo como antes.

## Listo
installer-done-title = O { $app } está instalado
installer-done-where-start = Você o encontra no menu Iniciar.
installer-done-where-both = Você o encontra no menu Iniciar e na área de trabalho.
installer-done-where-desktop = Você o encontra na área de trabalho.
installer-done-where-folder = Você o encontra em { $dir }.
installer-done-first = Ao abrir, Quill ajuda você a criar seu primeiro caderno.
installer-open = Abrir o { $app }
installer-q-done = Pronto! Ao abrir o Folio, ajudo você a criar seu primeiro caderno.
installer-q-done-update = Pronto! Você já tem a { $version }. Conto as novidades lá dentro.

## Error
installer-error-title = Não foi possível instalar
installer-error-title-uninstall = Não foi possível desinstalar
installer-error-space = Não há espaço no disco { $drive }. São necessários { $need } MB e restam { $free } MB. Libere espaço ou escolha outra pasta.
installer-error-folder = Não é possível gravar nessa pasta. Escolha outra ou tente de novo.
installer-error-damaged = O instalador está danificado. Baixe-o de novo na página do Folio.
installer-error-inno = Não foi possível remover a versão anterior. Tente de novo.
installer-error-not-installed = Não há nenhum { $app } instalado aqui para remover.
installer-error-other = Algo deu errado. Tente de novo; se repetir, veja os detalhes.
installer-error-callout = Nada ficou pela metade: seu computador está como antes.
installer-details = Detalhes
installer-another-folder = Outra pasta
installer-retry = Tentar de novo
installer-q-error-space = Ops, não cabe. Libere um pouco de espaço ou tentamos outra pasta.
installer-q-error-folder = Essa pasta não me deixa gravar. Vamos tentar outra.
installer-q-error-damaged = Este instalador chegou quebrado. Baixe de novo e tentamos.
installer-q-error-inno = A versão anterior não quer ir embora. Tento de novo quando você quiser.
installer-q-error-other = Ops, algo saiu errado. Nada ficou pela metade.
installer-q-error-not-installed = Aqui não há nada meu para recolher.

## Desinstalar
installer-uninstall-title = Desinstalar { $app }
installer-uninstall-lead = São removidos o programa, os atalhos, a entrada em Aplicativos, o tipo .foliobackup e a inicialização com o { $system }.
installer-uninstall-callout-strong = Seus cadernos não são excluídos.
installer-uninstall-callout = Continuam no seu computador, e o Folio os encontra se você reinstalar.
installer-uninstall = Desinstalar
installer-q-uninstall = Já vai? Seus cadernos ficam no seu computador, caso você volte.
installer-progress-uninstalling = Desinstalando…
installer-ustep-close = Fechando o Folio
installer-ustep-files = Removendo os arquivos
installer-ustep-entries = Removendo atalhos e registro
installer-q-uninstalling = Vou recolhendo minhas coisas…
installer-udone-title = O { $app } foi desinstalado
installer-udone-lead = Seus cadernos continuam no seu computador. Se um dia voltar, estarão lá.
installer-udone-open-data = Abrir a pasta dos cadernos
installer-q-udone = Até logo. Espero você aqui.
