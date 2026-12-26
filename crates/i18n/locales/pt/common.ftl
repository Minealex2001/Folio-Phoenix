# Palabras que comparten muchas pantallas. Cada área tiene su propio fichero (<área>.ftl) con ids
# que empiezan por «<área>-».

common-ok = OK
common-cancel = Cancelar
common-save = Salvar
common-close = Fechar
common-delete = Excluir
common-remove = Remover
common-edit = Editar
common-rename = Renomear
common-duplicate = Duplicar
common-copy = Copiar
common-paste = Colar
common-cut = Recortar
common-undo = Desfazer
common-redo = Refazer
common-open = Abrir
common-add = Adicionar
common-create = Criar
common-continue = Continuar
common-back = Voltar
common-next = Avançar
common-done = Concluído
common-retry = Tentar de novo
common-search = Buscar
common-settings = Configurações
common-yes = Sim
common-no = Não
common-on = Ativado
common-off = Desativado
common-none = Nenhum
common-loading = Carregando…
common-error = Erro
common-untitled = Sem título
common-today = Hoje
common-yesterday = Ontem
common-tomorrow = Amanhã
common-more = Mais
common-learn-more = Saiba mais

# Meses (1-12), completos y abreviados.
common-month-1 = janeiro
common-month-2 = fevereiro
common-month-3 = março
common-month-4 = abril
common-month-5 = maio
common-month-6 = junho
common-month-7 = julho
common-month-8 = agosto
common-month-9 = setembro
common-month-10 = outubro
common-month-11 = novembro
common-month-12 = dezembro
common-month-short-1 = jan
common-month-short-2 = fev
common-month-short-3 = mar
common-month-short-4 = abr
common-month-short-5 = mai
common-month-short-6 = jun
common-month-short-7 = jul
common-month-short-8 = ago
common-month-short-9 = set
common-month-short-10 = out
common-month-short-11 = nov
common-month-short-12 = dez

# Días de la semana (1 = lunes … 7 = domingo), completos, abreviados y de una letra.
common-weekday-1 = segunda-feira
common-weekday-2 = terça-feira
common-weekday-3 = quarta-feira
common-weekday-4 = quinta-feira
common-weekday-5 = sexta-feira
common-weekday-6 = sábado
common-weekday-7 = domingo
common-weekday-short-1 = seg
common-weekday-short-2 = ter
common-weekday-short-3 = qua
common-weekday-short-4 = qui
common-weekday-short-5 = sex
common-weekday-short-6 = sáb
common-weekday-short-7 = dom
common-weekday-letter-1 = S
common-weekday-letter-2 = T
common-weekday-letter-3 = Q
common-weekday-letter-4 = Q
common-weekday-letter-5 = S
common-weekday-letter-6 = S
common-weekday-letter-7 = D

# Fechas. $day es el número del día; $month, el nombre del mes (common-month-N); $year, el año.
common-date-day-month = { $day } de { $month }
common-date-day-month-year = { $day } de { $month } de { $year }
common-date-month-year = { $month } de { $year }

# Tamaños y duraciones (el número ya viene formateado).
common-size-bytes = { $n } B
common-size-kb = { $n } KB
common-size-mb = { $n } MB
common-size-gb = { $n } GB
common-duration-seconds = { $n } s
common-duration-minutes = { $n } min
common-duration-hours = { $n } h
common-duration-days = { $n ->
    [one] { $n } dia
   *[other] { $n } dias
}
common-items = { $count ->
    [one] { $count } item
   *[other] { $count } itens
}
common-pages = { $count ->
    [one] { $count } página
   *[other] { $count } páginas
}

common-file = Arquivo
common-copy-link = Copiar link
common-copy-of = { $name } (cópia)
