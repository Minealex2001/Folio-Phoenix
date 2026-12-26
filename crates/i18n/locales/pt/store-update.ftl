# Actualizador (crates/update): errores y motivos que ve la persona.

store-update-channel-stable = Estável
store-update-channel-beta = Beta
store-update-channel-nightly = Nightly

store-update-err-no-release-key = Esta versão do Folio ainda não se atualiza sozinha. Baixe a mais recente na página de versões.
store-update-err-dev-build = Compilações de desenvolvimento não se atualizam sozinhas.
store-update-err-bad-index = A lista de versões não é válida ({ $why }).
store-update-err-bad-signature = A assinatura da lista de versões não é válida: nada é instalado.
store-update-err-unknown-key = A lista de versões está assinada com uma chave desconhecida ({ $id }): nada é instalado.
store-update-err-stale-index = A lista de versões recebida é mais antiga que uma já vista: ignorada.
store-update-err-wrong-channel = Foi pedida a lista do canal { $asked } e chegou a do canal { $got }: ignorada.
store-update-err-no-asset = Esta versão não tem instalador para este sistema ({ $platform }).
store-update-err-forbidden-url = O Folio não baixa deste endereço: { $url }
store-update-err-redirects = O download redireciona vezes demais.
store-update-err-http = O servidor respondeu com um erro ({ $code }).
store-update-err-network = Não foi possível conectar: { $error }
store-update-err-wrong-size = O download não tem o tamanho esperado ({ $got } bytes em vez de { $expected }): descartado.
store-update-err-hash = O download não confere com o assinado (SHA-256 diferente): descartado.
store-update-err-cancelled = Cancelado.
store-update-err-busy = Não é possível atualizar agora: { $what }.
store-update-err-backup-failed = Não foi possível fazer o backup de “{ $notebook }” antes de atualizar ({ $reason }). Nada foi instalado.
store-update-err-not-installed = Esta cópia do Folio não pode se atualizar sozinha: { $why }
store-update-err-apply = Não foi possível aplicar a atualização: { $error }
store-update-err-io = Erro de disco: { $error }

store-update-why-unknown-exe = não se sabe onde está o programa
store-update-why-not-installer = não foi instalada com o instalador do Folio
store-update-why-store = a Microsoft Store a atualiza
store-update-why-not-bundle = não está sendo executada a partir do Folio.app
store-update-why-not-appimage = não está sendo executada a partir do AppImage do Folio

store-update-apply-cannot-write = não é possível gravar em { $path }: { $error }
store-update-apply-wrong-bundle = o pacote é “{ $found }”, esperava-se “{ $expected }”
store-update-apply-no-program = falta o programa no pacote
store-update-apply-many-apps = o ZIP contém mais de um .app
store-update-apply-empty-zip = o ZIP está vazio
store-update-apply-swap-failed = não foi possível trocar { $path } pela versão nova: { $error }
store-update-apply-nothing-downloaded = não há nenhuma atualização baixada

store-update-busy-meeting = há uma reunião sendo gravada ou processada
store-update-busy-backup = há um backup em andamento
store-update-busy-import = há uma importação ou exportação em andamento

store-update-net-resume = o servidor não retomou de onde foi pedido
store-update-net-cut = o download foi interrompido ({ $have } de { $total } bytes)

store-update-index-newer-format = formato mais novo que esta versão do Folio
store-update-index-version = versão “{ $version }”
store-update-index-size = tamanho de { $platform }

store-update-not-applied = A atualização para { $version } não foi aplicada: o Folio continua na { $running }.

# Follow-up pass: remaining update errors
store-update-apply-wrong-os-installer = instalador do Windows em outro sistema
store-update-apply-no-app-folder = pasta do Folio.app
store-update-apply-no-appimage-folder = pasta do AppImage
store-update-apply-no-dest-folder = destino sem pasta
store-update-apply-cannot-write-dir = não é possível gravar em { $path }: { $error }
store-update-apply-cannot-replace = não foi possível substituir { $path }: { $error }
store-update-apply-zip-unreadable = ZIP ilegível: { $error }
store-update-apply-zip-error = ZIP: { $error }
store-update-apply-zip-bad-path = caminho não permitido no ZIP: { $name }
store-update-apply-zip-not-one-app = o ZIP não contém só um .app: { $name }
store-update-apply-zip-bad-link = link não permitido no ZIP: { $name }
store-update-apply-plist-no-id = Info.plist sem identificador
store-update-apply-path = caminho
store-update-apply-swap-unsupported = troca de pastas só no macOS e no Linux
store-update-apply-restart-prepare = não foi possível preparar o reinício: { $error }
store-update-apply-open-failed = não foi possível abrir { $path }: { $error }
store-update-apply-open-installer = não foi possível abrir o instalador: { $error }
store-update-index-not-list = não é uma lista de versões do Folio
store-update-index-no-files = sem arquivos
store-update-index-sha = SHA-256 de { $platform }
store-update-index-not-signed = não é uma lista assinada do Folio
store-update-index-too-big = grande demais
store-update-index-unreadable = cortada ou ilegível
