# Folio Cloud: crear la cuenta, entrar, recuperar el acceso y ayudar a otro equipo (`crates/app/src/cloud/account_dialog/`).

# $n: paso en el que se está; $total: cuántos hay.
cloud-acct-step = Passo { $n } de { $total }
cloud-acct-not-now = Agora não
cloud-acct-start-over = Começar de novo

## Correo
cloud-acct-create-title = Criar conta
cloud-acct-create-sub = Seu e-mail identifica a conta. Não dá acesso às suas notas.
cloud-acct-signin-title = Entrar no Folio Cloud
cloud-acct-signin-sub-email = Com seu e-mail.
cloud-acct-signin-sub = Com sua passkey ou seu e-mail.
cloud-acct-email = E-mail
cloud-acct-email-hint = voce@email.com
cloud-acct-use-passkey = Usar passkey
cloud-acct-away = Este computador não é meu
cloud-acct-away-detail = Ao fechar a aba, a sessão é encerrada e não fica nada aqui.
cloud-acct-away-failed = Não foi possível esvaziar este navegador. Apague os dados do site ao terminar.

## Código del correo
cloud-acct-code-title = Confira seu e-mail
# $email: a qué dirección se ha enviado.
cloud-acct-code-sub = Digite o código que enviamos para { $email }.
cloud-acct-resend = Reenviar
# $time: lo que falta, «0:25».
cloud-acct-resend-in = Reenviar ({ $time })
cloud-acct-resent = Código enviado.
cloud-acct-change-email = Trocar o e-mail
cloud-acct-checking = Verificando…

## Contraseña de cifrado
cloud-acct-pw-title = Senha de criptografia
cloud-acct-pw-sub = Abre seus cadernos em um computador novo. É obrigatória.
cloud-acct-pw-new-account = Este e-mail ainda não tem conta. Vamos criá-la.
cloud-acct-pw = Senha
cloud-acct-pw-min = Pelo menos 10 caracteres
cloud-acct-pw-repeat = Repita a senha
cloud-acct-pw-mismatch = As duas senhas não coincidem.
cloud-acct-pw-warning = O Folio não pode recuperar esta senha.

## Clave de recuperación
cloud-acct-key-title = Sua chave de recuperação
cloud-acct-key-sub = Guarde-a agora: ela não será mostrada de novo.
cloud-acct-key-saved = Já guardei
cloud-acct-key-note = Se você perder as passkeys, a senha e esta chave, ninguém poderá ler o que está na nuvem.
cloud-acct-key-skip = Continuar sem chave
# $name: el nombre del fichero.
cloud-acct-key-pdf-saved = PDF salvo: { $name }
cloud-acct-skip-title = Continuar sem chave de recuperação?
cloud-acct-skip-body = Se você perder as passkeys e a senha de criptografia, ninguém poderá ler o que está na nuvem: nem você, nem o Folio.
cloud-acct-skip-later = Você pode criá-la depois em Configurações › Folio Cloud › Segurança.
cloud-acct-skip-back = Voltar e guardá-la
cloud-acct-creating = Criando a conta
cloud-acct-creating-keys = Gerando as chaves neste computador…

## Passkey
cloud-acct-passkey-title = Crie uma passkey
cloud-acct-passkey-sub = Com ela você entra sem digitar nada.
cloud-acct-passkey-create = Criar passkey
cloud-acct-passkey-created = Passkey criada.
cloud-acct-passkey-no-keys = Ela não abre suas chaves em outros computadores: neles, use a senha de criptografia.
cloud-acct-passkey-use-title = Use sua passkey
cloud-acct-passkey-with-code = Código por e-mail
cloud-acct-passkey-system = Continue na janela do sistema.
cloud-acct-passkey-browser = Continue no navegador.
cloud-acct-passkey-reopen = Abrir de novo
cloud-acct-passkey-in-browser = Tentar no navegador

## Cuenta creada, sesión abierta
cloud-acct-created = Conta criada
cloud-acct-created-sync = Sincronizar o caderno aberto?
cloud-acct-created-sync-go = Sincronizar
cloud-acct-ready = Pronto
cloud-acct-ready-sub = Este computador já tem suas chaves.
cloud-acct-see-notebooks = Ver meus cadernos

## Abrir las claves
cloud-acct-open-title = Abra suas chaves
cloud-acct-open-sub = Com sua senha de criptografia.
cloud-acct-open-sub-key = Com sua chave de recuperação.
cloud-acct-open-sub-passkey = Sua passkey não pode abri-las neste computador.
cloud-acct-open-sub-exists = Este e-mail já tem conta. Entre com sua senha de criptografia.
cloud-acct-cant = Não consegue entrar?
cloud-acct-rec = Chave de recuperação
cloud-acct-rec-hint = 8 grupos de 4 caracteres.
cloud-acct-device = Usar um computador conectado
cloud-acct-device-hint = Ele gera um código para este.
cloud-acct-device-sub = Peça o código no seu outro computador.
cloud-acct-device-waiting = Aguardando o código…
cloud-acct-device-shown = Seu outro computador já mostra o código.
cloud-acct-device-code = Código
cloud-acct-device-again = Pedir outro código
cloud-acct-newpw-title = Escolha uma senha nova
cloud-acct-newpw-sub = Ela substitui a anterior.
cloud-acct-save-pw = Salvar senha

## Ayudar a otro equipo
cloud-acct-help-toast = Um computador novo quer entrar
cloud-acct-help-show = Mostrar código
cloud-acct-help-sub = Digite este código nele. Se você não pediu isso, cancele.
cloud-acct-help-code = CÓDIGO
# $time: «4:59».
cloud-acct-help-left = Expira em { $time }
cloud-acct-help-preparing = Preparando o código…
cloud-acct-help-done = O computador novo já tem suas chaves.
cloud-acct-help-over = O computador novo não entrou

## Diálogos de Ajustes
cloud-acct-confirm-title = Confirme sua senha
cloud-acct-confirm-sub = A senha de criptografia da sua conta.
cloud-acct-confirm-go = Confirmar
cloud-acct-change-title = Alterar senha de criptografia
cloud-acct-change-sub = Suas passkeys e a chave de recuperação continuam valendo.
cloud-acct-change-current = Senha atual
cloud-acct-change-new = Senha nova
cloud-acct-change-same = A nova deve ser diferente da atual.
cloud-acct-changed = Senha alterada
cloud-acct-newkey-title = Gerar uma chave nova
cloud-acct-newkey-sub = A chave atual deixará de valer.
cloud-acct-newkey-go = Gerar
cloud-acct-addpk-title = Adicionar uma passkey

## Errores
cloud-acct-err-offline = Não é possível conectar ao servidor.
cloud-acct-err-server = O servidor falhou. Tente de novo.
cloud-acct-err-license = Este servidor está parado: falta a licença. Avise quem o administra.
cloud-acct-err-refused = O servidor não aceitou.
cloud-acct-err-session = A sessão expirou. Entre novamente.
cloud-acct-err-other = Não foi possível concluir.
cloud-acct-err-code = Código incorreto.
cloud-acct-err-code-gone = Esse código não vale mais. Peça outro.
cloud-acct-err-password = Senha incorreta.
cloud-acct-err-password-left = { $count ->
    [one] Senha incorreta. Resta uma tentativa.
   *[other] Senha incorreta. Restam { $count } tentativas.
}
cloud-acct-err-password-last = Senha incorreta. Espere alguns minutos para tentar de novo.
cloud-acct-err-space = Não há espaço na nuvem.
cloud-acct-err-not-folio = Esse servidor não é do Folio Cloud.
cloud-acct-err-recovery = Essa chave não está correta.
# $time: «14:59».
cloud-acct-err-locked = Tentativas demais. Espere { $time }.
cloud-acct-err-exists = Este e-mail já tem conta.
cloud-acct-err-no-account = Este e-mail não tem conta.
cloud-acct-err-notebook-password = Este caderno tem senha própria.
cloud-acct-err-confirm = Confirme antes sua senha.
cloud-acct-err-cannot-take = Essa pessoa não pode ficar com o caderno: não tem espaço ou a conta não está ativa.
cloud-acct-err-passkey-cancelled = Nenhuma passkey foi usada.
cloud-acct-err-passkey-there = Este computador já tem uma passkey da sua conta.
cloud-acct-err-passkey-refused = O servidor não reconhece essa passkey.
cloud-acct-err-passkey-expired = O tempo acabou. Tente de novo.
cloud-acct-err-passkey-failed = A janela do sistema falhou.
cloud-acct-err-passkey-many = Sua conta não aceita mais passkeys.
cloud-acct-err-passkey-off = Este servidor não tem passkeys.
cloud-acct-err-browser = Não foi possível abrir o navegador.
cloud-acct-err-link-bad = Isso não é um código.
cloud-acct-err-link-wrong = Código incorreto.
cloud-acct-err-link-exhausted = Códigos incorretos demais.
cloud-acct-err-link-expired = O código expirou.
cloud-acct-err-link-cancelled = Foi cancelado em um dos dois computadores.
cloud-acct-err-link-taken = Outro computador já está mostrando o código dele.
cloud-acct-err-link-tampered = Alguém alterou as mensagens entre os dois computadores. A operação foi interrompida.

## Una cuenta que se está borrando
cloud-acct-going-title = Sua conta será excluída
cloud-acct-going-sub = Em { $date }, { $email } e o que está na nuvem serão excluídos.
cloud-acct-going-note = Se você a mantiver, nada se perde. Nos seus outros computadores, será preciso entrar de novo.
cloud-acct-going-let = Deixar excluir
cloud-acct-going-keep = Manter a conta
cloud-acct-going-kept = Sua conta continua aqui
cloud-acct-err-taken = Esse e-mail já tem outra conta.
cloud-acct-err-shares = Antes, passe para outra pessoa os cadernos que você compartilha.
cloud-acct-err-deleting = Sua conta será excluída em { $date }. Entre com sua senha para mantê-la.

## Hoja de la clave en PDF (la de la cuenta; la de una libreta está en data-security.ftl)
cloud-acct-pdf-file = Folio Cloud
cloud-acct-pdf-heading = CONTA DO FOLIO CLOUD
cloud-acct-pdf-created = Criada em { $date }
cloud-acct-pdf-lede-1 = Esta chave abre sua conta se você esquecer a senha de criptografia. O Folio não guarda uma
cloud-acct-pdf-lede-2 = cópia legível, então esta folha é a única que existe.
cloud-acct-pdf-step1-1 = Entre com seu e-mail e, em
cloud-acct-pdf-step1-2 = “Abra suas chaves”, escolha
cloud-acct-pdf-step1-3 = “Não consegue entrar?”.
cloud-acct-pdf-step3-1 = O Folio abre a conta e pede
cloud-acct-pdf-step3-2 = uma senha nova.
cloud-acct-pdf-warn-1 = Quem tiver esta folha e seu e-mail pode abrir sua conta. Guarde-a como você guardaria a chave
cloud-acct-paste-code = Colar código
