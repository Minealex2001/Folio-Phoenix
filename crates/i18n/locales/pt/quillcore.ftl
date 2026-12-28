# Quill (parte de la libreta): fechas, recuerdos y textos sueltos.

# Se añade tras un día: «lunes, 14 de diciembre de 2026 a las 10:30».
quillcore-day-at = { $day } às { $time }

quillcore-memory-from-chat = de um chat
quillcore-memory-from-note = da nota
quillcore-memory-from-meeting = da reunião
quillcore-memory-manual = adicionada à mão
quillcore-memory-from = de
quillcore-memory-origin = { $what } “{ $label }”
quillcore-memory-title = Lembrança { $origin }

# Memoria automática (las instrucciones al modelo están en inglés en crates/quill/src/memory.rs).

quillcore-memory-store-error = Não foi possível ler ou salvar a memória

# Quill y la web
quillcore-web-searching = Buscando na web “{ $query }”
quillcore-web-reading = Lendo { $site }
quillcore-web-reading-page = Lendo uma página da web

# El bucle de herramientas
quillcore-agent-no-tools = Este modelo não pode fazer alterações; só responde.
quillcore-agent-max-steps = Quill parou após { $count } rodadas de ferramentas sem terminar. Se precisar, peça de novo com mais detalhes.
quillcore-agent-provider-search = a busca do provedor
quillcore-embeddings-unexpected = O modelo de embeddings retornou uma resposta inesperada

# -- Quill Cloud --
quillcore-cloud-in-eu = { $name } (UE)
quillcore-cloud-at-home = { $name } (no seu servidor)
quillcore-cloud-no-ink = Não há mais tinta
quillcore-cloud-no-today = Não restam respostas para hoje
quillcore-cloud-no-many = Espere as outras respostas terminarem
quillcore-cloud-no-busy = Quill Cloud não pode responder agora
quillcore-cloud-no-eu = Ninguém da União Europeia pode responder agora
quillcore-cloud-no-allow = Falta sua permissão para quem pode responder
quillcore-cloud-no-long = A pergunta não cabe
quillcore-cloud-no-model = Essa opção não existe mais
quillcore-cloud-no-refused = Quill Cloud não conseguiu lidar com esta pergunta
quillcore-cloud-no-cut = A resposta foi interrompida
quillcore-cloud-signed-out = Entre no Folio Cloud para usar o Quill Cloud
quillcore-cloud-offline = Não foi possível acessar o Quill Cloud
quillcore-cloud-none = Sem tinta
quillcore-cloud-left = { $n ->
    [one] Resta 1 gota de tinta
   *[other] Restam { $shown } gotas de tinta
}
quillcore-cloud-left-today = { $n ->
    [one] Resta 1 resposta hoje
   *[other] Restam { $n } respostas hoje
}
quillcore-cloud-more = Em { $date } você terá mais { $n }.
quillcore-cloud-home = No seu servidor
quillcore-cloud-eu = União Europeia
quillcore-cloud-out-eu = Fora da UE
quillcore-cloud-keeps-nothing = não guarda nada
quillcore-cloud-keeps-some = pode guardar por um tempo
quillcore-cloud-not-sent = Sua pergunta não foi enviada.
quillcore-pictures-cost = { $n ->
    [one] 1 gota
   *[other] { $shown } gotas
 } · restam { $left }
quillcore-pictures-stopping = { $n ->
    [one] Se você parar, a gota é gasta mesmo assim.
   *[other] Se você parar, as { $shown } gotas são gastas mesmo assim.
 }
quillcore-pictures-drops = { $n ->
    [one] 1 gota
   *[other] { $shown } gotas
 }
quillcore-pictures-no-limit = Sem limite
quillcore-pictures-no-model = Esta chave não tem nenhum modelo que desenhe.
quillcore-tools-picture = Preparando uma imagem

# -- Asistente --
quillcore-reach-other = Outro aplicativo
quillcore-reach-nobody = Falta o nome da pessoa
quillcore-web-ask = Pesquiso na internet?
quillcore-web-ask-page = Abro esta página?
quillcore-web-ask-note = Só é enviado o que se pesquisa.
quillcore-web-ask-note-city = Só são enviados o que se pesquisa e a cidade.
