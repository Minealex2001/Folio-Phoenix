# Folio Cloud: «Tus datos» en Ajustes › Folio Cloud › Cuenta (cambiar el correo, descargar los datos y borrar la cuenta).

cloud-yours-section = Seus dados
cloud-yours-looking = Consultando sua conta…

## Cambiar el correo
cloud-yours-email-title = Mudar o e-mail
cloud-yours-email-sub = Agora você entra com { $email }.
cloud-yours-email-new = Novo e-mail
cloud-yours-email-done = E-mail alterado
# $new: el correo nuevo; $old: el anterior.
cloud-yours-email-done-sub = Você vai entrar com { $new }. Avisamos { $old }.

## Descargar mis datos
cloud-yours-export-title = Baixar meus dados
cloud-yours-export-row-sub = Seus cadernos e o que o servidor sabe de você.
cloud-yours-export-last = Último download: { $date }.
cloud-yours-export-open = Baixar…
cloud-yours-export-sub = Uma pasta com seus cadernos e um resumo da sua conta.
cloud-yours-export-note = Cada caderno é um backup (.foliobackup) que abre em qualquer Folio. Os criptografados continuam criptografados. Os compartilhados com você são do dono deles.
cloud-yours-export-encrypted = Com senha
cloud-yours-export-locked = Tem senha: adicione-a antes a este computador.
cloud-yours-export-choose = Escolher pasta…
cloud-yours-export-here = Baixar aqui
# Nombre de la carpeta; $date: «2026-12-22 18-30-05».
cloud-yours-export-folder = Meus dados do Folio { $date }
# Nombre del fichero con lo que el servidor sabe de la cuenta.
cloud-yours-export-file = conta.json
cloud-yours-export-account = Sua conta
cloud-yours-export-done = Dados baixados
cloud-yours-export-some = Faltam cadernos
cloud-yours-export-failed = Não foi possível baixar: { $names }.
cloud-yours-export-behind = Podem faltar as últimas alterações em: { $names }.
cloud-yours-export-open-folder = Abrir a pasta
cloud-yours-export-no-folder = Não é possível gravar nessa pasta.

## Borrar la cuenta
cloud-yours-delete-row-sub = Com 30 dias para se arrepender.
cloud-yours-delete-open = Excluir…
cloud-yours-delete-title = Excluir a conta?
cloud-yours-delete-sub = Será excluída em { $date }. Até lá, entre de novo para cancelar.
cloud-yours-delete-lost = { $count ->
    [0] O que está no Folio Cloud será perdido.
    [one] O que está no Folio Cloud será perdido: 1 caderno.
   *[other] O que está no Folio Cloud será perdido: { $count } cadernos.
}
cloud-yours-delete-out = A sessão é encerrada em todos os seus computadores.
cloud-yours-delete-stay = Os cadernos que já estão nos seus computadores ficam.
cloud-yours-delete-away = { $count ->
    [one] { $names } não está neste computador.
   *[other] Não estão neste computador: { $names }.
}
cloud-yours-delete-away-many = { $count } cadernos não estão neste computador.
cloud-yours-delete-download = Baixar meus dados…
cloud-yours-delete-go = Excluir a conta
cloud-yours-shared-title = Antes, passe adiante o que compartilha
cloud-yours-shared-sub = Outras pessoas usam estes cadernos. Eles precisam de outro proprietário.

## Una cuenta que se va a borrar
cloud-yours-going = { $email } será excluída em { $date }. Seus cadernos continuam neste computador.
cloud-yours-going-sub = Entre para cancelar.
cloud-yours-going-other = Outra conta
