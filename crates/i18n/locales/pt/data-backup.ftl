# Copias de seguridad: Ajustes, restaurar, papelera de libretas.

data-backup-every-integer = Digite um número inteiro.
data-backup-every-range = Entre 5 minutos e 30 dias.
data-backup-datetime = { $day } { $month } { $year }, { $time }
data-backup-size-bytes = { $count } bytes
data-backup-restored-name = { $name } (restaurado { $date })
data-backup-what-notebook = o caderno
data-backup-after-meeting = O backup será feito quando a reunião terminar.
data-backup-no-documents-choose = A pasta Documentos deste computador não foi encontrada. Escolha uma pasta para os backups.
data-backup-folder-create-failed = Não foi possível criar a pasta { $folder }: { $error }
data-backup-folder-unavailable = A pasta { $folder } não está disponível (um disco desconectado?).
data-backup-created = Backup criado: { $size }
data-backup-failed = Não foi possível criar o backup. { $message }
data-backup-use-folder = Usar esta pasta
data-backup-restore-prompt = Restaurar
data-backup-already-restoring = Já há um backup sendo restaurado.
data-backup-nb-restored = “{ $name }” está de volta entre seus cadernos.
data-backup-nb-restore-failed = Não foi possível restaurar “{ $name }”: { $error }
data-backup-nb-purged = “{ $name }” foi excluído definitivamente.
data-backup-nb-purge-failed = Não foi possível excluir “{ $name }”: { $error }
data-backup-meeting-running = Há uma reunião em andamento neste caderno. Aguarde o fim.
data-backup-nb-trash-failed = Não foi possível mover “{ $name }” para a lixeira: { $error }
data-backup-folder-na = A pasta não está disponível.
data-backup-unit-minutes = minutos
data-backup-unit-hours = horas
data-backup-unit-days = dias
data-backup-every-minutes = { $count ->
    [one] a cada minuto
   *[other] a cada { $count } minutos
}
data-backup-every-hours = { $count ->
    [one] a cada hora
   *[other] a cada { $count } horas
}
data-backup-every-days = { $count ->
    [one] a cada dia
   *[other] a cada { $count } dias
}
data-backup-progress-verifying = Verificando { $what }… { $pct }%
data-backup-progress-copying = Copiando { $what }… { $pct }%
data-backup-cancelled = Backup cancelado. Nada foi salvo.
data-backup-intro = Um backup é um único arquivo .foliobackup com todo o “{ $name }”: páginas, histórico e anexos. Se o caderno está criptografado, o backup também está.
data-backup-frequency-detail = Um backup é feito { $every } se houve mudanças, e também ao fechar ou bloquear o caderno. Entre 5 minutos e 30 dias.
data-backup-no-documents = A pasta Documentos deste computador não foi encontrada.
data-backup-last = Último backup: { $date }, { $size }, em { $path }
data-backup-none-yet = Ainda não há nenhum backup deste caderno.
data-backup-last-failed = O último backup falhou ({ $date }): { $message }
data-backup-encrypted-tag = criptografado
data-backup-trash-detail = Os cadernos excluídos são guardados por { $days } dias e depois apagados automaticamente.
data-backup-status-running = Backup { $pct }%
data-backup-purge-title = Excluir “{ $name }” definitivamente?
data-backup-checking-detail = Cada arquivo é verificado antes de mexer em qualquer coisa. { $pct }%
data-backup-fact-encrypted-yes = Sim: ao abrir, pedirá a senha que tinha na época
data-backup-restored-subtitle = “{ $name }” já está entre seus cadernos.
data-backup-trash-row = Excluído em { $deleted } · será apagado em { $purge }
data-backup-trash-subtitle = Os cadernos excluídos ficam aqui por { $days } dias; depois são apagados automaticamente.
data-backup-folder-gone = Esta pasta não está disponível agora (um disco desconectado?). Os backups vão falhar até ela voltar ou você escolher outra.
data-backup-change = Alterar…
data-backup-open-folder = Abrir pasta
data-backup-folder = Pasta
data-backup-use-default = Usar a pasta padrão
data-backup-auto-section = Backups automáticos
data-backup-auto = Fazer backups automáticos
data-backup-auto-detail = Nunca durante uma reunião: aguarda o fim.
data-backup-keep = Backups mantidos
data-backup-same-disk = Um backup no mesmo disco do Folio não protege você se esse disco estragar ou o computador for perdido. Escolha uma pasta em outro disco ou uma pasta sincronizada (OneDrive, Dropbox, iCloud…).
data-backup-now-row = Criar um backup agora
data-backup-now-btn = Criar backup agora
data-backup-empty = Sem backups
data-backup-empty-detail = Ainda não há backups deste caderno na pasta escolhida.
data-backup-restore = Restaurar…
data-backup-from-file = Restaurar de um arquivo
data-backup-from-file-detail = Qualquer backup .foliobackup, deste ou de outro caderno. Sempre se cria um caderno novo; nada é sobrescrito.
data-backup-from-file-btn = Restaurar de um arquivo…
data-backup-now-section = Agora
data-backup-list-section = Backups deste caderno
data-backup-danger = Zona de perigo
data-backup-trash = Lixeira de cadernos
data-backup-open-trash = Abrir lixeira
data-backup-delete-row = Excluir este caderno
data-backup-delete-row-detail = Vai para a lixeira de cadernos; você pode restaurá-lo por 30 dias.
data-backup-delete-btn = Excluir caderno…
data-backup-section = Backups
data-backup-status-failed = O último backup falhou
data-backup-status-folder = Pasta de backups indisponível
data-backup-open-error = Não foi possível abrir o caderno
data-backup-err-new = Novo caderno
data-backup-purge-confirm = Excluir definitivamente
data-backup-checking-title = Verificando o backup…
data-backup-confirm-title = Restaurar este backup?
data-backup-confirm-sub = O backup está completo. Será criado um caderno novo; nenhum é sobrescrito.
data-backup-fact-notebook = Caderno
data-backup-fact-date = Backup de
data-backup-fact-size = Tamanho
data-backup-restore-as-new = Restaurar como caderno novo
data-backup-restoring = Restaurando…
data-backup-restored-title = Backup restaurado
data-backup-restored-encrypted = Está criptografado: ao abrir, pedirá a senha que tinha quando o backup foi feito.
data-backup-not-now = Agora não
data-backup-open-now = Abrir agora
data-backup-cannot-restore = Não é possível restaurar
data-backup-trash-empty = A lixeira está vazia.
data-backup-restore-short = Restaurar
data-backup-no-notebook = Não há um caderno aberto
data-backup-no-notebook-detail = Abra um caderno para ver e criar seus backups.
data-backup-frequency = Frequência
data-backup-wait-meeting = Aguarde o fim da reunião
data-backup-full-checked = Backup completo, verificado ao terminar
data-backup-purge-detail = O caderno, suas páginas e seus anexos serão apagados deste computador. Não dá para desfazer.
data-backup-fact-new = Caderno novo
data-backup-fact-encrypted = Criptografado
data-backup-keep-detail = { $count ->
        [one] É mantido o último backup deste caderno; o mais antigo só é apagado depois de verificar o novo.
       *[other] São mantidos os últimos { $count } deste caderno; o mais antigo só é apagado depois de verificar o novo.
    }
data-backup-far-section = Servidor ou NAS
data-backup-far-set = Backups em um servidor ou NAS
data-backup-far-set-detail = Com WebDAV ou em uma pasta de rede. Os anexos são enviados uma única vez.
data-backup-far-set-btn = Configurar…
data-backup-far-webdav = WebDAV
data-backup-far-address = Endereço
data-backup-far-address-hint = nas.local:5005/backups
data-backup-far-user = Usuário
data-backup-far-password = Senha
data-backup-far-choose = Escolher…
data-backup-far-no-folder = Nenhuma pasta escolhida
data-backup-far-connect = Conectar
data-backup-far-connecting = Testando…
data-backup-far-on = Fazer backup deste caderno
data-backup-far-plain = Este caderno não tem senha: quem acessar o servidor poderá lê-lo.
data-backup-far-sealed = Vai criptografado, como o caderno.
data-backup-far-last = Último: { $date }
data-backup-far-none = Ainda não há nenhum.
data-backup-far-now = Enviar um agora
data-backup-far-now-btn = Enviar agora
data-backup-far-sending = Enviando… { $pct }%
data-backup-far-stop = Deixar de usar
data-backup-far-stop-ask = Deixar de usar este servidor?
data-backup-far-stop-detail = Os backups que já estão lá permanecem.
data-backup-far-here = Backups no servidor
data-backup-far-others = { $count ->
    [one] Ver o de outro caderno
   *[other] Ver os de outros { $count } cadernos
}
data-backup-far-others-hide = Ocultar os de outros cadernos
data-backup-far-status = Não foi possível fazer backup no servidor
data-backup-far-err-address = Esse endereço não é válido.
data-backup-far-err-insecure = Fora da sua rede, o endereço precisa começar com https://
data-backup-far-err-password = Falta a senha do servidor. Configure-o de novo.
data-backup-far-err-auth = O usuário ou a senha estão incorretos, ou não há permissão para gravar ali.
data-backup-far-err-full = Não há espaço no servidor.
data-backup-far-err-not-dav = Não há uma pasta WebDAV ali.
data-backup-far-err-server = O servidor falhou (código { $code }).
data-backup-far-err-cert = O certificado do servidor não é confiável.
data-backup-far-err-offline = Não é possível conectar ao servidor.
data-backup-far-err-denied = Não há permissão para gravar nessa pasta.
data-backup-far-err-folder = A pasta não está disponível.
