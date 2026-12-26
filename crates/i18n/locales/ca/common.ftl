# Palabras que comparten muchas pantallas. Cada área tiene su propio fichero (<área>.ftl) con ids
# que empiezan por «<área>-».

common-ok = D'acord
common-cancel = Cancel·la
common-save = Desa
common-close = Tanca
common-delete = Esborra
common-remove = Treu
common-edit = Edita
common-rename = Canvia el nom
common-duplicate = Duplica
common-copy = Copia
common-paste = Enganxa
common-cut = Retalla
common-undo = Desfés
common-redo = Refés
common-open = Obre
common-add = Afegeix
common-create = Crea
common-continue = Continua
common-back = Enrere
common-next = Següent
common-done = Fet
common-retry = Torna-ho a provar
common-search = Cerca
common-settings = Configuració
common-yes = Sí
common-no = No
common-on = Activat
common-off = Desactivat
common-none = Cap
common-loading = S'està carregant…
common-error = Error
common-untitled = Sense títol
common-today = Avui
common-yesterday = Ahir
common-tomorrow = Demà
common-more = Més
common-learn-more = Més informació

# Meses (1-12), completos y abreviados.
common-month-1 = gener
common-month-2 = febrer
common-month-3 = març
common-month-4 = abril
common-month-5 = maig
common-month-6 = juny
common-month-7 = juliol
common-month-8 = agost
common-month-9 = setembre
common-month-10 = octubre
common-month-11 = novembre
common-month-12 = desembre
common-month-short-1 = gen
common-month-short-2 = febr
common-month-short-3 = març
common-month-short-4 = abr
common-month-short-5 = maig
common-month-short-6 = juny
common-month-short-7 = jul
common-month-short-8 = ag
common-month-short-9 = set
common-month-short-10 = oct
common-month-short-11 = nov
common-month-short-12 = des

# Días de la semana (1 = lunes … 7 = domingo), completos, abreviados y de una letra.
common-weekday-1 = dilluns
common-weekday-2 = dimarts
common-weekday-3 = dimecres
common-weekday-4 = dijous
common-weekday-5 = divendres
common-weekday-6 = dissabte
common-weekday-7 = diumenge
common-weekday-short-1 = dl
common-weekday-short-2 = dt
common-weekday-short-3 = dc
common-weekday-short-4 = dj
common-weekday-short-5 = dv
common-weekday-short-6 = ds
common-weekday-short-7 = dg
common-weekday-letter-1 = dl
common-weekday-letter-2 = dt
common-weekday-letter-3 = dc
common-weekday-letter-4 = dj
common-weekday-letter-5 = dv
common-weekday-letter-6 = ds
common-weekday-letter-7 = dg

# Fechas. $day es el número del día; $month, el nombre del mes (common-month-N); $year, el año.
common-date-day-month = { $month ->
    [abril] { $day } d'{ $month }
    [agost] { $day } d'{ $month }
    [octubre] { $day } d'{ $month }
   *[other] { $day } de { $month }
}
common-date-day-month-year = { $month ->
    [abril] { $day } d'{ $month } de { $year }
    [agost] { $day } d'{ $month } de { $year }
    [octubre] { $day } d'{ $month } de { $year }
   *[other] { $day } de { $month } de { $year }
}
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
   *[other] { $n } dies
}
common-items = { $count ->
    [one] { $count } element
   *[other] { $count } elements
}
common-pages = { $count ->
    [one] { $count } pàgina
   *[other] { $count } pàgines
}

common-file = Fitxer
common-copy-link = Copia l'enllaç
common-copy-of = { $name } (còpia)
